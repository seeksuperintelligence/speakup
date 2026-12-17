//! The shortcut: hears it in every app, and records a new one.
//!
//! macOS asks us about every key before it goes on to an app. That happens in `heard`, on a thread of
//! its own that does nothing else, because the whole Mac waits for the answer.

mod machine;
mod names;
mod recorder;

use crate::ax;
use crate::post::TAG;
use anyhow::{Result, anyhow};
use machine::{Input, Kind, Machine, Output, Wish};
use names::Layout;
use objc2_core_foundation::{CFMachPort, CFRetained, CFRunLoop, kCFRunLoopCommonModes, kCFRunLoopDefaultMode};
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventSource, CGEventSourceStateID, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement, CGEventTapProxy,
    CGEventType,
};
use recorder::Recorder;
use speakup_core::Shortcut;
use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyEvent {
    /// The shortcut went down.
    Down,
    /// The shortcut came up. Does not follow after `Interrupted`.
    Up,
    /// Another key was pressed while a lone modifier is held: this was a normal shortcut, not talking.
    Interrupted,
    /// Esc while `set_busy(true)`. The key is swallowed.
    Escape,
    /// The user typed by themselves while busy.
    UserTyped,
    /// The user clicked while busy.
    UserClicked,
    /// Recorder: the modifiers that are down, "⌃⌥". Empty when there are none.
    Held(String),
    /// Recorder: done. Recording is off again.
    Recorded(Shortcut),
    /// Recorder: this one cannot be used. Recording goes on.
    Refused { tried: String, why: &'static str },
    /// Recorder: Esc. Recording is off again.
    RecordingCancelled,
    /// The permission is gone and nothing is heard any more. Start again when it is back.
    Lost,
}

/// How often a held shortcut and the permission are checked.
const CHECK_SECONDS: f64 = 0.5;

struct Shared {
    /// A packed `Wish`.
    wish: AtomicU64,
    quit: AtomicBool,
}

impl Shared {
    fn change(&self, change: impl Fn(&mut Wish)) {
        let _ = self.wish.try_update(SeqCst, SeqCst, |n| {
            let mut wish = Wish::unpack(n);
            change(&mut wish);
            Some(wish.pack())
        });
    }
}

enum Note {
    Heard(Output),
    /// The recorder was switched on or off.
    Fresh,
    Lost,
}

/// Listens until it is dropped.
pub struct Keys {
    shared: Arc<Shared>,
    layout: Layout,
    notes: Sender<Note>,
    run_loop: RunLoop,
    listener: Option<JoinHandle<()>>,
}

struct RunLoop(CFRetained<CFRunLoop>);
// SAFETY: stopping a run loop is allowed from any thread, and that is all we do with it.
unsafe impl Send for RunLoop {}
unsafe impl Sync for RunLoop {}

impl Keys {
    /// Needs the typing permission. `events` is called on a thread of its own and may take its time.
    /// Best called on the main thread, where the names of the keys can be read at once.
    pub fn start(shortcut: Shortcut, events: impl Fn(KeyEvent) + Send + Sync + 'static) -> Result<Keys> {
        let shared = Arc::new(Shared { wish: AtomicU64::new(Wish::new(&shortcut).pack()), quit: AtomicBool::new(false) });
        let layout = Layout::default();
        layout.refresh();
        let (notes, inbox) = channel();
        let (ready, is_ready) = channel();
        let listener = std::thread::Builder::new().name("shortcut".into()).spawn({
            let (shared, notes) = (shared.clone(), notes.clone());
            move || listen(&shared, &notes, &ready)
        })?;
        let run_loop = is_ready.recv().ok().flatten().ok_or_else(|| anyhow!("macOS does not let SpeakUp hear the shortcut yet."))?;
        std::thread::Builder::new().name("shortcut events".into()).spawn({
            let (shared, layout) = (shared.clone(), layout.clone());
            move || report(&inbox, &shared, &layout, &events)
        })?;
        Ok(Keys { shared, layout, notes, run_loop, listener: Some(listener) })
    }

    pub fn set_shortcut(&self, shortcut: Shortcut) {
        let new = Wish::new(&shortcut);
        self.shared.change(|wish| *wish = Wish { busy: wish.busy, recording: wish.recording, ..new });
    }

    /// While this is on, no key reaches any app and the shortcut does nothing.
    pub fn record(&self, on: bool) {
        self.layout.refresh();
        let _ = self.notes.send(Note::Fresh);
        self.shared.change(|wish| wish.recording = on);
    }

    /// A dictation is running, so Esc and the user's own keys and clicks matter.
    pub fn set_busy(&self, busy: bool) {
        self.shared.change(|wish| wish.busy = busy);
    }
}

impl Drop for Keys {
    fn drop(&mut self) {
        self.shared.quit.store(true, SeqCst);
        self.run_loop.0.stop();
        // Wait until the tap is gone, so that a new one never works next to the old one.
        if let Some(listener) = self.listener.take() {
            let _ = listener.join();
        }
    }
}

/// Turns what the listener heard into events, away from the thread the Mac waits for.
fn report(inbox: &Receiver<Note>, shared: &Shared, layout: &Layout, events: &dyn Fn(KeyEvent)) {
    crate::in_a_hurry();
    let mut recorder = Recorder::default();
    while let Ok(note) = inbox.recv() {
        events(match note {
            Note::Fresh => {
                recorder = Recorder::default();
                continue;
            }
            Note::Lost => KeyEvent::Lost,
            Note::Heard(Output::Down) => KeyEvent::Down,
            Note::Heard(Output::Up) => KeyEvent::Up,
            Note::Heard(Output::Interrupted) => KeyEvent::Interrupted,
            Note::Heard(Output::Escape) => KeyEvent::Escape,
            Note::Heard(Output::UserTyped) => KeyEvent::UserTyped,
            Note::Heard(Output::UserClicked) => KeyEvent::UserClicked,
            Note::Heard(Output::Record(input)) => {
                // Keys that were on their way when the recorder was already done.
                if !Wish::unpack(shared.wish.load(SeqCst)).recording {
                    continue;
                }
                let event = recorder.input(input, |code| layout.name(code));
                if matches!(event, KeyEvent::Recorded(_) | KeyEvent::RecordingCancelled) {
                    shared.change(|wish| wish.recording = false);
                }
                event
            }
        });
    }
}

/// Everything the callback uses. It lives on the listening thread only.
struct Ear<'a> {
    shared: &'a Shared,
    notes: &'a Sender<Note>,
    machine: RefCell<Machine>,
    tap: RefCell<Option<CFRetained<CFMachPort>>>,
    lost: Cell<bool>,
}

impl Ear<'_> {
    fn tell(&self, output: Option<Output>) {
        if let Some(output) = output {
            let _ = self.notes.send(Note::Heard(output));
        }
    }

    /// macOS switches a tap off that answered too late, and after sleep. Without the permission it must
    /// stay off: a dead tap can hold up every keyboard.
    fn revive(&self) {
        if !ax::trusted() {
            self.lost.set(true);
        } else if let Some(tap) = self.tap.borrow().as_ref() {
            CGEvent::tap_enable(tap, true);
        }
    }

    /// A release can be missed while a password field has the keyboard, or when the Mac goes to sleep.
    /// Then nobody would ever stop listening, so the keyboard itself is asked.
    fn check_release(&self) {
        let mut machine = self.machine.borrow_mut();
        if machine.held().is_some_and(|code| !is_down(code)) {
            self.tell(machine.let_go());
        }
    }
}

fn is_down(code: u16) -> bool {
    [CGEventSourceStateID::HIDSystemState, CGEventSourceStateID::CombinedSessionState].into_iter().any(|state| {
        CGEventSource::key_state(state, code) || machine::modifier_is_down(code, CGEventSource::flags_state(state).0)
    })
}

fn listen(shared: &Shared, notes: &Sender<Note>, ready: &Sender<Option<RunLoop>>) {
    crate::in_a_hurry();
    let ear = Ear { shared, notes, machine: RefCell::default(), tap: RefCell::default(), lost: Cell::new(false) };
    let mask = [
        CGEventType::KeyDown,
        CGEventType::KeyUp,
        CGEventType::FlagsChanged,
        CGEventType::LeftMouseDown,
        CGEventType::RightMouseDown,
        CGEventType::OtherMouseDown,
    ]
    .into_iter()
    .fold(0u64, |mask, kind| mask | 1 << kind.0);
    // Without the permission macOS would give us a tap that stays silent.
    let tap = ax::trusted().then(|| unsafe {
        CGEvent::tap_create(
            CGEventTapLocation::SessionEventTap,
            CGEventTapPlacement::HeadInsertEventTap,
            CGEventTapOptions::Default,
            mask,
            Some(heard),
            (&raw const ear).cast_mut().cast(),
        )
    });
    let parts = tap.flatten().and_then(|tap| Some((CFMachPort::new_run_loop_source(None, Some(&tap), 0)?, tap, CFRunLoop::current()?)));
    let Some((source, tap, run_loop)) = parts else {
        let _ = ready.send(None);
        return;
    };
    *ear.tap.borrow_mut() = Some(tap.clone());
    run_loop.add_source(Some(&source), unsafe { kCFRunLoopCommonModes });
    let _ = ready.send(Some(RunLoop(run_loop.clone())));

    while !shared.quit.load(SeqCst) && !ear.lost.get() {
        CFRunLoop::run_in_mode(unsafe { kCFRunLoopDefaultMode }, CHECK_SECONDS, false);
        if !ax::trusted() {
            ear.lost.set(true);
        } else if !CGEvent::tap_is_enabled(&tap) {
            ear.revive();
        }
        ear.check_release();
    }

    CGEvent::tap_enable(&tap, false);
    run_loop.remove_source(Some(&source), unsafe { kCFRunLoopCommonModes });
    tap.invalidate();
    ear.tell(ear.machine.borrow_mut().let_go());
    if ear.lost.get() && !shared.quit.load(SeqCst) {
        let _ = notes.send(Note::Lost);
    }
}

/// Called by macOS for every key and click. Returning null keeps the event from every app.
unsafe extern "C-unwind" fn heard(_: CGEventTapProxy, kind: CGEventType, event: NonNull<CGEvent>, info: *mut c_void) -> *mut CGEvent {
    // SAFETY: `ear` outlives the tap, and both belong to this thread.
    let ear = unsafe { &*info.cast::<Ear>() };
    if kind == CGEventType::TapDisabledByTimeout || kind == CGEventType::TapDisabledByUserInput {
        ear.revive();
        return event.as_ptr();
    }
    let field = |field| CGEvent::integer_value_field(Some(unsafe { event.as_ref() }), field);
    if field(CGEventField::EventSourceUserData) == TAG {
        return event.as_ptr();
    }
    let kind = match kind {
        CGEventType::KeyDown => Kind::KeyDown { repeat: field(CGEventField::KeyboardEventAutorepeat) != 0 },
        CGEventType::KeyUp => Kind::KeyUp,
        CGEventType::FlagsChanged => Kind::Modifier,
        _ => Kind::Click,
    };
    let code = if kind == Kind::Click { 0 } else { field(CGEventField::KeyboardEventKeycode) as u16 };
    let input = Input { kind, code, flags: CGEvent::flags(Some(unsafe { event.as_ref() })).0 };
    let (keep, output) = ear.machine.borrow_mut().input(Wish::unpack(ear.shared.wish.load(SeqCst)), input);
    ear.tell(output);
    if keep { std::ptr::null_mut() } else { event.as_ptr() }
}
