//! Tests in the real system. They open a TextEdit document of their own and type only there, or press
//! keys that nothing else uses. They wait until nobody has touched the Mac for 30 seconds, take the
//! front for two or three seconds and give it back. Run them by hand, one at a time:
//! `cargo test -p speakup-mac real:: -- --ignored --test-threads 1 --nocapture`

use crate::ax::{self, Ax};
use crate::keys::{KeyEvent, Keys};
use crate::typist::{Place, Typist, TypistEvent};
use crate::post::Poster;
use objc2_app_kit::NSRunningApplication;
use objc2_core_graphics::{CGEvent, CGEventFlags, CGEventSource, CGEventSourceStateID, CGEventTapLocation, CGEventType};
use objc2_foundation::NSString;
use speakup_core::{Mods, Shortcut};
use std::process::Command;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {
    fn NSApplicationLoad() -> bool;
}

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn GetProcessForPID(pid: i32, serial: *mut [u32; 2]) -> i32;
    fn SetFrontProcessWithOptions(serial: *const [u32; 2], options: u32) -> i32;
}

fn sleep(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

fn wait_until_idle() {
    // Without a connection to the window server, system-wide Accessibility questions fail. An app has one.
    unsafe { NSApplicationLoad() };
    let start = Instant::now();
    while CGEventSource::seconds_since_last_event_type(CGEventSourceStateID::HIDSystemState, CGEventType(u32::MAX)) < 30. {
        assert!(start.elapsed() < Duration::from_secs(240), "somebody is using this Mac");
        sleep(500);
    }
}

/// Types into a TextEdit window of our own that stays behind everything else, so this also works while
/// the Mac is locked. Proves the events themselves; who is in front is tested above.
#[test]
#[ignore = "opens a window in the background"]
fn exact_text_arrives_in_the_background() {
    wait_until_idle();
    let name = format!("speakup-back-{}", std::process::id());
    let path = std::env::temp_dir().join(format!("{name}.txt"));
    std::fs::write(&path, "Before. ").unwrap();
    Command::new("open").args(["-g", "-a", "TextEdit"]).arg(&path).status().unwrap();
    let mut found = None;
    for _ in 0..100 {
        sleep(100);
        let Some(pid) = pid_of("com.apple.TextEdit") else { continue };
        let app = Ax::app(pid);
        if app.element("AXFocusedWindow").and_then(|w| w.string("AXTitle")).is_ok_and(|title| title.contains(&name)) {
            found = app.element("AXFocusedUIElement").ok().map(|field| (pid, field));
            break;
        }
    }
    let (pid, field) = found.expect("our own document has TextEdit's keyboard focus");
    assert_eq!(field.string("AXValue").unwrap(), "Before. ");
    let text = format!("Café déjà vu, 👨‍👩‍👧 and 🇮🇳, naïve “quotes” {}", "a long end, all at once. ".repeat(40));
    let poster = Poster::new(pid).unwrap();
    let start = Instant::now();
    poster.text(&text);
    let posted = start.elapsed();
    let ours = || field.string("AXValue").unwrap_or_default();
    while ours().encode_utf16().count() < text.encode_utf16().count() + 8 && start.elapsed() < Duration::from_secs(5) {
        sleep(10);
    }
    println!("posted in {posted:?}, all there after {:?}", start.elapsed());
    let got = ours();
    let _ = std::fs::write(&path, &got);
    if let Ok(button) = field.element("AXWindow").and_then(|w| w.element("AXCloseButton")) {
        button.press();
    }
    let _ = std::fs::remove_file(&path);
    assert!(got == format!("{text}Before. ") || got == format!("Before. {text}"), "{got}");
}

fn pid_of(bundle: &str) -> Option<i32> {
    let apps = NSRunningApplication::runningApplicationsWithBundleIdentifier(&NSString::from_str(bundle));
    apps.firstObject().map(|app| app.processIdentifier())
}

fn bring_to_front(pid: i32) {
    let mut serial = [0; 2];
    unsafe {
        GetProcessForPID(pid, &mut serial);
        SetFrontProcessWithOptions(&serial, 1);
    }
    sleep(60);
    if ax::front_pid() != Some(pid) {
        Ax::app(pid).set_true("AXFrontmost");
    }
    sleep(150);
}

/// A document of our own in TextEdit. Closed again at the end.
struct Document {
    path: std::path::PathBuf,
    before: i32,
    pid: i32,
    field: Ax,
}

impl Document {
    fn open(content: &str) -> Document {
        wait_until_idle();
        assert!(!ax::locked(), "the Mac is locked, so no window can come to the front");
        let before = ax::front_pid().expect("an app in front");
        let name = format!("speakup-test-{}.txt", std::process::id());
        let path = std::env::temp_dir().join(&name);
        std::fs::write(&path, content).unwrap();
        Command::new("open").args(["-a", "TextEdit"]).arg(&path).status().unwrap();
        for _ in 0..60 {
            sleep(50);
            let Some(pid) = ax::keyboard_pid() else { continue };
            let window = Ax::app(pid).element("AXFocusedWindow").and_then(|w| w.string("AXTitle")).unwrap_or_default();
            if !window.contains(name.trim_end_matches(".txt")) {
                continue;
            }
            if let Ok(field) = Ax::app(pid).element("AXFocusedUIElement") {
                return Document { path, before, pid, field };
            }
        }
        panic!("the test document did not come to the front");
    }
    fn text(&self) -> String {
        self.field.string("AXValue").unwrap_or_default()
    }
}

impl Drop for Document {
    fn drop(&mut self) {
        // Saved first, so that closing asks no question.
        if let Ok(window) = self.field.element("AXWindow") {
            let saved = self.text();
            let _ = std::fs::write(&self.path, saved);
            if let Ok(button) = window.element("AXCloseButton") {
                button.press();
            }
        }
        bring_to_front(self.before);
        let _ = std::fs::remove_file(&self.path);
    }
}

#[test]
#[ignore = "takes the front for a moment"]
fn types_exactly_and_only_into_its_own_field() {
    let document = Document::open("");
    let (tell, events) = channel();
    let start = Instant::now();
    let (place, typist) = Typist::begin(move |event| drop(tell.send(event)));
    println!("looked at TextEdit in {:?}: {place:?}", start.elapsed());
    assert_eq!(place, Place::Field { app: Some("TextEdit".into()), joins_word: false, mid_sentence: false });

    let first = "Café déjà vu, 👨‍👩‍👧 and 🇮🇳, naïve";
    let second = format!("{first} words that\ncome while another app is in front");
    typist.set(first);
    sleep(150);
    assert_eq!(document.text(), first);

    bring_to_front(document.before);
    typist.set(&second);
    sleep(400);
    assert_eq!(document.text(), first, "typed although another app is in front");
    assert!(matches!(events.try_recv(), Ok(TypistEvent::Paused { app: Some(_) })));

    bring_to_front(document.pid);
    sleep(300);
    assert_eq!(events.try_recv(), Ok(TypistEvent::Resumed));
    let whole = format!("{second}. {}", "A long end, all at once. ".repeat(20));
    let start = Instant::now();
    let report = typist.finish(&whole);
    println!("finished {} letters in {:?}", whole.len(), start.elapsed());
    assert_eq!((report.typed.as_str(), report.missing.as_str()), (whole.as_str(), ""));
    sleep(250);
    assert_eq!(document.text(), whole.replace('\n', " "));

    let (place, typist) = Typist::begin(|_| {});
    assert!(matches!(place, Place::Field { joins_word: false, mid_sentence: false, .. }), "{place:?}");
    bring_to_front(document.before);
    let start = Instant::now();
    let report = typist.finish("never");
    println!("gave up after {:?}", start.elapsed());
    assert_eq!((report.typed.as_str(), report.missing.as_str()), ("", "never"));
    assert_eq!(document.text(), whole.replace('\n', " "));
}

const F19: u16 = 80;
const RIGHT_CONTROL: u16 = 62;

fn press(code: u16, down: bool, flags: u64) {
    let source = CGEventSource::new(CGEventSourceStateID::HIDSystemState).unwrap();
    let event = CGEvent::new_keyboard_event(Some(&source), code, down).unwrap();
    CGEvent::set_flags(Some(&event), CGEventFlags(flags));
    CGEvent::post(CGEventTapLocation::HIDEventTap, Some(&event));
}

fn next(events: &Receiver<KeyEvent>) -> Option<KeyEvent> {
    events.recv_timeout(Duration::from_millis(300)).ok()
}

#[test]
#[ignore = "presses F19 and right Control"]
fn hears_the_shortcut() {
    wait_until_idle();
    let (tell, events) = channel();
    let f19 = Shortcut { code: F19, mods: Mods::NONE, alone: false, name: "F19".into() };
    let keys = Keys::start(f19.clone(), move |event| drop(tell.send(event))).unwrap();
    let start = Instant::now();
    press(F19, true, 0);
    assert_eq!(next(&events), Some(KeyEvent::Down));
    println!("heard after {:?}", start.elapsed());
    // Held for longer than the check, which must not take it for a missed release.
    sleep(1200);
    assert_eq!(next(&events), None);
    press(F19, false, 0);
    assert_eq!(next(&events), Some(KeyEvent::Up));

    keys.set_shortcut(Shortcut::modifier(RIGHT_CONTROL).unwrap());
    press(RIGHT_CONTROL, true, 0x4_2000);
    assert_eq!(next(&events), Some(KeyEvent::Down));
    sleep(1200);
    assert_eq!(next(&events), None);
    press(RIGHT_CONTROL, false, 0);
    assert_eq!(next(&events), Some(KeyEvent::Up));

    keys.record(true);
    press(F19, true, 0);
    press(F19, false, 0);
    assert_eq!(next(&events), Some(KeyEvent::Recorded(f19)));
    assert_eq!(next(&events), None);

    // A new listener right after the old one is gone.
    drop(keys);
    let (tell, events) = channel();
    let keys = Keys::start(Shortcut::modifier(RIGHT_CONTROL).unwrap(), move |event| drop(tell.send(event))).unwrap();
    press(RIGHT_CONTROL, true, 0x4_2000);
    press(RIGHT_CONTROL, false, 0);
    assert_eq!((next(&events), next(&events)), (Some(KeyEvent::Down), Some(KeyEvent::Up)));
    drop(keys);
}

/// Types into a window in the background that the test script opened, as a rehearsal does, with the
/// light on. The script names the app with `SPEAKUP_TARGET` and the text with `GLOW_TEXT`, and checks
/// the printed rectangles against the window's own. Text arrives in pieces, as the engine hands it over.
#[cfg(feature = "rehearsal")]
#[test]
#[ignore = "types into a window that a test script opened"]
fn glow_in_a_background_window() {
    unsafe { NSApplicationLoad() };
    let text = std::env::var("GLOW_TEXT").expect("GLOW_TEXT");
    let (lit, events) = channel();
    let (place, typist) = Typist::begin(move |event| {
        let _ = lit.send(event);
    });
    assert!(matches!(place, Place::Field { .. }), "{place:?}");
    let pid: i32 = std::env::var("SPEAKUP_TARGET").unwrap().parse().unwrap();
    let frame = Ax::app(pid).element("AXFocusedUIElement").and_then(|field| field.frame()).unwrap();
    println!("FRAME {} {} {} {}", frame[0], frame[1], frame[2], frame[3]);
    typist.glow(true);
    let mut so_far = String::new();
    for word in text.split_inclusive(' ') {
        so_far += word;
        typist.set(&so_far);
        sleep(160);
    }
    let report = typist.finish(&text);
    assert_eq!(report.typed, text);
    while let Ok(event) = events.try_recv() {
        if let TypistEvent::Lit { word: w, caret: c } = event {
            println!("LIT {} {} {} {} CARET {} {} {} {}", w.x, w.y, w.w, w.h, c.x, c.y, c.w, c.h);
        }
    }
}
