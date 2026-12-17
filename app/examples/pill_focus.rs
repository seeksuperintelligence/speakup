//! Proves that the pill never takes the keyboard. It opens a window of its own in a second process (the
//! "writer", standing in for the app you type in), shows the pill with a button in this one, and clicks
//! that button with a real mouse event. Afterwards the writer must still be in front with the keyboard,
//! the click must have reached the button, and a click beside the button must fall through.
//!
//!   cargo run --example pill_focus
//!
//! It moves the pointer for a moment and puts it back. Posting mouse events needs the terminal to be
//! allowed under Accessibility; without that it says so and stops.

use gpui::{
    App, AppContext as _, Bounds, Context, IntoElement, QuitMode, Render, Window, WindowBounds, WindowOptions, div,
    point, prelude::*, px, rgb, size,
};
use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSEvent, NSScreen, NSWorkspace};
use speakup::{
    app, assets::Assets, demo, mac,
    pill::{Pill, PillView},
    state::{self, Permission, Phase, Problem},
};
use std::{
    ffi::c_void,
    io::{BufRead, BufReader},
    process::{Command, Stdio},
    sync::mpsc,
    time::Duration,
};

#[repr(C)]
#[derive(Clone, Copy)]
struct CGPoint {
    x: f64,
    y: f64,
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGPreflightPostEventAccess() -> bool;
    fn CGEventCreateMouseEvent(source: *const c_void, kind: u32, at: CGPoint, button: u32) -> *mut c_void;
    fn CGEventPost(tap: u32, event: *mut c_void);
    fn CGWarpMouseCursorPosition(at: CGPoint) -> i32;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(object: *const c_void);
}

const MOVED: u32 = 5;
const DOWN: u32 = 1;
const UP: u32 = 2;

/// A mouse event at a point in Cocoa's coordinates (origin bottom left of the main display).
fn mouse(kind: u32, x: f64, y: f64) {
    let main = MainThreadMarker::new().unwrap();
    let height = NSScreen::screens(main).firstObject().unwrap().frame().size.height;
    // SAFETY: plain CoreGraphics calls; the event is released after posting.
    unsafe {
        let event = CGEventCreateMouseEvent(std::ptr::null(), kind, CGPoint { x, y: height - y }, 0);
        CGEventPost(0, event);
        CFRelease(event);
    }
}

fn main() {
    if std::env::args().nth(1).as_deref() == Some("writer") {
        return writer();
    }
    // SAFETY: a query without side effects.
    if !unsafe { CGPreflightPostEventAccess() } {
        eprintln!("This terminal may not post mouse events (Accessibility). Nothing was tested.");
        std::process::exit(2);
    }

    // The writer reports "active" or "inactive" ten times a second.
    let mut child = Command::new(std::env::current_exe().unwrap())
        .arg("writer")
        .stdout(Stdio::piped())
        .spawn()
        .expect("could not start the writer");
    let writer_pid = child.id() as i32;
    let (tx, writer) = mpsc::channel::<String>();
    let out = child.stdout.take().unwrap();
    std::thread::spawn(move || {
        for line in BufReader::new(out).lines().map_while(Result::ok) {
            tx.send(line).ok();
        }
    });

    gpui_platform::application().with_assets(Assets).with_quit_mode(QuitMode::Explicit).run(move |cx| {
        let (settings, backend) = demo::backend();
        app::init(settings, backend, cx);
        cx.set_activation_policy(gpui::ActivationPolicy::Accessory);
        let pill = Pill::create(cx);
        cx.spawn(async move |cx| {
            let wait = |ms| cx.background_executor().timer(Duration::from_millis(ms));
            let mut pill = pill.await.unwrap();
            // Let the writer come up and take the keyboard.
            let latest = || writer.try_iter().last();
            for _ in 0..50 {
                wait(100).await;
                if latest().as_deref() == Some("active") {
                    break;
                }
            }
            let front = || NSWorkspace::sharedWorkspace().frontmostApplication().map(|app| app.processIdentifier());
            let mut failed = Vec::new();
            if front() != Some(writer_pid) {
                failed.push("the writer did not come to the front by itself".to_string());
            }

            cx.update(|cx| {
                state::state(cx).update(cx, |state, cx| {
                    state.allowed.microphone = Permission::Denied;
                    state.phase = Phase::Problem(Problem::MicrophoneNotAllowed);
                    cx.notify();
                });
                pill.follow(&Phase::Problem(Problem::MicrophoneNotAllowed), cx).unwrap();
            });
            let window = cx.update(|cx| cx.windows().into_iter().find_map(|window| window.downcast::<PillView>()).unwrap());
            // The pill fades in and takes its width.
            for _ in 0..30 {
                wait(100).await;
                let found = cx.update(|cx| {
                    window
                        .update(cx, |view, window, _| {
                            view.button_span(window).map(|span| (span, mac::ns_window(window).unwrap().frame()))
                        })
                        .unwrap()
                });
                if found.is_some() {
                    wait(400).await;
                    break;
                }
            }
            let (span, frame) = cx.update(|cx| {
                window
                    .update(cx, |view, window, _| (view.button_span(window), mac::ns_window(window).unwrap().frame()))
                    .unwrap()
            });
            let seen = cx.update(|cx| {
                window
                    .update(cx, |_, window, _| {
                        let native = mac::ns_window(window).unwrap();
                        native.occlusionState().contains(objc2_app_kit::NSWindowOcclusionState::Visible)
                    })
                    .unwrap()
            });
            // Clicks go only where this test can see its own windows: never onto a locked screen or a
            // window of another app.
            let Some((left, right)) = span.filter(|_| seen && failed.is_empty()) else {
                child.kill().ok();
                println!("not tested: the screen is locked or asleep, or the writer did not come to the front. Nothing was clicked.");
                std::process::exit(3);
            };
            let middle = (frame.origin.x + frame.size.width / 2., frame.origin.y + frame.size.height / 2.);
            let before = NSEvent::mouseLocation();
            let pill_ignores = || {
                cx.update(|cx| window.update(cx, |_, window, _| mac::ns_window(window).unwrap().ignoresMouseEvents()).unwrap())
            };

            // Beside the button, on the words: the click must fall through.
            mouse(MOVED, middle.0 + (left as f64) - 60., middle.1);
            wait(150).await;
            if !pill_ignores() {
                failed.push("the pill takes clicks on its words".into());
            }

            // On the button.
            let x = middle.0 + (left + right) as f64 / 2.;
            mouse(MOVED, x, middle.1);
            wait(150).await;
            if pill_ignores() {
                failed.push("the pill lets a click on its button fall through".into());
            }
            mouse(DOWN, x, middle.1);
            wait(60).await;
            mouse(UP, x, middle.1);
            wait(400).await;
            // SAFETY: as above.
            unsafe { CGWarpMouseCursorPosition(CGPoint { x: before.x, y: NSScreen::screens(MainThreadMarker::new().unwrap()).firstObject().unwrap().frame().size.height - before.y }) };

            let clicked = cx.update(|cx| state::state(cx).read(cx).allowed.microphone == Permission::Granted);
            if !clicked {
                failed.push("the click did not reach the button".into());
            }
            if front() != Some(writer_pid) {
                failed.push(format!("another app came to the front: pid {:?}", front()));
            }
            if latest().as_deref() != Some("active") {
                failed.push("the writer's window lost the keyboard".into());
            }
            let ours = cx.update(|cx| window.update(cx, |_, window, _| mac::ns_window(window).unwrap().isKeyWindow()).unwrap());
            if ours {
                failed.push("the pill became the key window".into());
            }
            if NSApplication::sharedApplication(MainThreadMarker::new().unwrap()).isActive() {
                failed.push("the pill's app became active".into());
            }

            child.kill().ok();
            if failed.is_empty() {
                println!("pass: the click reached the button, the writer kept the keyboard, clicks beside it fall through");
            } else {
                for failure in &failed {
                    println!("FAIL: {failure}");
                }
            }
            cx.update(|cx| cx.quit());
            std::process::exit(if failed.is_empty() { 0 } else { 1 });
        })
        .detach();
    });
}

struct Writer;

impl Render for Writer {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().bg(rgb(0xffffff)).text_color(rgb(0x000000)).p_4().child("Writer: this window should keep the keyboard.")
    }
}

/// The stand-in for the app you type in: a normal window, in front, with the keyboard.
fn writer() {
    gpui_platform::application().run(|cx: &mut App| {
        let bounds = Bounds::new(point(px(200.), px(200.)), size(px(420.), px(160.)));
        let opening = cx
            .open_window(WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), ..Default::default() }, |_, cx| {
                cx.new(|_| Writer)
            });
        cx.activate(true);
        cx.spawn(async move |cx| {
            let window = opening.await.unwrap();
            loop {
                cx.background_executor().timer(Duration::from_millis(100)).await;
                let active = cx.update(|cx| window.update(cx, |_, window, _| window.is_window_active()).unwrap_or(false));
                println!("{}", if active { "active" } else { "inactive" });
            }
        })
        .detach();
    });
}
