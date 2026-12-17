//! The speech engine as the app sees it: send commands from any thread, get events back.
//!
//! One worker thread owns the model. Sound waits in a queue while the model loads or thinks, so
//! nothing said is ever lost, and the interface never blocks.
use crate::answers::Answers;
use crate::profile::{Wishes, plan};
use crate::take::{self, Input, Outcome, Piece, Source};
use crate::trouble;
use crate::vad::Vad;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use transcribe_cpp as t;

/// Counts dictations, so that a late event can be told from a new one.
pub type TakeId = u64;

/// Every `begin` is answered by exactly one of `Done`, `Cancelled` and `Failed`. Every `why` is a
/// sentence for the user.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Loading(PathBuf),
    Ready { path: PathBuf, load_ms: u64, warm_ms: u64 },
    LoadFailed { path: PathBuf, why: String },
    Unloaded,
    /// The take has reached the model (after a load, this can be later than `begin`).
    Started(TakeId),
    /// Append `append` to the text at the cursor; `guess` is only for showing.
    Text { take: TakeId, append: String, guess: String },
    /// `audio` is the recording, at most the last [`take::KEEP_MS`] of it.
    Done { take: TakeId, text: String, live: String, audio: Vec<f32>, had_speech: bool, after_release_ms: f64 },
    Cancelled(TakeId),
    Failed { take: TakeId, why: String },
}

enum Cmd {
    Load(PathBuf),
    Unload,
    Wishes(Wishes),
    Begin(TakeId),
    Audio(Vec<f32>),
    End,
    Cancel,
    Quit,
}

/// What the app talks to. A fake one makes the interface testable without a model.
pub trait Speech: Send + Sync {
    /// Loads a model and drops the one before it. During a dictation it waits for the end.
    /// Answered by `Ready` or `LoadFailed`.
    fn load(&self, model: &Path);
    fn unload(&self);
    fn wishes(&self, wishes: Wishes);
    /// Audio sent after this belongs to the take. Works while the model is still loading.
    fn begin(&self, take: TakeId);
    /// 16 kHz mono, any length. Never blocks.
    fn audio(&self, pcm: &[f32]);
    fn end(&self);
    /// Stops at once, even in the middle of a computation, and throws away every take that is not
    /// done yet.
    fn cancel(&self);
}

pub struct Engine {
    tx: Sender<Cmd>,
    stop: Arc<Stop>,
    /// Wakes the thread that answers a cancel.
    cancels: Option<Sender<()>>,
    threads: Vec<JoinHandle<()>>,
}

#[derive(Debug, Clone)]
pub struct Config {
    /// Where the small model that finds speech is kept. It comes with the app and is written here
    /// when it is not there yet.
    pub vad_model: PathBuf,
    /// Free the model's memory after this long without a dictation.
    pub unload_after: Option<Duration>,
}

/// Cancels that were asked for and cancels that were dealt with. A plain flag is not enough: the
/// answer to one cancel would wipe out the next one when they come close together.
#[derive(Default)]
struct Stop {
    token: t::CancelToken,
    asked: AtomicU64,
    answered: AtomicU64,
}

impl Stop {
    fn ask(&self) {
        self.asked.fetch_add(1, SeqCst);
        self.token.cancel();
    }
    fn waiting(&self) -> bool {
        self.asked.load(SeqCst) != self.answered.load(SeqCst)
    }
    fn answer(&self) {
        self.answered.fetch_add(1, SeqCst);
        self.token.reset();
        if self.waiting() {
            self.token.cancel();
        }
    }
}

impl Engine {
    /// `events` is called on a thread of the engine, one event at a time: hand over and return.
    pub fn start(config: Config, events: impl Fn(Event) + Send + 'static) -> Engine {
        // without this the library writes to stderr
        t::init_logging();
        let (tx, rx) = channel();
        let stop = Arc::new(Stop::default());
        let answers = Arc::new(Answers::new(events));
        let worker = Worker {
            rx,
            stop: stop.clone(),
            config,
            answers: answers.clone(),
            model: None,
            vad: None,
            wanted: None,
            wishes: Wishes::default(),
            later: vec![],
            quit: false,
            last_use: Instant::now(),
        };
        let (cancels, asked) = channel();
        let waiting = stop.clone();
        let answer_cancels = move || {
            for () in asked {
                // While a cancel waits in the queue, the open take is one that was begun before it.
                let answer = || answers.close_if(|| waiting.waiting(), Event::Cancelled);
                let _ = catch_unwind(AssertUnwindSafe(answer));
            }
        };
        let spawn = |name: &str, work: Box<dyn FnOnce() + Send>| std::thread::Builder::new().name(name.into()).spawn(work).expect("a thread");
        let threads = vec![spawn("speech", Box::new(move || worker.run())), spawn("speech cancel", Box::new(answer_cancels))];
        Engine { tx, stop, cancels: Some(cancels), threads }
    }

    fn send(&self, c: Cmd) {
        if self.tx.send(c).is_err() {
            log::error!("the speech thread is gone");
        }
    }
}

impl Speech for Engine {
    fn load(&self, model: &Path) {
        self.send(Cmd::Load(model.to_path_buf()));
    }
    fn unload(&self) {
        self.send(Cmd::Unload);
    }
    fn wishes(&self, wishes: Wishes) {
        self.send(Cmd::Wishes(wishes));
    }
    fn begin(&self, take: TakeId) {
        self.send(Cmd::Begin(take));
    }
    fn audio(&self, pcm: &[f32]) {
        self.send(Cmd::Audio(pcm.to_vec()));
    }
    fn end(&self) {
        self.send(Cmd::End);
    }
    fn cancel(&self) {
        // first the running computation, then everything queued before this moment
        self.stop.ask();
        self.send(Cmd::Cancel);
        if let Some(c) = &self.cancels {
            let _ = c.send(());
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.stop.ask();
        self.send(Cmd::Quit);
        self.cancels = None;
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

struct Loaded {
    path: PathBuf,
    model: t::Model,
    session: t::Session,
}

struct Worker {
    rx: Receiver<Cmd>,
    stop: Arc<Stop>,
    config: Config,
    answers: Arc<Answers>,
    model: Option<Loaded>,
    vad: Option<Vad>,
    /// Stays set after an idle unload, so the next `begin` brings the model back.
    wanted: Option<PathBuf>,
    wishes: Wishes,
    /// Commands that came during a take and wait for its end.
    later: Vec<Cmd>,
    quit: bool,
    last_use: Instant,
}

/// Sound handed over in one go. A long backlog comes in pieces of this size, so that words show up
/// while it is worked off.
const MOST: usize = 5 * 16_000;

/// Hands the queue to the dictation loop. Several waiting pieces of audio go out as one.
struct Queue<'a> {
    rx: &'a Receiver<Cmd>,
    stop: &'a Stop,
    later: &'a mut Vec<Cmd>,
    quit: &'a mut bool,
    next: Option<Cmd>,
}

impl Source for Queue<'_> {
    fn next(&mut self) -> Input {
        let mut pcm: Vec<f32> = vec![];
        loop {
            let cmd = match self.next.take() {
                Some(c) => c,
                None if pcm.is_empty() => self.rx.recv().unwrap_or(Cmd::Quit),
                None if pcm.len() >= MOST => return Input::Audio(pcm),
                None => match self.rx.try_recv() {
                    Ok(c) => c,
                    Err(_) => return Input::Audio(pcm),
                },
            };
            match cmd {
                Cmd::Audio(a) => pcm.extend_from_slice(&a),
                c @ (Cmd::Load(_) | Cmd::Unload | Cmd::Wishes(_)) => self.later.push(c),
                c if !pcm.is_empty() => {
                    self.next = Some(c);
                    return Input::Audio(pcm);
                }
                Cmd::End => return Input::End,
                Cmd::Cancel => {
                    self.stop.answer();
                    return Input::Cancel;
                }
                c @ Cmd::Begin(_) => {
                    // a new take without an end: close this one first
                    self.later.push(c);
                    return Input::End;
                }
                Cmd::Quit => {
                    *self.quit = true;
                    return Input::Cancel;
                }
            }
        }
    }
}

impl Worker {
    fn run(mut self) {
        while !self.quit {
            if catch_unwind(AssertUnwindSafe(|| self.step())).is_err() {
                // The model may be in any state now: start over with a fresh one at the next take.
                let _ = catch_unwind(AssertUnwindSafe(|| self.recover()));
            }
        }
    }

    fn step(&mut self) {
        let cmd = if self.later.is_empty() { self.wait() } else { Some(self.later.remove(0)) };
        match cmd {
            None => self.drop_model(),
            Some(Cmd::Load(p)) => {
                let same = self.model.as_ref().is_some_and(|m| m.path == p);
                self.wanted = Some(p.clone());
                if same {
                    self.answers.send(Event::Ready { path: p, load_ms: 0, warm_ms: 0 });
                } else {
                    let _ = self.ensure();
                }
            }
            Some(Cmd::Unload) => {
                self.wanted = None;
                self.drop_model();
            }
            Some(Cmd::Wishes(w)) => self.wishes = w,
            Some(Cmd::Begin(id)) => {
                self.answers.open(id);
                self.dictate(id);
                self.last_use = Instant::now();
            }
            Some(Cmd::Cancel) => self.stop.answer(),
            Some(Cmd::Audio(_) | Cmd::End) => {}
            Some(Cmd::Quit) => self.quit = true,
        }
    }

    /// The next command, or `None` when nobody talked for long enough to free the memory.
    fn wait(&mut self) -> Option<Cmd> {
        let left = match (self.config.unload_after, &self.model) {
            (Some(d), Some(_)) => d.saturating_sub(self.last_use.elapsed()),
            _ => return Some(self.rx.recv().unwrap_or(Cmd::Quit)),
        };
        match self.rx.recv_timeout(left) {
            Ok(c) => Some(c),
            Err(RecvTimeoutError::Disconnected) => Some(Cmd::Quit),
            Err(RecvTimeoutError::Timeout) => None,
        }
    }

    fn drop_model(&mut self) {
        if self.model.take().is_some() {
            self.answers.send(Event::Unloaded);
        }
    }

    /// After a panic, which the panic hook has already written to the log.
    fn recover(&mut self) {
        self.vad = None;
        let had_model = self.model.take().is_some();
        self.answers.close(|take| Event::Failed { take, why: trouble::STOPPED.into() });
        if had_model {
            self.answers.send(Event::Unloaded);
        }
    }

    /// Works off the queue up to the newest cancel: every take begun before it is thrown away,
    /// settings and loads stay.
    fn settle(&mut self) {
        while self.stop.waiting() && !self.quit {
            let waiting = std::mem::take(&mut self.later);
            for c in waiting {
                match c {
                    Cmd::Begin(id) => {
                        self.answers.close(Event::Cancelled);
                        self.answers.open(id);
                    }
                    c => self.later.push(c),
                }
            }
            match self.rx.recv().unwrap_or(Cmd::Quit) {
                Cmd::Cancel => {
                    self.stop.answer();
                    self.answers.close(Event::Cancelled);
                }
                Cmd::Quit => {
                    self.quit = true;
                    self.answers.close(Event::Cancelled);
                }
                Cmd::Audio(_) | Cmd::End => {}
                c => self.later.push(c),
            }
        }
    }

    /// Makes sure the wanted model is the loaded one. A cancel is answered while the model is
    /// still loading; the load itself goes on, because the next take will want it.
    fn ensure(&mut self) -> Result<(), String> {
        let Some(path) = self.wanted.clone() else { return Err(trouble::NO_MODEL.into()) };
        if self.vad.is_none() {
            let mut vad = Vad::open(&self.config.vad_model).map_err(|e| trouble::sentence(&e))?;
            vad.stop_with(&self.stop.token);
            self.vad = Some(vad);
        }
        if self.model.as_ref().is_some_and(|m| m.path == path) {
            return Ok(());
        }
        self.model = None; // free the old one first: both may not fit
        self.answers.send(Event::Loading(path.clone()));
        let (from, wishes) = (path.clone(), self.wishes.clone());
        let loader = std::thread::Builder::new()
            .name("speech load".into())
            .spawn(move || load(from, &wishes))
            .map_err(|_| trouble::STOPPED.to_string())?;
        while !loader.is_finished() {
            if self.stop.waiting() && !self.quit {
                self.settle();
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let loaded = loader.join().unwrap_or_else(|_| Err(trouble::STOPPED.into()));
        match loaded {
            Ok((mut loaded, load_ms, warm_ms)) => {
                loaded.session.set_cancel_token(&self.stop.token);
                self.model = Some(loaded);
                self.last_use = Instant::now();
                self.answers.send(Event::Ready { path, load_ms, warm_ms });
                Ok(())
            }
            Err(why) => {
                self.answers.send(Event::LoadFailed { path, why: why.clone() });
                Err(why)
            }
        }
    }

    fn dictate(&mut self, id: TakeId) {
        let result = self.ensure().and_then(|()| self.listen(id));
        // Esc at the last moment still counts
        if self.stop.waiting() {
            self.settle();
        }
        match result {
            Ok(Some(Outcome::Finished(x))) => self.answers.close(|take| Event::Done {
                take,
                text: x.text,
                live: x.live,
                audio: x.audio,
                had_speech: x.had_speech,
                after_release_ms: x.done_ms,
            }),
            Ok(_) => self.answers.close(Event::Cancelled),
            Err(why) => self.answers.close(|take| Event::Failed { take, why }),
        }
    }

    /// `None` when the take was cancelled while the model was loading.
    fn listen(&mut self, id: TakeId) -> Result<Option<Outcome>, String> {
        if !self.answers.is_open(id) {
            return Ok(None);
        }
        let (Some(m), Some(vad)) = (self.model.as_mut(), self.vad.as_mut()) else { return Err(trouble::STOPPED.into()) };
        let plan = plan(&m.model, &self.wishes).map_err(|e| trouble::sentence(&e))?;
        let answers = &self.answers;
        answers.send_for(id, Event::Started(id));
        let mut src = Queue { rx: &self.rx, stop: &self.stop, later: &mut self.later, quit: &mut self.quit, next: None };
        let mut out = |p: Piece| answers.send_for(id, Event::Text { take: id, append: p.append.into(), guess: p.guess.into() });
        take::run(&mut m.session, vad, &plan.run, &plan.settings, &mut src, &mut out).map(Some).map_err(|e| trouble::sentence(&e))
    }
}

/// Reads the model and makes it ready. The times are in milliseconds, for both steps.
fn load(path: PathBuf, wishes: &Wishes) -> Result<(Loaded, u64, u64), String> {
    let start = Instant::now();
    trouble::check_file(&path)?;
    let (model, mut session) = t::Model::load(&path)
        .and_then(|model| {
            let session = model.session()?;
            Ok((model, session))
        })
        .map_err(|e| trouble::sentence(&e))?;
    let load_ms = start.elapsed().as_millis() as u64;
    let start = Instant::now();
    warm_up(&model, &mut session, wishes);
    Ok((Loaded { path, model, session }, load_ms, start.elapsed().as_millis() as u64))
}

/// A second of near silence through the same path the first dictation will take. The first use of a
/// model on the GPU is the slow one; better now than under the user's first words.
fn warm_up(model: &t::Model, session: &mut t::Session, wishes: &Wishes) {
    let Ok(plan) = plan(model, wishes) else { return };
    let hum: Vec<f32> = (0..16_000u32).map(|i| ((i * 7919 % 101) as f32 / 101.0 - 0.5) * 0.002).collect();
    if let take::Live::Stream { family, .. } = &plan.settings.live {
        let so = t::StreamOptions { family: family.clone(), ..Default::default() };
        if let Ok(mut st) = session.stream(&plan.run, &so) {
            let _ = st.feed(&hum);
            let _ = st.finalize();
        }
    }
    if plan.settings.second_pass || matches!(plan.settings.live, take::Live::Redecode(_)) {
        let _ = session.run(&hum, &plan.run);
    }
}
