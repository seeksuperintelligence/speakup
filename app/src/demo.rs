//! A pretend backend: every button does something believable, nothing is recorded, downloaded or saved.
//! `SPEAKUP_DEMO=1` starts the app with it, and the screenshot tool uses it too.

use crate::state::{Allowed, Backend, Command, Deleted, Engine, Outcome, Permission, Phase, Recorder, State};
use gpui::{ClipboardItem, Context, Task};
use speakup_core::{Connection, Entry, Keep, Mic, MicChoice, ModelState, Settings, Shortcut, catalog::CATALOG};
use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[derive(Default)]
pub struct Demo {
    downloads: HashMap<&'static str, Task<()>>,
    talking: Option<Task<()>>,
    levels: Option<Task<()>>,
}

pub fn backend() -> (Settings, Box<dyn Backend>) {
    let settings = Settings {
        model: Some(CATALOG[0].id.into()),
        ..Settings::default()
    };
    (settings, Box::new(Demo::default()))
}

impl State {
    /// Fills everything with believable content.
    pub fn seed(&mut self) {
        self.free_bytes = 214_000_000_000;
        self.allowed = Allowed { microphone: Permission::Granted, accessibility: Permission::Granted };
        self.engine = Engine::Ready;
        for (ix, model) in self.models.iter_mut().enumerate() {
            model.state = match ix {
                0 | 3 => ModelState::Ready,
                1 => ModelState::Downloading { done: model.info.bytes * 43 / 100, speed: 18_000_000 },
                _ => ModelState::Absent,
            };
        }
        self.mics = vec![
            mic("EarPods", "EarPods Microphone", Connection::Usb, false),
            mic("BuiltIn", "MacBook Pro Microphone", Connection::BuiltIn, false),
            mic("AirPods", "AirPods Max", Connection::Bluetooth, true),
            mic("OBS", "OBS Virtual Microphone", Connection::Virtual, false),
        ];
        speakup_core::mic::sort(&mut self.mics);
        self.mic_levels = self.mics.iter().map(|m| (m.uid.clone(), Arc::default())).collect();
        self.history = history();
    }
}

fn mic(uid: &str, name: &str, connection: Connection, is_default: bool) -> Mic {
    Mic { uid: uid.into(), name: name.into(), connection, is_default }
}

/// Seconds ago, what was typed, what was heard when it differs, the app, how long it took.
const SAID: &[(i64, &str, &str, &str, f32)] = &[
    (190, "Hello, what are you doing? Are you fine?", "um Hello, what are you doing? uh Are you fine?", "Messages", 3.),
    (400, "Rename the app to SpeakUp, then build it again.", "", "Ghostty", 4.),
    (
        1300,
        "For the regression question, the cubic model will always have a slightly lower training error than the linear one, even when the true line is straight, because the extra terms bend to fit the noise. The test error goes the other way. I should check this.",
        "For the regression question, the the cubic model will always have a slightly lower training error than the linear one, um, even when the true line is straight, because the extra terms bend to fit the noise. The test error goes the other way. I should check this.",
        "Notes",
        18.,
    ),
    (5200, "Can you send me the notes from today’s lecture? I missed the second half.", "", "Messages", 5.),
    (50_000, "How do I keep a window at its last size?", "", "Safari", 3.),
    (59_000, "Make the tab highlight slide between the rows.", "", "Ghostty", 3.),
    (71_000, "I will be there in ten minutes, save me a seat.", "I I will be there in ten minutes, save me a seat.", "Messages", 4.),
    (160_000, "Ask if the project can be written in Rust, and if two people can share one repository for the final report.", "", "Notes", 9.),
    (172_000, "What is the difference between a mutex and a semaphore?", "", "ChatGPT", 4.),
];

fn history() -> Vec<Entry> {
    let now = now();
    SAID.iter()
        .enumerate()
        .map(|(ix, (ago, text, heard, app, seconds))| Entry {
            id: (SAID.len() - ix) as u64,
            at: now - ago,
            text: (*text).into(),
            heard: (*heard).into(),
            app: Some((*app).into()),
            seconds: *seconds,
            model: CATALOG[0].id.into(),
            levels: (0..24).map(|i| (speech_like(ix as f32 * 3.1 + i as f32 * 0.21) * 255.) as u8).collect(),
        })
        .collect()
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// Syllables inside words inside phrases, from three slow waves. Same input, same output.
pub fn speech_like(t: f32) -> f32 {
    let phrase = ((t * 0.9).sin() * 0.5 + 0.62).clamp(0., 1.);
    let word = ((t * 5.1).sin() * 0.5 + 0.5).powf(0.6);
    let syllable = 0.55 + 0.45 * (t * 23.).sin() * (t * 7.3).cos();
    (phrase * word * syllable).clamp(0.02, 1.)
}

const SENTENCE: &str = "Hello, what are you doing? Are you fine?";

impl Demo {
    fn download(&mut self, id: &'static str, state: &mut State, cx: &mut Context<State>) {
        let Some(model) = state.models.iter_mut().find(|m| m.info.id == id) else { return };
        let total = model.info.bytes;
        let mut done = match model.state {
            ModelState::Paused { done } | ModelState::Failed { done, .. } => done,
            _ => 0,
        };
        model.state = ModelState::Downloading { done, speed: 0 };
        let task = cx.spawn(async move |this, cx| {
            while done < total {
                cx.background_executor().timer(Duration::from_millis(100)).await;
                done = (done + total / 60).min(total);
                let speed = total / 6;
                if this.update(cx, |state, cx| state.set_model(id, ModelState::Downloading { done, speed }, cx)).is_err() {
                    return;
                }
            }
            this.update(cx, |state, cx| state.set_model(id, ModelState::Checking, cx)).ok();
            cx.background_executor().timer(Duration::from_millis(700)).await;
            this.update(cx, |state, cx| {
                state.set_model(id, ModelState::Ready, cx);
                if state.in_use().is_none() {
                    state.settings.model = Some(id.into());
                }
            })
            .ok();
        });
        self.downloads.insert(id, task);
    }

    fn talk(&mut self, state: &mut State, cx: &mut Context<State>) {
        state.phase = Phase::Opening;
        state.settled = "".into();
        state.guess = "".into();
        let started = Instant::now();
        self.talking = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(120)).await;
            this.update(cx, |state, cx| {
                state.phase = Phase::Listening { since: started };
                cx.notify();
            })
            .ok();
            let words: Vec<&str> = SENTENCE.split_inclusive(' ').collect();
            for tick in 0.. {
                cx.background_executor().timer(Duration::from_millis(16)).await;
                let t = started.elapsed().as_secs_f32();
                let done = this.update(cx, |state, cx| {
                    state.level.set(speech_like(t));
                    if tick % 16 == 0 {
                        let n = ((t - 0.6).max(0.) / 0.32) as usize;
                        let settled = n.min(words.len());
                        state.settled = words[..settled].concat().into();
                        state.guess = words.get(settled).copied().unwrap_or_default().into();
                        cx.notify();
                    }
                });
                if done.is_err() {
                    return;
                }
            }
        }));
    }

    fn finish(&mut self, outcome: Outcome, state: &mut State, cx: &mut Context<State>) {
        state.phase = if outcome == Outcome::Cancelled { Phase::Done(outcome.clone()) } else { Phase::Finishing };
        state.level.set(0.);
        self.talking = Some(cx.spawn(async move |this, cx| {
            for (wait, phase) in [(400, Phase::Done(outcome)), (1200, Phase::Idle)] {
                cx.background_executor().timer(Duration::from_millis(wait)).await;
                this.update(cx, |state, cx| {
                    state.phase = phase;
                    cx.notify();
                })
                .ok();
            }
        }));
    }
}

impl State {
    fn set_model(&mut self, id: &str, to: ModelState, cx: &mut Context<Self>) {
        if let Some(model) = self.models.iter_mut().find(|m| m.info.id == id) {
            model.state = to;
            cx.notify();
        }
    }
}

impl Backend for Demo {
    fn started(&mut self, state: &mut State, _: &mut Context<State>) {
        state.seed();
    }

    fn act(&mut self, command: Command, state: &mut State, cx: &mut Context<State>) {
        match command {
            Command::Download(id) => self.download(id, state, cx),
            Command::Pause(id) => {
                self.downloads.remove(id);
                if let Some(ModelState::Downloading { done, .. }) = state.model(id).map(|m| m.state.clone()) {
                    state.set_model(id, ModelState::Paused { done }, cx);
                }
            }
            Command::CancelDownload(id) | Command::Remove(id) => {
                self.downloads.remove(id);
                state.set_model(id, ModelState::Absent, cx);
            }
            Command::Use(id) => state.settings.model = Some(id.into()),
            Command::OpenPage(id) => {
                if let Some(model) = state.model(id) {
                    cx.open_url(&model.info.page());
                }
            }
            Command::ShowModelsInFinder => {}
            Command::Copy(id) => {
                if let Some(entry) = state.history.iter().find(|e| e.id == id) {
                    cx.write_to_clipboard(ClipboardItem::new_string(entry.text.clone()));
                }
            }
            Command::Delete(id) => {
                let (gone, kept) = std::mem::take(&mut state.history).into_iter().partition(|e| e.id == id);
                state.history = kept;
                state.deleted = Some(Deleted { entries: gone, at: Instant::now(), keep: None });
            }
            Command::DeleteAll => {
                let gone = std::mem::take(&mut state.history);
                state.deleted = Some(Deleted { entries: gone, at: Instant::now(), keep: None });
            }
            Command::UndoDelete => {
                if let Some(deleted) = state.deleted.take() {
                    state.settings.keep = deleted.keep.unwrap_or(state.settings.keep);
                    state.history.extend(deleted.entries);
                    state.history.sort_by_key(|e| std::cmp::Reverse(e.id));
                }
            }
            Command::CopyLast => {
                if let Some(entry) = state.history.first() {
                    cx.write_to_clipboard(ClipboardItem::new_string(entry.text.clone()));
                }
            }
            Command::RecordShortcut => {
                state.recorder = Recorder::Waiting { held: String::new() };
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(Duration::from_secs(3)).await;
                    this.update(cx, |state, cx| {
                        if state.recorder != Recorder::Off {
                            state.recorder = Recorder::Off;
                            state.settings.shortcut = Shortcut::modifier(63).expect("a modifier");
                            cx.notify();
                        }
                    })
                    .ok();
                })
                .detach();
            }
            Command::StopRecordingShortcut => state.recorder = Recorder::Off,
            Command::WatchMics(on) => {
                self.levels = on.then(|| {
                    let levels: Vec<_> = state.mics.iter().filter_map(|m| state.mic_levels.get(&m.uid).cloned()).collect();
                    let started = Instant::now();
                    cx.background_executor().spawn(async move {
                        loop {
                            for (ix, level) in levels.iter().enumerate() {
                                level.set(speech_like(started.elapsed().as_secs_f32() + ix as f32) * [0.9, 0.5, 0.25, 0.][ix % 4]);
                            }
                            smol_sleep().await;
                        }
                    })
                });
            }
            Command::AllowMicrophone => state.allowed.microphone = Permission::Granted,
            Command::AllowAccessibility => state.allowed.accessibility = Permission::Granted,
            Command::Start => self.talk(state, cx),
            Command::Stop => self.finish(Outcome::Typed { words: 8, app: Some("Messages".into()) }, state, cx),
            Command::Cancel => self.finish(Outcome::Cancelled, state, cx),
        }
    }

    fn changed(&mut self, before: &Settings, state: &mut State, _: &mut Context<State>) {
        if let Keep::Last(n) = state.settings.keep
            && state.history.len() > n as usize
        {
            let gone = state.history.split_off(n as usize);
            state.deleted = Some(Deleted { entries: gone, at: Instant::now(), keep: Some(before.keep) });
        }
        if state.settings.mic == MicChoice::SameAsMac {
            log::debug!("demo: the microphone follows the Mac");
        }
    }
}

/// A short wait on a background thread, where the app's timers are out of reach.
async fn smol_sleep() {
    let (sender, receiver) = futures::channel::oneshot::channel::<()>();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(16));
        sender.send(()).ok();
    });
    receiver.await.ok();
}
