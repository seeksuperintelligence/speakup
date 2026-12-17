//! The real backend: joins the shortcut, the microphone, the speech engine, the typing and the disk.
//!
//! Everything slow happens on other threads. They report through one channel, and `Live::happened`
//! handles the reports one after the other on the main thread. So there is one place where the state
//! changes, and no lock around it.

mod gesture;
mod lights;
mod microphone;
mod settings;
mod talk;

use crate::pages::settings::mics::watched;
use crate::state::{Allowed, Backend, Command, Deleted, Engine as EngineState, Permission, Phase, Recorder, State};
use anyhow::Result;
use futures::{
    StreamExt,
    channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded},
};
use gesture::Gesture;
use lights::Lights;
use gpui::{BackgroundExecutor, Context};
use microphone::Microphone;
use speakup_audio as audio;
use speakup_core::{Mic, ModelState, Settings, catalog};
use speakup_mac::{
    apps,
    keys::{KeyEvent, Keys},
    permissions,
    sounds::Sounds,
    typist::{Place, Report, Typist, TypistEvent},
};
use speakup_speech::{self as speech, Engine};
use speakup_store::{Downloads, Store};
use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};
use talk::Take;

/// What other threads report.
enum Happened {
    Key(KeyEvent),
    Speech(speech::Event),
    /// The microphone was opened for this dictation, or could not be.
    Opened(u64, Result<Microphone>),
    Mic(u64, audio::Event),
    /// Where the words can go.
    Place(u64, Place, Typist),
    Typing(u64, TypistEvent),
    /// The last word is typed.
    Typed(u64, Report),
    Download(&'static str, ModelState),
    Mics(Vec<Mic>),
    Allowed(Allowed),
    /// A tap may be over now.
    Tick,
    TooLong(u64),
    /// The message in the pill was there long enough.
    Hide(u64),
    FreeBytes(u64),
    /// Time to measure the free space again.
    LookAtDisk,
}

/// Reports from any thread.
#[derive(Clone)]
struct Reports(UnboundedSender<Happened>);

impl Reports {
    fn send(&self, happened: Happened) {
        // Nobody listens any more only while the app quits.
        self.0.unbounded_send(happened).ok();
    }

    /// Runs something slow on a thread of its own and reports its result.
    fn after(&self, work: impl FnOnce() -> Happened + Send + 'static) {
        let reports = self.clone();
        std::thread::spawn(move || reports.send(work()));
    }
}

pub struct Live {
    store: Store,
    downloads: Downloads,
    models_dir: PathBuf,
    engine: Arc<Engine>,
    /// Missing until macOS lets us watch the keyboard.
    keys: Option<Keys>,
    sounds: Sounds,
    reports: Reports,
    executor: Option<BackgroundExecutor>,
    receiver: Option<UnboundedReceiver<Happened>>,
    inbox: Rc<RefCell<VecDeque<Happened>>>,
    _watch: Option<audio::Watch>,
    meters: Option<audio::Meters>,
    gesture: Gesture,
    /// Oldest first. Usually one, or a second one that began while the first is still being finished.
    takes: Vec<Take>,
    last_id: u64,
    /// The dictation whose text field is being looked for, or was found.
    looking_for: u64,
    /// Counts what the pill shows, so that an old timer does not hide something new.
    shown: u64,
    /// Free space will be measured again soon.
    disk_later: bool,
    /// The light behind new words.
    lights: Lights,
}

/// Everything that has to work before there is a window. The settings come first, because the window needs them.
pub fn backend(dir: &Path) -> Result<(Settings, Box<dyn Backend>)> {
    let store = Store::open(dir)?;
    let mut settings = store.settings();
    if store.is_new() {
        settings::import(&store, &mut settings);
    }
    // The screen can only show what the app offers, so a number it does not offer becomes the choice it
    // shows, before the first dictation shortens the history to the old number.
    let keep = settings.keep.offered();
    if keep != settings.keep {
        settings.keep = keep;
        if let Err(error) = store.save_settings(&settings) {
            log::error!("the settings could not be saved: {error:#}");
        }
    }
    let (sender, receiver) = unbounded();
    let reports = Reports(sender);
    let models_dir = dir.join("models");
    let downloads = Downloads::new(models_dir.clone(), {
        let reports = reports.clone();
        move |id, state| reports.send(Happened::Download(id, state))
    });
    let engine = Engine::start(speech::Config { vad_model: dir.join("voice-finder.gguf"), unload_after: unload_after() }, {
        let reports = reports.clone();
        move |event| reports.send(Happened::Speech(event))
    });
    let live = Live {
        store,
        downloads,
        models_dir,
        engine: Arc::new(engine),
        keys: None,
        sounds: Sounds::new(),
        reports,
        executor: None,
        receiver: Some(receiver),
        inbox: Rc::default(),
        _watch: None,
        meters: None,
        gesture: Gesture::default(),
        takes: Vec::new(),
        last_id: 0,
        looking_for: 0,
        shown: 0,
        disk_later: false,
        lights: Lights::default(),
    };
    Ok((settings, Box::new(live)))
}

impl Backend for Live {
    fn started(&mut self, state: &mut State, cx: &mut Context<State>) {
        state.history = self.store.history();
        for model in &mut state.models {
            model.state = self.downloads.state(model.info.id);
        }
        state.mics = audio::inputs();
        state.allowed = allowed();
        self.executor = Some(cx.background_executor().clone());
        self.look_at_disk();
        self.listen(cx);
        self.watch_keys(state);
        self.wish(state);
        self.load(state);

        let reports = self.reports.clone();
        self._watch = audio::Watch::start(move || reports.send(Happened::Mics(audio::inputs())))
            .inspect_err(|error| log::warn!("changes of the microphones go unnoticed: {error:#}"))
            .ok();
        self.watch_permissions(state.allowed);
    }

    fn act(&mut self, command: Command, state: &mut State, cx: &mut Context<State>) {
        match command {
            Command::Download(id) => self.downloads.start(id),
            Command::Pause(id) => self.downloads.pause(id),
            Command::CancelDownload(id) => {
                self.downloads.cancel(id);
                self.look_at_disk();
            }
            Command::Use(id) => self.use_model(id, state),
            Command::Remove(id) => self.remove_model(id, state),
            Command::OpenPage(id) => {
                if let Some(info) = catalog::find(id) {
                    cx.open_url(&info.page());
                }
            }
            Command::ShowModelsInFinder => apps::reveal_in_finder(&self.models_dir),

            Command::Copy(id) => {
                if let Some(entry) = state.history.iter().find(|entry| entry.id == id) {
                    apps::copy(&entry.text);
                }
            }
            Command::CopyLast => {
                if let Some(entry) = state.history.first() {
                    apps::copy(&entry.text);
                }
            }
            Command::Delete(id) => self.forget(|entry| entry.id == id, state),
            Command::DeleteAll => self.forget(|_| true, state),
            Command::UndoDelete => {
                if let Some(deleted) = state.deleted.take() {
                    if let Some(keep) = deleted.keep {
                        state.settings.keep = keep;
                        self.save(state);
                    }
                    self.store.restore(&deleted.entries);
                    state.history = self.store.history();
                }
            }

            Command::RecordShortcut => match &self.keys {
                Some(keys) => {
                    keys.record(true);
                    state.recorder = Recorder::Waiting { held: String::new() };
                }
                None => permissions::ask_accessibility(),
            },
            Command::StopRecordingShortcut => {
                if let Some(keys) = &self.keys {
                    keys.record(false);
                }
                state.recorder = Recorder::Off;
            }
            Command::WatchMics(on) => self.watch_mics(on, state),
            Command::AllowMicrophone => self.ask_microphone(),
            Command::AllowAccessibility => permissions::ask_accessibility(),

            Command::Start => {
                self.gesture.started_elsewhere();
                self.start(true, state);
            }
            Command::Stop => self.finish(state),
            Command::Cancel => self.cancel(state),
        }
    }

    fn changed(&mut self, before: &Settings, state: &mut State, _: &mut Context<State>) {
        self.apply(before, state);
    }

    fn happened(&mut self, state: &mut State, _: &mut Context<State>) {
        loop {
            // Taken out one at a time, so that handling one can never meet a borrowed inbox.
            let Some(next) = self.inbox.borrow_mut().pop_front() else { break };
            self.handle(next, state);
        }
    }
}

impl Live {
    fn later(&self, wait: Duration, happened: Happened) {
        let Some(executor) = self.executor.clone() else { return };
        let reports = self.reports.clone();
        let timer = executor.timer(wait);
        executor
            .spawn(async move {
                timer.await;
                reports.send(happened);
            })
            .detach();
    }

    /// Brings the reports of the other threads to the main thread.
    fn listen(&mut self, cx: &mut Context<State>) {
        let Some(mut receiver) = self.receiver.take() else { return };
        let (inbox, lights) = (self.inbox.clone(), self.lights.clone());
        cx.spawn(async move |state, cx| {
            while let Some(first) = receiver.next().await {
                inbox.borrow_mut().push_back(first);
                // Everything that is waiting goes along, so a slow frame is followed by one update, not by twenty.
                while let Ok(more) = receiver.try_recv() {
                    inbox.borrow_mut().push_back(more);
                }
                if state.update(cx, |state, cx| state.happened(cx)).is_err() {
                    return;
                }
                lights.shine();
            }
        })
        .detach();
    }

    fn handle(&mut self, happened: Happened, state: &mut State) {
        match happened {
            Happened::Key(event) => self.key(event, state),
            Happened::Speech(event) => self.speech(event, state),
            Happened::Opened(take, recording) => self.opened(take, recording, state),
            Happened::Mic(take, event) => self.mic(take, event, state),
            Happened::Place(take, place, typist) => self.place(take, place, typist, state),
            Happened::Typing(take, event) => self.typing(take, event, state),
            Happened::Typed(take, report) => self.typed(take, report, state),
            Happened::Download(id, to) => self.downloaded(id, to, state),
            Happened::Mics(mics) => {
                if mics != state.mics {
                    state.mics = mics;
                    if self.meters.is_some() {
                        self.watch_mics(true, state);
                    }
                }
            }
            Happened::Allowed(allowed) => {
                state.allowed = allowed;
                self.watch_keys(state);
            }
            Happened::Tick => {
                let act = self.gesture.tick(Instant::now());
                self.perform(act, state);
            }
            Happened::TooLong(take) => {
                if self.takes.last().is_some_and(|newest| newest.is(take)) {
                    self.finish(state);
                }
            }
            Happened::Hide(shown) => {
                if shown == self.shown && !state.phase.is_busy() {
                    state.phase = Phase::Idle;
                }
            }
            Happened::FreeBytes(bytes) => self.measured(bytes, state),
            Happened::LookAtDisk => {
                self.disk_later = false;
                self.look_at_disk();
            }
        }
    }

    fn speech(&mut self, event: speech::Event, state: &mut State) {
        use speech::Event;
        match event {
            Event::Loading(_) => state.engine = EngineState::Loading,
            Event::Ready { load_ms, warm_ms, .. } => {
                log::info!("the model is ready: {load_ms} ms to load, {warm_ms} ms to warm up");
                state.engine = EngineState::Ready;
                leave_at_once_on_quit();
                #[cfg(feature = "rehearsal")]
                microphone::press_keys({
                    let reports = self.reports.clone();
                    move |key| reports.send(Happened::Key(key))
                });
            }
            Event::LoadFailed { why, .. } => state.engine = EngineState::Failed(why),
            Event::Unloaded => state.engine = EngineState::Empty,
            other => self.heard(other, state),
        }
    }

    /// Starts to watch the keyboard as soon as macOS allows it, and stops when it no longer does.
    fn watch_keys(&mut self, state: &mut State) {
        if state.allowed.accessibility != Permission::Granted {
            self.keys = None;
            state.recorder = Recorder::Off;
        } else if self.keys.is_none() && !scripted_keys() {
            let reports = self.reports.clone();
            match Keys::start(state.settings.shortcut.clone(), move |event| reports.send(Happened::Key(event))) {
                Ok(keys) => self.keys = Some(keys),
                Err(error) => log::error!("the shortcut does not work: {error:#}"),
            }
        }
    }

    /// macOS does not say when a permission changes, so look once a second. The question costs next to nothing.
    fn watch_permissions(&self, mut known: Allowed) {
        let reports = self.reports.clone();
        std::thread::spawn(move || {
            while !reports.0.is_closed() {
                std::thread::sleep(Duration::from_secs(1));
                let now = allowed();
                if now != known {
                    known = now;
                    reports.send(Happened::Allowed(now));
                }
            }
        });
    }

    fn ask_microphone(&self) {
        match permissions::microphone() {
            permissions::Microphone::Unasked => {
                let reports = self.reports.clone();
                permissions::ask_microphone(move |_| reports.send(Happened::Allowed(allowed())));
            }
            _ => permissions::open_microphone_settings(),
        }
    }

    /// Levels for the list of inputs.
    fn watch_mics(&mut self, on: bool, state: &mut State) {
        self.meters = None;
        if !on {
            // Empty levels tell another list that is still on screen to ask again.
            state.mic_levels.clear();
            return;
        }
        // Opening a Bluetooth headset lowers the quality of the music it plays, and opening an iPhone takes
        // that phone over, so those are only opened when they are the one in use anyway.
        let uids: Vec<String> = state
            .mics
            .iter()
            .filter(|mic| watched(mic, &state.settings.mic, &state.mics))
            .map(|mic| mic.uid.clone())
            .collect();
        state.mic_levels = uids.iter().map(|uid| (uid.clone(), Arc::default())).collect();
        let levels: HashMap<_, _> = state.mic_levels.clone();
        self.meters = Some(audio::Meters::start(uids, move |uid, level| {
            if let Some(slot) = levels.get(uid) {
                slot.set(level);
            }
        }));
    }

    fn forget(&mut self, which: impl Fn(&speakup_core::Entry) -> bool, state: &mut State) {
        let (gone, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut state.history).into_iter().partition(|entry| which(entry));
        state.history = kept;
        if gone.is_empty() {
            return;
        }
        self.store.delete(&gone.iter().map(|entry| entry.id).collect::<Vec<_>>());
        Deleted::put_aside(&mut state.deleted, gone, None);
    }
}

/// A rehearsal's keys come from `SPEAKUP_KEYS` alone. The real keyboard belongs to the person at the
/// Mac, and their Esc would end the rehearsal's dictation.
fn scripted_keys() -> bool {
    cfg!(feature = "rehearsal") && std::env::var_os("SPEAKUP_KEYS").is_some()
}

/// The app keeps the model loaded. A rehearsal can set `SPEAKUP_UNLOAD_AFTER=<ms>` to test that the
/// engine lets go of it after a quiet while and brings it back for the next dictation.
fn unload_after() -> Option<Duration> {
    if !cfg!(feature = "rehearsal") {
        return None;
    }
    std::env::var("SPEAKUP_UNLOAD_AFTER").ok()?.trim().parse().ok().map(Duration::from_millis)
}

/// What macOS allows right now.
fn allowed() -> Allowed {
    Allowed {
        microphone: match permissions::microphone() {
            permissions::Microphone::Unasked => Permission::Unasked,
            permissions::Microphone::Denied => Permission::Denied,
            permissions::Microphone::Granted => Permission::Granted,
        },
        accessibility: match permissions::accessibility() {
            permissions::Accessibility::No => Permission::Unasked,
            permissions::Accessibility::SomeApps => Permission::Partial,
            permissions::Accessibility::Yes => Permission::Granted,
        },
    }
}

/// The right to use this folder, as long as the returned value lives. `None` when another copy of the app has it.
pub fn only_copy(dir: &Path) -> Option<impl Sized + use<>> {
    speakup_store::lock(dir)
}

/// Ends the process before the destructors of the speech library run. They abort while a model is still
/// loaded, and macOS then says that SpeakUp quit unexpectedly. Handlers run in reverse order, so this one
/// has to be added after the library has loaded a model and added its own.
fn leave_at_once_on_quit() {
    unsafe extern "C" {
        fn atexit(handler: extern "C" fn()) -> i32;
        fn _exit(status: i32) -> !;
    }
    extern "C" fn leave() {
        // SAFETY: the app has finished quitting by now, and this only ends the process.
        unsafe { _exit(0) }
    }
    static ONCE: std::sync::Once = std::sync::Once::new();
    // SAFETY: `leave` lives as long as the process and cannot unwind.
    ONCE.call_once(|| {
        unsafe { atexit(leave) };
    });
}
