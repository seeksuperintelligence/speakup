//! Puts the words at the cursor of the app the user works in, while they are being said.
//! It only ever adds. Nothing in another app is deleted, selected or typed again.

mod caret;
mod flow;
mod place;

pub use place::Place;

use crate::post::Poster;
use caret::{Caret, Mark};
use flow::{Desk, Flow, Step};
use place::{Target, Wait};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq)]
pub enum TypistEvent {
    /// Typing waits, because another app or another field has the keyboard.
    Paused { app: Option<String> },
    Resumed,
    /// A word was typed, with `glow` on: where it stands and where the cursor is now. Never the text.
    Lit { word: Rect, caret: Rect },
}

/// A rectangle on the screen in points, the way Accessibility counts: from the top left of the first
/// screen, y going down. Other screens can lie at negative coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// How a dictation ended. `typed` and `missing` together are the whole text.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub typed: String,
    /// What could not be typed.
    pub missing: String,
    pub app: Option<String>,
}

enum Message {
    Glow(bool),
    Set(String),
    Ending,
    UserTyped,
    UserClicked,
    Finish(String, Sender<Report>),
}

/// One dictation. It works on its own thread and ends when it is dropped.
pub struct Typist {
    messages: Sender<Message>,
}

/// How long `finish` waits for the right app to come back.
const LAST_WAIT: Duration = Duration::from_millis(1500);
/// How often a waiting typist looks whether its app is back.
const LOOK_AGAIN: Duration = Duration::from_millis(120);
/// Apps read key events one by one. A long text in one go could fill up their queue.
const BREATH: Duration = Duration::from_millis(3);

struct Field {
    target: Target,
    poster: Poster,
    /// Only with `glow` on, so that nothing is asked otherwise.
    caret: Option<Caret>,
    start: Option<Mark>,
    /// A word is being typed, this long in UTF-16 so far.
    open: bool,
    units: usize,
    lit: Vec<TypistEvent>,
}

impl Desk for Field {
    fn in_front(&mut self) -> Result<(), Wait> {
        self.target.in_front()
    }
    fn ready(&mut self, field: bool) -> Result<(), Wait> {
        self.target.has_keyboard()?;
        if field { self.target.same_field() } else { self.target.has_field() }
    }
    fn put(&mut self, text: &str) {
        self.poster.text(text);
        self.units += text.encode_utf16().count();
        std::thread::sleep(BREATH);
    }
    fn word_starts(&mut self) {
        self.start = self.caret.as_mut().and_then(Caret::mark);
        self.units = 0;
        self.open = true;
    }
    fn word_ends(&mut self) {
        let start = self.start.take();
        let Some(caret) = self.caret.as_mut().filter(|_| std::mem::take(&mut self.open)) else { return };
        let Some(end) = caret.mark() else { return };
        if let Some(word) = caret.word(start.as_ref(), &end, self.units) {
            self.lit.push(TypistEvent::Lit { word, caret: end.rect });
        }
    }
    fn word_dropped(&mut self) {
        (self.start, self.open) = (None, false);
    }
}

impl Typist {
    /// Looks at what has the keyboard now and gets ready to type there. It asks the other app, which
    /// takes a few milliseconds, or up to about 0.4 seconds for the first time in an Electron app.
    /// For every place but `Field` the typist types nothing and reports everything as missing.
    pub fn begin(events: impl Fn(TypistEvent) + Send + 'static) -> (Place, Typist) {
        let (place, target) = place::find();
        let field = target.and_then(|target| {
            Some(Field { poster: Poster::new(target.pid)?, target, caret: None, start: None, open: false, units: 0, lit: vec![] })
        });
        let app = match &place {
            Place::Field { app, .. } | Place::Nowhere { app } => app.clone(),
            Place::Password | Place::NotAllowed => None,
        };
        let (messages, inbox) = channel();
        let typist = std::thread::Builder::new().name("typist".into()).spawn(move || work(field, app, &inbox, &events));
        if let Err(error) = typist {
            log::error!("the typing thread did not start: {error}");
        }
        (place, Typist { messages })
    }

    /// Words flow in letter by letter, and every word is reported with `TypistEvent::Lit`. Off at first.
    pub fn glow(&self, on: bool) {
        self.tell(Message::Glow(on));
    }

    /// Everything that should stand there by now. It only ever grows; only the new part is typed.
    pub fn set(&self, text: &str) {
        self.tell(Message::Set(text.into()));
    }

    /// The key is up. The words the engine still hears are typed without waiting for the next ones.
    pub fn ending(&self) {
        self.tell(Message::Ending);
    }

    /// The user pressed a key of their own. Typing waits until one second after the last one.
    pub fn user_is_typing(&self) {
        self.tell(Message::UserTyped);
    }

    /// The user clicked, so the cursor may be in another field now.
    pub fn user_clicked(&self) {
        self.tell(Message::UserClicked);
    }

    /// Types the rest. Waits at most 1.5 seconds when another app is in front.
    pub fn finish(self, text: &str) -> Report {
        let (reply, answer) = channel();
        self.tell(Message::Finish(text.into(), reply));
        answer.recv().unwrap_or_else(|_| Report { missing: text.into(), ..Default::default() })
    }

    fn tell(&self, message: Message) {
        // It can only fail when the thread is gone, and `finish` notices that.
        let _ = self.messages.send(message);
    }
}

fn work(mut field: Option<Field>, app: Option<String>, inbox: &Receiver<Message>, events: &dyn Fn(TypistEvent)) {
    crate::in_a_hurry();
    let mut flow = Flow::default();
    let mut away = false;
    let mut finishing: Option<(String, Sender<Report>, Instant)> = None;
    let mut wake: Option<Duration> = None;
    loop {
        let message = match wake {
            Some(wait) => inbox.recv_timeout(wait),
            None => inbox.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match message {
            Ok(Message::Glow(on)) => {
                flow.glow(on);
                if let Some(field) = &mut field {
                    field.caret = on.then(|| field.target.field().cloned().map(Caret::new)).flatten();
                }
            }
            Ok(Message::Set(text)) => flow.set(&text, Instant::now()),
            Ok(Message::Ending) => flow.ending(Instant::now()),
            Ok(Message::UserTyped) => flow.user_typed(Instant::now()),
            Ok(Message::UserClicked) => flow.user_clicked(),
            Ok(Message::Finish(text, reply)) => {
                flow.finish(&text, Instant::now());
                finishing = Some((text, reply, Instant::now() + LAST_WAIT));
            }
            Err(RecvTimeoutError::Timeout) => {}
            // `finish` gives up its sender, so this also comes while the last words still wait.
            Err(RecvTimeoutError::Disconnected) if finishing.is_some() => std::thread::sleep(wake.unwrap_or_default()),
            Err(RecvTimeoutError::Disconnected) => return,
        }
        let step = field.as_mut().map(|field| flow.step(Instant::now(), field));
        for lit in field.as_mut().map(|field| std::mem::take(&mut field.lit)).unwrap_or_default() {
            events(lit);
        }
        wake = match &step {
            None | Some(Step::Done) => None,
            Some(Step::Until(at)) => Some(at.saturating_duration_since(Instant::now())),
            Some(Step::Away { .. }) => Some(LOOK_AGAIN),
        };
        match (&step, away) {
            (Some(Step::Away { app }), false) => {
                away = true;
                events(TypistEvent::Paused { app: app.clone() });
            }
            (Some(Step::Done | Step::Until(_)), true) => {
                away = false;
                events(TypistEvent::Resumed);
            }
            _ => {}
        }
        if let Some((text, reply, until)) = &finishing {
            let left = until.saturating_duration_since(Instant::now());
            match wake {
                Some(wait) if !left.is_zero() => wake = Some(wait.min(left)),
                _ => {
                    let missing = flow.missing(text).to_string();
                    let _ = reply.send(Report { typed: flow.typed().into(), missing, app });
                    return;
                }
            }
        }
    }
}
