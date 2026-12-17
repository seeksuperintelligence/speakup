//! Dictations from the key going down to the entry in the history.
//!
//! Key down: the microphone, the engine and the text field are prepared at the same time, each on its own
//! thread. Sound that arrives before the model is loaded waits in the engine, so nothing is lost.
//! While talking, settled words go to the typist and into a draft on disk.
//! Key up: the engine hears the last syllable, the typist types the rest, the history gets its entry.
//!
//! The next dictation can begin while the one before is still being finished. Only the newest one listens
//! and shows in the pill, and they type one after the other, so their words cannot get mixed up.

use super::{Happened, Live, gesture::Act, microphone::Microphone};
use crate::state::{Engine as EngineState, Outcome, Permission, Phase, Problem, Recorder, State};
use gpui::SharedString;
use speakup_audio as audio;
use speakup_core::{Entry, Mic, Settings};
use speakup_mac::{
    apps,
    keys::KeyEvent,
    sounds::Tick,
    typist::{Place, Report, Typist, TypistEvent},
};
use speakup_speech::{self as speech, Engine, Speech};
use speakup_text::{self as text, LiveText};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

/// People let go of the key on their last syllable, so keep listening for a moment.
const LAST_SYLLABLE: Duration = Duration::from_millis(180);
/// Ends a hands-free dictation that was forgotten.
const LONGEST: Duration = Duration::from_secs(15 * 60);
const OUR_NAME: &str = "SpeakUp";

pub struct Take {
    id: u64,
    mic: String,
    started: Instant,
    line: Arc<Line>,
    recording: Option<Microphone>,
    place: Option<Where>,
    typist: Option<Typist>,
    /// Heard before it was known where the words go.
    early: String,
    /// Exists as soon as the place is known, because the first word has to fit what stands before it.
    text: Option<LiveText>,
    entry: Entry,
    /// The key is up.
    ending: bool,
    /// The engine has said its last word.
    all_heard: bool,
    /// The pill and the sound know of it. A press of the key may still turn out to be Command-C.
    shown: bool,
    /// The microphone has started to give sound.
    mic_on: bool,
}

/// Where the words go.
#[derive(Clone, Debug, PartialEq)]
enum Where {
    Field(text::Start),
    /// Our own window has the keyboard: the words are only shown.
    Here,
    Clipboard,
}

/// The way from the microphone to the engine. The engine cannot tell whose sound it gets, so a line is
/// closed for good before the next dictation opens its own.
struct Line {
    open: Mutex<bool>,
    engine: Arc<Engine>,
    loud: Mutex<Vec<f32>>,
}

impl Line {
    fn hear(&self, samples: &[f32], loudness: f32) {
        if *self.open.lock().expect("nothing in here panics") {
            self.engine.audio(samples);
            self.loud.lock().expect("nothing in here panics").push(loudness);
        }
    }

    /// Nothing more comes. Whoever says it first is right.
    fn end(&self) {
        if std::mem::take(&mut *self.open.lock().expect("nothing in here panics")) {
            self.engine.end();
        }
    }

    /// What comes from now on is not wanted.
    fn cut(&self) {
        *self.open.lock().expect("nothing in here panics") = false;
    }
}

impl Live {
    pub(super) fn key(&mut self, event: KeyEvent, state: &mut State) {
        match event {
            KeyEvent::Down => {
                let act = self.gesture.down(state.settings.trigger, Instant::now());
                if let Some(until) = self.gesture.waits_until() {
                    self.later(until.saturating_duration_since(Instant::now()), Happened::Tick);
                }
                self.perform(act, state);
            }
            KeyEvent::Up => {
                let act = self.gesture.up(Instant::now());
                if let Some(until) = self.gesture.waits_until() {
                    self.later(until.saturating_duration_since(Instant::now()), Happened::Tick);
                }
                self.perform(act, state);
            }
            // Option and a letter: that was a normal shortcut. Only while nothing was said or shown yet.
            KeyEvent::Interrupted => {
                if self.listening().is_some_and(|take| !take.shown || take.heard().is_empty()) {
                    self.throw_away_newest(state);
                    self.fall_silent(state);
                }
            }
            KeyEvent::Escape => self.cancel(state),
            // The user's own keys and clicks go to their own apps, not to a rehearsal's test window.
            KeyEvent::UserTyped | KeyEvent::UserClicked if crate::app::unseen() => {}
            KeyEvent::UserTyped => self.takes.iter().filter_map(|take| take.typist.as_ref()).for_each(Typist::user_is_typing),
            KeyEvent::UserClicked => self.takes.iter().filter_map(|take| take.typist.as_ref()).for_each(Typist::user_clicked),
            KeyEvent::Held(held) => state.recorder = Recorder::Waiting { held },
            KeyEvent::Refused { tried, why } => state.recorder = Recorder::Refused { tried, why },
            KeyEvent::RecordingCancelled => state.recorder = Recorder::Off,
            KeyEvent::Recorded(shortcut) => {
                state.recorder = Recorder::Off;
                let before = state.settings.clone();
                state.settings.shortcut = shortcut;
                self.apply(&before, state);
            }
            KeyEvent::Lost => {
                log::warn!("macOS took the keyboard away");
                self.keys = None;
            }
        }
    }

    pub(super) fn perform(&mut self, act: Act, state: &mut State) {
        match act {
            Act::Nothing => {}
            Act::Start => self.start(true, state),
            Act::Listen => self.start(false, state),
            Act::Show => self.show(state),
            Act::Finish => self.finish(state),
            Act::Drop => {
                self.throw_away_newest(state);
                self.fall_silent(state);
            }
        }
    }

    /// The dictation that still listens.
    fn listening(&mut self) -> Option<&mut Take> {
        self.takes.last_mut().filter(|take| !take.ending)
    }

    fn take(&mut self, id: u64) -> Option<&mut Take> {
        self.takes.iter_mut().find(|take| take.id == id)
    }

    /// The pill and the window show the newest dictation only.
    fn is_newest(&self, id: u64) -> bool {
        self.takes.last().is_some_and(|take| take.id == id)
    }

    pub(super) fn start(&mut self, shown: bool, state: &mut State) {
        if self.listening().is_some() {
            return;
        }
        let mic = match self.ready(state) {
            Ok(mic) => mic,
            // Not for a press that may still turn out to be Command-C: `show` says it.
            Err(problem) if !shown => return log::info!("cannot dictate yet: {problem:?}"),
            Err(problem) => return self.problem(problem, state),
        };
        // The one before may still wait for its last syllable. Its time is over now.
        if let Some(before) = self.takes.last() {
            before.line.end();
        }
        self.last_id += 1;
        let id = self.last_id;
        self.takes.push(Take {
            id,
            mic: mic.uid.clone(),
            started: Instant::now(),
            line: Arc::new(Line { open: Mutex::new(true), engine: self.engine.clone(), loud: Mutex::default() }),
            recording: None,
            place: None,
            typist: None,
            early: String::new(),
            text: None,
            entry: Entry {
                id: self.store.next_id(),
                at: SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |now| now.as_secs() as i64),
                model: state.settings.model.clone().unwrap_or_default(),
                ..Entry::default()
            },
            ending: false,
            all_heard: false,
            shown,
            mic_on: false,
        });
        if shown {
            state.phase = Phase::Opening;
        }
        state.settled = SharedString::default();
        state.guess = SharedString::default();
        state.typing_live = false;
        state.level.set(0.);
        self.engine.begin(id);
        self.open(id, mic.uid, state);
        self.look_for_a_place();
        self.later(LONGEST, Happened::TooLong(id));
        if let Some(keys) = &self.keys {
            keys.set_busy(true);
        }
    }

    /// The key was held long enough to mean talking: the pill and the sound catch up.
    fn show(&mut self, state: &mut State) {
        let Some(take) = self.listening() else {
            // Talking cannot work. Said now, when it is clear the key was meant.
            if let Err(problem) = self.ready(state) {
                self.problem(problem, state);
            }
            return;
        };
        if std::mem::replace(&mut take.shown, true) {
            return;
        }
        if take.mic_on {
            state.phase = Phase::Listening { since: take.started };
            self.play(Tick::Start, state);
        } else {
            state.phase = Phase::Opening;
        }
    }

    /// The microphone to use, or the reason why talking does not work.
    fn ready(&self, state: &State) -> Result<Mic, Problem> {
        if state.in_use().is_none() {
            return Err(Problem::NoModel);
        }
        if state.allowed.microphone != Permission::Granted {
            return Err(Problem::MicrophoneNotAllowed);
        }
        if let EngineState::Failed(why) = &state.engine {
            return Err(Problem::Other(why.clone()));
        }
        state.settings.mic.resolve(&state.mics).cloned().ok_or(Problem::NoMicrophone)
    }

    fn open(&mut self, id: u64, uid: String, state: &State) {
        let Some(line) = self.take(id).map(|take| take.line.clone()) else { return };
        let level = state.level.clone();
        let reports = self.reports.clone();
        self.reports.after(move || {
            let hear = move |samples: &[f32]| {
                let loudness = audio::loudness(samples);
                level.set(loudness);
                line.hear(samples, loudness);
            };
            Happened::Opened(id, Microphone::open(&uid, hear, move |event| reports.send(Happened::Mic(id, event))))
        });
    }

    pub(super) fn opened(&mut self, id: u64, recording: anyhow::Result<Microphone>, state: &mut State) {
        let Some(take) = self.take(id) else {
            // It was thrown away while the microphone opened.
            return close(recording.ok());
        };
        match recording {
            Ok(recording) => {
                take.recording = Some(recording);
                if take.ending {
                    self.hang_up(id, Duration::ZERO);
                }
            }
            Err(error) => {
                log::warn!("the microphone could not be opened: {error:#}");
                if self.is_newest(id) && matches!(state.phase, Phase::Listening { .. }) {
                    // It stood in for one that was lost. What was said before stays.
                    self.end_without_microphone(id, state);
                } else if self.is_newest(id) {
                    self.throw_away_newest(state);
                    self.problem(Problem::NoMicrophone, state);
                }
            }
        }
    }

    pub(super) fn mic(&mut self, id: u64, event: audio::Event, state: &mut State) {
        let Some(take) = self.take(id).filter(|take| !take.ending) else { return };
        match event {
            audio::Event::Started => {
                take.mic_on = true;
                if !take.shown {
                    return;
                }
                let since = take.started;
                let again = matches!(state.phase, Phase::Listening { .. });
                state.phase = Phase::Listening { since };
                if !again {
                    self.play(Tick::Start, state);
                }
            }
            audio::Event::Lost(why) => {
                log::info!("the microphone is gone: {why}");
                close(take.recording.take());
                let lost = take.mic.clone();
                state.mics = audio::inputs();
                // Another one takes over in the middle of the sentence. What was said so far is safe.
                let others = || state.mics.iter().filter(|mic| mic.uid != lost);
                match others().find(|mic| mic.is_default).or_else(|| others().next()).map(|mic| mic.uid.clone()) {
                    Some(uid) => {
                        if let Some(take) = self.take(id) {
                            take.mic = uid.clone();
                        }
                        self.open(id, uid, state);
                    }
                    None => self.end_without_microphone(id, state),
                }
            }
        }
    }

    /// Finds out where the oldest dictation types. The others wait until it is done: only then is it clear
    /// what stands before their first word.
    fn look_for_a_place(&mut self) {
        let Some(id) = self.takes.first().map(|take| take.id) else { return };
        if std::mem::replace(&mut self.looking_for, id) == id {
            return;
        }
        let reports = self.reports.clone();
        self.reports.after(move || {
            let (place, typist) = Typist::begin(move |event| reports.send(Happened::Typing(id, event)));
            Happened::Place(id, place, typist)
        });
    }

    pub(super) fn place(&mut self, id: u64, place: Place, typist: Typist, state: &mut State) {
        let Some(take) = self.take(id) else { return };
        // A rehearsal also runs while the screen is locked, where the password field has the keyboard.
        // With `SPEAKUP_TARGET` it types into the test's own window in the background.
        let locked = std::env::var_os("SPEAKUP_KEYS").is_some() && std::env::var_os("SPEAKUP_TARGET").is_none();
        let place = if cfg!(feature = "rehearsal") && locked { Place::NotAllowed } else { place };
        let place = match place {
            Place::Field { app, joins_word, mid_sentence } => {
                take.entry.app = app;
                Where::Field(text::Start { space: joins_word, mid_sentence })
            }
            Place::Password => {
                self.forget_take(id, state);
                return self.problem(Problem::Password, state);
            }
            Place::Nowhere { app } if app.as_deref() == Some(OUR_NAME) => Where::Here,
            Place::Nowhere { .. } | Place::NotAllowed => Where::Clipboard,
        };
        let in_field = matches!(place, Where::Field(_));
        let settings = &state.settings;
        // The light and the even letters are motion, so Reduce Motion turns off both.
        if in_field && settings.live && settings.glow && !crate::mac::reduce_motion() {
            typist.glow(true);
        }
        take.typist = Some(typist);
        take.settle(place, &state.settings);
        if self.is_newest(id) {
            state.typing_live = in_field && state.settings.live;
        }
        self.write(id, state);
        self.deliver(id, state);
    }

    pub(super) fn typing(&mut self, id: u64, event: TypistEvent, state: &mut State) {
        // A report of a dictation that Esc already ended was on its way: its light would come back after Esc.
        if self.take(id).is_none() {
            return;
        }
        match event {
            TypistEvent::Lit { word, caret } if state.settings.glow => return self.lights.word(word, caret),
            // The setting was switched off during the dictation: no more light, and even letters again.
            TypistEvent::Lit { .. } => {
                if let Some(typist) = self.take(id).and_then(|take| take.typist.as_ref()) {
                    typist.glow(false);
                }
                return self.lights.clear();
            }
            // The lights would stay over another app's window.
            TypistEvent::Paused { ref app } => {
                log::info!("typing waits, {app:?} has the keyboard");
                self.lights.clear();
            }
            TypistEvent::Resumed => log::info!("typing goes on"),
        }
        // While another app is in front the words wait, and the pill shows them instead.
        if self.is_newest(id) {
            state.typing_live = matches!(event, TypistEvent::Resumed) && state.settings.live;
        }
    }

    pub(super) fn heard(&mut self, event: speech::Event, state: &mut State) {
        match event {
            speech::Event::Text { take: id, append, guess } => {
                let Some(take) = self.take(id) else { return };
                let held = match &mut take.text {
                    Some(text) => {
                        text.push(&append);
                        text.held()
                    }
                    None => {
                        take.early.push_str(&append);
                        &take.early
                    }
                };
                let guess = format!("{held}{guess}");
                if self.is_newest(id) {
                    state.guess = guess.into();
                }
                self.write(id, state);
            }
            speech::Event::Done { take: id, after_release_ms, .. } => {
                let Some(take) = self.take(id) else { return };
                log::info!("{:.1} s of sound, the last word came {after_release_ms:.0} ms after the end", take.entry.seconds);
                take.ending = true;
                take.all_heard = true;
                if let Some(text) = &mut take.text {
                    text.finish();
                }
                self.deliver(id, state);
            }
            speech::Event::Failed { take: id, why } => {
                if self.take(id).is_some() {
                    log::error!("the engine gave up: {why}");
                    self.keep_or_forget(id, state);
                    // A crash in the middle of one dictation is not a model that failed to load.
                    let problem = if why == speech::trouble::STOPPED { Problem::Stopped } else { Problem::Other(why) };
                    self.problem(problem, state);
                }
            }
            _ => {}
        }
    }

    /// Shows what is settled, types it where that is wanted, and puts it into the draft on disk.
    fn write(&mut self, id: u64, state: &mut State) {
        let (live, newest) = (state.settings.live, self.is_newest(id));
        let Some(take) = self.take(id) else { return };
        let so_far = take.so_far().to_string();
        if so_far.is_empty() {
            return;
        }
        if live && let (Some(Where::Field(_)), Some(typist)) = (&take.place, &take.typist) {
            typist.set(&so_far);
            // How long the letters take to arrive, measured by a rehearsal. The length only, never the words.
            #[cfg(feature = "rehearsal")]
            log::info!("handed over {} letters", so_far.trim_start().chars().count());
        }
        take.note_down();
        if !take.ending {
            take.entry.seconds = take.started.elapsed().as_secs_f32();
        }
        let entry = newest.then(|| take.entry.clone());
        if let Some(entry) = entry {
            state.settled = so_far.trim_start().to_string().into();
            self.store.draft(&entry);
        }
    }

    pub(super) fn finish(&mut self, state: &mut State) {
        self.gesture.reset();
        let Some(take) = self.listening() else { return };
        take.ending = true;
        take.shown = true;
        if let Some(typist) = &take.typist {
            typist.ending();
        }
        take.entry.seconds = take.started.elapsed().as_secs_f32();
        let (id, opened) = (take.id, take.recording.is_some());
        state.phase = Phase::Finishing;
        if opened {
            self.hang_up(id, LAST_SYLLABLE);
        }
        self.play(Tick::Stop, state);
    }

    /// The microphone is gone and none can take over: what was heard until then is all there is.
    fn end_without_microphone(&mut self, id: u64, state: &mut State) {
        if let Some(take) = self.take(id) {
            take.line.end();
        }
        self.finish(state);
    }

    /// Closes the microphone after a moment, then tells the engine that nothing more comes.
    fn hang_up(&mut self, id: u64, wait: Duration) {
        let Some(take) = self.take(id) else { return };
        let Some(recording) = take.recording.take() else { return };
        let line = take.line.clone();
        std::thread::spawn(move || {
            std::thread::sleep(wait);
            recording.stop();
            line.end();
        });
    }

    /// All words are known, and so is the place: type the rest, or find another way to hand them over.
    fn deliver(&mut self, id: u64, state: &mut State) {
        let Some(take) = self.take(id).filter(|take| take.all_heard) else { return };
        let Some(place) = take.place.clone() else { return };
        take.note_down();
        let typed = take.so_far().trim_end().to_string();
        let all = take.entry.text.clone();
        let words = take.entry.words();
        if self.is_newest(id) {
            state.settled = all.clone().into();
            state.guess = SharedString::default();
        }
        if all.is_empty() {
            self.forget_take(id, state);
            return self.done(Outcome::Nothing, state);
        }
        match place {
            Where::Field(_) => {
                if let Some(typist) = self.take(id).and_then(|take| take.typist.take()) {
                    #[cfg(feature = "rehearsal")]
                    log::info!("handed over {} letters", typed.trim_start().chars().count());
                    self.reports.after(move || Happened::Typed(id, typist.finish(&typed)));
                }
            }
            Where::Here => {
                self.remember(id, Some(OUR_NAME.into()), state);
                self.done(Outcome::Typed { words, app: None }, state);
            }
            Where::Clipboard => {
                hand_over(&all);
                self.remember(id, None, state);
                self.done(Outcome::Copied { words }, state);
            }
        }
    }

    pub(super) fn typed(&mut self, id: u64, report: Report, state: &mut State) {
        let Some(take) = self.take(id) else { return };
        let words = take.entry.words();
        let app = report.app.or_else(|| take.entry.app.clone());
        self.remember(id, app.clone(), state);
        if report.missing.trim().is_empty() {
            self.done(Outcome::Typed { words, app }, state);
        } else {
            // The window changed before the end. The rest waits on the clipboard, nothing is lost.
            let missing = report.missing.trim_start();
            hand_over(missing);
            self.done(Outcome::Copied { words: missing.split_whitespace().count() }, state);
        }
    }

    /// Puts a finished dictation into the history.
    fn remember(&mut self, id: u64, app: Option<String>, state: &mut State) {
        let Some(mut take) = self.let_go(id) else { return };
        take.entry.app = app;
        if take.entry.heard == take.entry.text {
            take.entry.heard.clear();
        }
        take.entry.levels = small(&take.line.loud.lock().expect("nothing in here panics"));
        self.store.add(take.entry.clone());
        state.history.insert(0, take.entry);
        self.shorten(state);
    }

    /// Something ended a dictation early, but words that were understood are worth keeping.
    fn keep_or_forget(&mut self, id: u64, state: &mut State) {
        let Some(take) = self.take(id) else { return };
        let app = take.entry.app.clone();
        if take.entry.text.trim().is_empty() {
            self.forget_take(id, state);
        } else {
            self.remember(id, app, state);
        }
    }

    /// Takes a dictation off the list and closes what it has open. The next one may type now.
    fn let_go(&mut self, id: u64) -> Option<Take> {
        let at = self.takes.iter().position(|take| take.id == id)?;
        let mut take = self.takes.remove(at);
        take.line.cut();
        close(take.recording.take());
        self.look_for_a_place();
        Some(take)
    }

    fn forget_take(&mut self, id: u64, state: &mut State) {
        let alone = self.takes.len() == 1;
        if let Some(take) = self.take(id)
            && !take.all_heard
        {
            if alone {
                take.line.cut();
                self.engine.cancel();
            } else {
                // A cancel would also throw away the one before, so let the engine finish for nobody.
                take.line.end();
            }
        }
        self.let_go(id);
        self.store.drop_draft(id);
        self.rest(state);
    }

    /// Ends the newest dictation without typing anything more.
    fn throw_away_newest(&mut self, state: &mut State) {
        self.gesture.reset();
        if let Some(id) = self.listening().map(|take| take.id) {
            self.forget_take(id, state);
        }
    }

    /// Esc. What is typed already stays, and stays findable in the history.
    pub(super) fn cancel(&mut self, state: &mut State) {
        self.gesture.reset();
        let Some(newest) = self.takes.last() else { return };
        let (id, alone) = (newest.id, self.takes.len() == 1);
        newest.line.cut();
        if alone {
            self.engine.cancel();
        } else {
            self.engine.end();
        }
        self.keep_or_forget(id, state);
        self.lights.clear();
        self.play(Tick::Cancel, state);
        self.done(Outcome::Cancelled, state);
    }

    /// Back to normal, unless another dictation is still going on.
    fn rest(&mut self, state: &mut State) {
        if self.takes.is_empty() {
            state.level.set(0.);
            state.typing_live = false;
            if let Some(keys) = &self.keys {
                keys.set_busy(false);
            }
        }
    }

    /// The pill goes away without a word.
    fn fall_silent(&mut self, state: &mut State) {
        self.rest(state);
        if self.takes.is_empty() {
            state.phase = Phase::Idle;
        }
    }

    fn done(&mut self, outcome: Outcome, state: &mut State) {
        log::info!("done: {outcome:?}");
        self.rest(state);
        // A newer dictation has the pill.
        if self.takes.is_empty() {
            let wait = match &outcome {
                Outcome::Typed { .. } => 1100,
                Outcome::Copied { .. } => 3000,
                Outcome::Nothing | Outcome::Cancelled => 900,
            };
            state.phase = Phase::Done(outcome);
            self.hide_after(wait);
        }
    }

    fn problem(&mut self, problem: Problem, state: &mut State) {
        log::warn!("cannot dictate: {problem:?}");
        self.rest(state);
        if self.takes.is_empty() {
            self.gesture.reset();
            state.phase = Phase::Problem(problem);
            self.hide_after(4000);
        }
    }

    fn hide_after(&mut self, ms: u64) {
        self.shown += 1;
        self.later(Duration::from_millis(ms), Happened::Hide(self.shown));
    }

    fn play(&self, tick: Tick, state: &State) {
        if state.settings.sounds {
            self.sounds.play(tick);
        }
    }
}

impl Take {
    pub(super) fn is(&self, id: u64) -> bool {
        self.id == id
    }

    /// Now it is known where the words go, so the first one can be fitted to what stands before it.
    fn settle(&mut self, place: Where, settings: &Settings) {
        let options = text::Options::from((settings.cleanup, settings.language.as_deref()));
        let start = if let Where::Field(start) = place { start } else { text::Start::default() };
        let mut text = LiveText::new(options, settings.replacements.clone()).starting(start);
        text.push(&std::mem::take(&mut self.early));
        if self.all_heard {
            text.finish();
        }
        self.text = Some(text);
        self.place = Some(place);
    }

    fn heard(&self) -> &str {
        self.text.as_ref().map_or(self.early.as_str(), LiveText::heard).trim()
    }

    /// What may be typed by now. It may begin with a space.
    fn so_far(&self) -> &str {
        self.text.as_ref().map_or("", LiveText::so_far)
    }

    /// Brings the entry for the history up to date.
    fn note_down(&mut self) {
        self.entry.text = self.so_far().trim().to_string();
        self.entry.heard = self.heard().to_string();
    }
}

/// Words without a text field wait on the clipboard. A rehearsal leaves the clipboard alone.
fn hand_over(text: &str) {
    if cfg!(feature = "rehearsal") {
        log::info!("rehearsal, would copy: {text}");
    } else {
        apps::copy(text);
    }
}

/// Closing a microphone takes a moment, which nobody has to wait for.
fn close(recording: Option<Microphone>) {
    if let Some(recording) = recording {
        std::thread::spawn(move || recording.stop());
    }
}

/// The loudness of a whole dictation in 24 steps, for the small waveform in the history.
fn small(loud: &[f32]) -> Vec<u8> {
    let steps = loud.len().min(24);
    (0..steps)
        .map(|step| {
            let part = &loud[step * loud.len() / steps..(step + 1) * loud.len() / steps];
            (part.iter().copied().fold(0., f32::max).clamp(0., 1.) * 255.) as u8
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::small;

    #[test]
    fn the_small_waveform_keeps_the_loud_parts() {
        assert!(small(&[]).is_empty());
        assert_eq!(small(&[0., 1.]), [0, 255]);
        let mut loud = vec![0.; 2400];
        loud[1200] = 1.;
        let steps = small(&loud);
        assert_eq!(steps.len(), 24);
        assert_eq!(steps[12], 255);
        assert_eq!(steps.iter().filter(|step| **step > 0).count(), 1);
    }
}
