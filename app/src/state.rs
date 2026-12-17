//! Everything the window shows, in one place.
//!
//! Views read `State` and send a `Command` when something is clicked. What a command does is up to the
//! backend: the real one talks to the microphone, the speech engine and the disk; the demo one only
//! pretends, so every screen can be looked at and tested without any of that.

use gpui::{App, AppContext as _, Context, Entity, Global, SharedString};
use speakup_core::{Entry, Keep, Mic, ModelInfo, ModelState, Settings, catalog::CATALOG};
use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
    time::Instant,
};

pub struct State {
    pub settings: Settings,
    /// In the order of the catalog.
    pub models: Vec<Model>,
    /// Free space on the disk the models go to.
    pub free_bytes: u64,
    pub engine: Engine,
    /// Newest first.
    pub history: Vec<Entry>,
    /// What was deleted last, for as long as it can be brought back.
    pub deleted: Option<Deleted>,
    /// Inputs the Mac has right now, real ones first.
    pub mics: Vec<Mic>,
    /// How loud each input is, by its uid, 0 to 1. Filled only while the list of inputs is on screen.
    pub mic_levels: HashMap<String, Arc<Level>>,
    /// How loud the microphone in use is, while dictating.
    pub level: Arc<Level>,
    pub allowed: Allowed,
    pub phase: Phase,
    /// The words of the running dictation: what is settled, and the guess after it.
    pub settled: SharedString,
    pub guess: SharedString,
    /// The words are landing at the cursor right now, so the pill does not repeat them.
    pub typing_live: bool,
    pub recorder: Recorder,
    backend: Option<Box<dyn Backend>>,
}

pub struct Model {
    pub info: &'static ModelInfo,
    pub state: ModelState,
}

/// The speech engine.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Engine {
    /// No model was chosen yet.
    #[default]
    Empty,
    Loading,
    Ready,
    Failed(String),
}

#[derive(Clone, Debug)]
pub struct Deleted {
    pub entries: Vec<Entry>,
    pub at: Instant,
    /// Keep history was lowered and that deleted these. Undo puts the setting back too, or the next
    /// dictation would delete them again.
    pub keep: Option<Keep>,
}

impl Deleted {
    /// Puts entries aside for Undo. A second deletion while Undo still shows joins the first, so one
    /// Undo brings back both, and the Keep history setting from before the first.
    pub fn put_aside(deleted: &mut Option<Deleted>, entries: Vec<Entry>, keep: Option<Keep>) {
        match deleted {
            Some(pending) if pending.at.elapsed() < crate::window::footer::UNDO => {
                pending.entries.extend(entries);
                pending.keep = pending.keep.or(keep);
                pending.at = Instant::now();
            }
            _ => *deleted = Some(Deleted { entries, at: Instant::now(), keep }),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Permission {
    /// macOS has not asked yet.
    #[default]
    Unasked,
    Denied,
    /// macOS lets SpeakUp use only some apps ("Choose Apps"). It looks granted, but the shortcut stays silent.
    Partial,
    Granted,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Allowed {
    pub microphone: Permission,
    pub accessibility: Permission,
}

impl Allowed {
    pub fn everything(&self) -> bool {
        self.microphone == Permission::Granted && self.accessibility == Permission::Granted
    }
}

/// What the pill at the bottom of the screen shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Phase {
    #[default]
    Idle,
    /// The key is down and the microphone is opening.
    Opening,
    Listening { since: Instant },
    /// The key is up and the last words are on their way.
    Finishing,
    Done(Outcome),
    Problem(Problem),
}

impl Phase {
    pub fn is_busy(&self) -> bool {
        matches!(self, Phase::Opening | Phase::Listening { .. } | Phase::Finishing)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Typed { words: usize, app: Option<String> },
    /// There was no text field, so the words wait on the clipboard.
    Copied { words: usize },
    Nothing,
    Cancelled,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Problem {
    NoModel,
    NoMicrophone,
    MicrophoneNotAllowed,
    AccessibilityNotAllowed,
    /// A password field: nothing is typed there and nothing is kept.
    Password,
    /// The engine gave up in the middle of a dictation. The model itself loaded, and the next one may work.
    Stopped,
    /// The model could not be loaded or run at all.
    Other(String),
}

/// The shortcut field.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Recorder {
    #[default]
    Off,
    /// Waiting for a key. `held` shows the modifiers that are down so far.
    Waiting { held: String },
    /// That one cannot be used. Still waiting for another.
    Refused { tried: String, why: &'static str },
}

/// What the user can ask for.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Download(&'static str),
    Pause(&'static str),
    /// Stops a download and removes what was loaded so far.
    CancelDownload(&'static str),
    Use(&'static str),
    Remove(&'static str),
    OpenPage(&'static str),
    ShowModelsInFinder,

    Copy(u64),
    Delete(u64),
    DeleteAll,
    UndoDelete,
    /// The newest one, from the menu bar.
    CopyLast,

    RecordShortcut,
    StopRecordingShortcut,
    /// The list of inputs is on screen, so show how loud each one is.
    WatchMics(bool),
    AllowMicrophone,
    AllowAccessibility,

    /// Start talking, as if the shortcut was pressed. The words go to whatever has the keyboard.
    Start,
    Stop,
    Cancel,
}

pub trait Backend: 'static {
    /// Once, when the state exists: fill it.
    fn started(&mut self, state: &mut State, cx: &mut Context<State>);
    fn act(&mut self, command: Command, state: &mut State, cx: &mut Context<State>);
    /// Another thread reported something.
    fn happened(&mut self, _state: &mut State, _cx: &mut Context<State>) {}
    /// The user changed a setting. `state.settings` already has the new values.
    fn changed(&mut self, before: &Settings, state: &mut State, cx: &mut Context<State>);
}

struct GlobalState(Entity<State>);
impl Global for GlobalState {}

/// The one `State` of the app.
pub fn state(cx: &App) -> Entity<State> {
    cx.global::<GlobalState>().0.clone()
}

/// Sends a command from any click handler.
pub fn act(command: Command, cx: &mut App) {
    state(cx).update(cx, |state, cx| state.act(command, cx));
}

/// Changes settings from any click handler.
pub fn change(cx: &mut App, f: impl FnOnce(&mut Settings)) {
    state(cx).update(cx, |state, cx| state.change(cx, f));
}

impl State {
    pub fn install(settings: Settings, backend: Box<dyn Backend>, cx: &mut App) -> Entity<State> {
        let state = cx.new(|_| State {
            settings,
            models: CATALOG.iter().map(|info| Model { info, state: ModelState::Absent }).collect(),
            free_bytes: 0,
            engine: Engine::Empty,
            history: Vec::new(),
            deleted: None,
            mics: Vec::new(),
            mic_levels: HashMap::new(),
            level: Arc::default(),
            allowed: Allowed::default(),
            phase: Phase::Idle,
            settled: SharedString::default(),
            guess: SharedString::default(),
            typing_live: false,
            recorder: Recorder::Off,
            backend: Some(backend),
        });
        cx.set_global(GlobalState(state.clone()));
        state.update(cx, |state, cx| state.with_backend(cx, |backend, state, cx| backend.started(state, cx)));
        state
    }

    pub fn act(&mut self, command: Command, cx: &mut Context<Self>) {
        self.with_backend(cx, |backend, state, cx| backend.act(command, state, cx));
    }

    pub fn happened(&mut self, cx: &mut Context<Self>) {
        self.with_backend(cx, |backend, state, cx| backend.happened(state, cx));
    }

    /// The backend changes the state it belongs to, so it steps out of it for the moment of the call.
    fn with_backend(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut dyn Backend, &mut Self, &mut Context<Self>)) {
        if let Some(mut backend) = self.backend.take() {
            f(backend.as_mut(), self, cx);
            self.backend = Some(backend);
            cx.notify();
        }
    }

    pub fn change(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Settings)) {
        let before = self.settings.clone();
        f(&mut self.settings);
        if before == self.settings {
            return;
        }
        self.with_backend(cx, |backend, state, cx| backend.changed(&before, state, cx));
    }

    pub fn model(&self, id: &str) -> Option<&Model> {
        self.models.iter().find(|m| m.info.id == id)
    }

    /// The speech model in use, if its file is here.
    pub fn in_use(&self) -> Option<&Model> {
        self.model(self.settings.model.as_deref()?).filter(|m| m.state == ModelState::Ready)
    }

    /// Space the downloaded models take.
    pub fn used_bytes(&self) -> u64 {
        self.models.iter().filter(|m| m.state == ModelState::Ready).map(|m| m.info.bytes).sum()
    }

    /// Nothing is missing: talking would work right now.
    pub fn can_talk(&self) -> bool {
        self.in_use().is_some() && self.allowed.everything()
    }
}

/// A loudness that another thread writes and a view reads when it draws, 0 to 1.
#[derive(Debug, Default)]
pub struct Level(AtomicU32);

impl Level {
    pub fn set(&self, level: f32) {
        self.0.store(level.to_bits(), Ordering::Relaxed);
    }
    pub fn get(&self) -> f32 {
        f32::from_bits(self.0.load(Ordering::Relaxed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_brings_back_every_deletion_it_still_shows_for() {
        let entry = |id| Entry { id, ..Entry::default() };
        let mut deleted = None;
        Deleted::put_aside(&mut deleted, vec![entry(1), entry(2)], Some(Keep::Everything));
        Deleted::put_aside(&mut deleted, vec![entry(3)], None);
        Deleted::put_aside(&mut deleted, vec![entry(4)], Some(Keep::Last(10)));
        let deleted = deleted.unwrap();
        assert_eq!(deleted.entries.iter().map(|e| e.id).collect::<Vec<_>>(), [1, 2, 3, 4]);
        assert_eq!(deleted.keep, Some(Keep::Everything), "the setting from before the first lowering comes back");

        let mut old = Some(Deleted { entries: vec![entry(1)], at: Instant::now() - crate::window::footer::UNDO, keep: None });
        Deleted::put_aside(&mut old, vec![entry(2)], None);
        assert_eq!(old.unwrap().entries.len(), 1, "what can no longer be undone is not brought back later");
    }
}
