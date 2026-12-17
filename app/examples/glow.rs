//! Plays the design's sentence into a test window of its own, with the light of `glow.rs` over each new
//! word, stops every animation at a chosen moment and takes a picture of only its own two windows. The
//! test window stays behind every other window and the light panel just above it, so nothing comes in
//! front of what you are working on.
//!
//!   cargo run --features rehearsal --example glow -- <dark|light> <milliseconds> <folder>
//!
//! It writes `field.png` (the test window) and `glow.png` (the light panel, the whole screen) into the
//! folder and prints where the field lies in the panel, in pixels, so the two can be laid on each other.
//! With milliseconds 0 it plays the sentence, waits until the light is gone and then sits idle for a
//! minute, so `sample` can show that nothing runs.

use objc2::{MainThreadMarker, MainThreadOnly, rc::Retained};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSColor, NSFont, NSScreen, NSTextField, NSView,
    NSWindow, NSWindowStyleMask,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSDate, NSRunLoop, NSString};
use speakup::glow::Glow;
use std::{
    process::Command,
    time::{Duration, Instant},
};

const SENTENCE: &str = "Hi, I was wondering if the words could arrive like this while I am speaking, so it feels alive";
const SIZE: (f64, f64) = (820., 230.);
/// Where the text starts in the window, from its top left, and the height of a line of 17 pt text.
const TEXT: (f64, f64) = (28., 2.);
const LINE: f64 = 21.;
const FONT: f64 = 17.;

fn main() {
    let mut args = std::env::args().skip(1);
    let light = args.next().as_deref() == Some("light");
    let at: u64 = args.next().and_then(|at| at.parse().ok()).unwrap_or(0);
    let folder = args.next().unwrap_or_else(|| ".".into());

    let main_thread = MainThreadMarker::new().expect("runs on the main thread");
    let app = NSApplication::sharedApplication(main_thread);
    // No Dock icon, no menu bar, and never activated: the keyboard stays where it is.
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);

    let screen = NSScreen::screens(main_thread).firstObject().expect("a screen").frame();
    let origin = CGPoint::new(screen.origin.x + 120., screen.origin.y + screen.size.height - SIZE.1 - 160.);
    // SAFETY: a plain initializer on the main thread.
    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(main_thread),
            CGRect::new(origin, CGSize::new(SIZE.0, SIZE.1)),
            NSWindowStyleMask::Borderless,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    // SAFETY: the window lives until the end of main, and we never close it.
    unsafe { window.setReleasedWhenClosed(false) };
    let (field, ink) = if light { (rgb(0xffffff), rgb(0x1d1d1f)) } else { (rgb(0x2b2b2c), rgb(0xececf0)) };
    window.setBackgroundColor(Some(&field));
    let content = window.contentView().expect("a window has a content view");

    let font = NSFont::systemFontOfSize(FONT);
    let label = NSTextField::labelWithString(&NSString::from_str(""), main_thread);
    label.setFont(Some(&font));
    label.setTextColor(Some(&ink));
    // A label draws its text 2 points in from its left edge.
    label.setFrame(CGRect::new(CGPoint::new(TEXT.0 - 2., SIZE.1 - TEXT.1 - LINE), CGSize::new(SIZE.0 - 40., LINE)));
    content.addSubview(&label);
    let meter = NSTextField::labelWithString(&NSString::from_str(""), main_thread);
    meter.setFont(Some(&font));
    let width = |text: &str| {
        meter.setStringValue(&NSString::from_str(text));
        meter.sizeToFit();
        meter.frame().size.width - 4.
    };

    // The cursor of the design: 2 x 20, blue.
    let cursor = NSView::new(main_thread);
    cursor.setWantsLayer(true);
    if let Some(layer) = cursor.layer() {
        layer.setBackgroundColor(Some(&objc2_core_graphics::CGColor::new_srgb(0x6e as f64 / 255., 0xa0 as f64 / 255., 1., 1.)));
        layer.setCornerRadius(1.);
    }
    content.addSubview(&cursor);
    // Behind every other window: the pictures come from the window itself, not from the screen.
    window.orderBack(None);

    let mut glow = Glow::new(main_thread);
    glow.keep_above(window.windowNumber());

    // Accessibility coordinates of a stretch of the line, from the top left of the first screen.
    let top = screen.size.height - (origin.y + SIZE.1) + TEXT.1;
    let on_screen = |x: f64, w: f64| CGRect::new(CGPoint::new(origin.x + TEXT.0 + x, top), CGSize::new(w, LINE));
    let place_cursor = |x: f64| cursor.setFrame(CGRect::new(CGPoint::new(TEXT.0 + x + 1., SIZE.1 - TEXT.1 - LINE + 0.5), CGSize::new(2., 20.)));
    place_cursor(0.);

    let start = Instant::now();
    let stop = (at > 0).then(|| start + Duration::from_millis(at));
    let words: Vec<&str> = SENTENCE.split(' ').collect();
    let mut typed = String::new();
    let mut k = 0;
    pump(Duration::from_millis(450), stop);
    // The rhythm of the design: pieces of one to three words, 17 ms a letter.
    'play: while k < words.len() {
        let n = 1 + (k * 7 % 3);
        let piece_start = Instant::now();
        for word in words.iter().skip(k).take(n) {
            let before = width(&typed);
            for letter in format!("{word} ").chars() {
                typed.push(letter);
                label.setStringValue(&NSString::from_str(&typed));
                place_cursor(width(&typed));
                if pump(Duration::from_millis(17), stop) {
                    break 'play;
                }
            }
            let after = width(&typed);
            glow.word(on_screen(before, after - before));
            glow.caret(on_screen(after + 1., 2.));
        }
        k += n;
        let rest = Duration::from_millis((430. * n as f64 / 1.6) as u64).saturating_sub(piece_start.elapsed());
        if pump(rest.max(Duration::from_millis(60)), stop) {
            break;
        }
    }

    if stop.is_some() {
        let panel = glow.freeze();
        // Give the window server a moment to show the frozen frame.
        pump(Duration::from_millis(150), None);
        let shoot = |id: isize, name: &str| {
            let path = format!("{folder}/{name}.png");
            let done = Command::new("screencapture").args(["-x", "-o", &format!("-l{id}"), &path]).status();
            assert!(done.is_ok_and(|status| status.success()), "screencapture failed for {name}");
        };
        shoot(window.windowNumber(), "field");
        shoot(panel, "glow");
        let scale = window.backingScaleFactor();
        let y = screen.size.height - origin.y - SIZE.1;
        println!("{}x{}+{}+{}", SIZE.0 * scale, SIZE.1 * scale, origin.x * scale, y * scale);
    } else {
        println!("played, pid {}; idle now", std::process::id());
        pump(Duration::from_secs(60), None);
    }
}

/// Runs the main run loop for a while, so AppKit and Core Animation can do their work. True when the
/// moment `stop` has come.
fn pump(time: Duration, stop: Option<Instant>) -> bool {
    let until = Instant::now() + time;
    let run_loop = NSRunLoop::currentRunLoop();
    loop {
        let now = Instant::now();
        if stop.is_some_and(|stop| now >= stop) {
            return true;
        }
        let end = stop.map_or(until, |stop| stop.min(until));
        if now >= end {
            return false;
        }
        let date = NSDate::dateWithTimeIntervalSinceNow((end - now).as_secs_f64());
        run_loop.runUntilDate(&date);
    }
}

fn rgb(hex: u32) -> Retained<NSColor> {
    let channel = |shift: u32| ((hex >> shift) & 0xff) as f64 / 255.;
    NSColor::colorWithSRGBRed_green_blue_alpha(channel(16), channel(8), channel(0), 1.)
}
