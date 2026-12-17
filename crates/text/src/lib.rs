//! Tidies dictated words without ever swapping one for another.
//!
//! The words that come out are the words that went in, in the same order, minus the ones left out.
//! Only the user's own replacements write something else.

mod cleaner;
mod marks;
mod opening;
mod replace;
mod words;

use cleaner::Cleaner;
use replace::Replacer;
use speakup_core::{Cleanup, Replacement};

pub use marks::{Mark, MarkKind, marks};
pub use opening::{Start, join};

/// What may be left out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    /// um, uh, er and words that were broken off ("th- the").
    pub fillers: bool,
    /// Small words said twice by accident.
    pub repeats: bool,
    /// "you know", "I mean", "like" and "sort of" where commas show that they only fill a pause.
    pub asides: bool,
    pub language: Language,
}

/// The word lists are English. "Um" is a German word and "nous nous" is correct French, so in other
/// languages only sounds go that are no word anywhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    /// The words themselves tell.
    Auto,
    English,
    Other,
}

impl From<(Cleanup, Option<&str>)> for Options {
    /// `language` is a code such as "en" or "en-US", `None` when the model finds out by itself.
    fn from((cleanup, language): (Cleanup, Option<&str>)) -> Self {
        let code = language.map(|l| l.split(['-', '_']).next().unwrap_or_default().to_lowercase());
        Options {
            fillers: cleanup != Cleanup::Off,
            repeats: cleanup != Cleanup::Off,
            asides: cleanup == Cleanup::Full,
            language: match code.as_deref() {
                None | Some("" | "auto") => Language::Auto,
                Some("en" | "english") => Language::English,
                Some(_) => Language::Other,
            },
        }
    }
}

impl Options {
    fn nothing_to_do(&self) -> bool {
        !self.fillers && !self.repeats && !self.asides
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cleaned {
    pub text: String,
    /// The words that were left out, as they were heard.
    pub removed: Vec<String>,
}

/// Cleans a finished text.
pub fn clean(text: &str, options: &Options) -> Cleaned {
    if options.nothing_to_do() {
        return Cleaned { text: text.to_string(), removed: Vec::new() };
    }
    let mut cleaner = Cleaner::new(*options);
    let mut out = String::with_capacity(text.len());
    cleaner.push(text, &mut out);
    cleaner.finish(&mut out);
    Cleaned { text: out, removed: cleaner.removed }
}

/// One dictation while it is spoken.
pub struct LiveText {
    heard: String,
    /// `None` when the text stays exactly as it was heard.
    cleaner: Option<Cleaner>,
    start: Start,
    /// The first word, until it is complete. Only its end tells whether it keeps its capital.
    first: Option<String>,
    replacer: Replacer,
    ready: String,
    held: String,
    finished: bool,
}

impl LiveText {
    pub fn new(options: Options, replacements: Vec<Replacement>) -> Self {
        LiveText {
            heard: String::new(),
            cleaner: (!options.nothing_to_do()).then(|| Cleaner::new(options)),
            start: Start::default(),
            first: None,
            replacer: Replacer::new(replacements),
            ready: String::new(),
            held: String::new(),
            finished: false,
        }
    }

    /// Fits the first word to the text before the cursor. Call it before the first `push`.
    pub fn starting(mut self, start: Start) -> Self {
        self.start = start;
        self.first = (start != Start::default()).then(String::new);
        self
    }

    /// New committed text from the engine. Returns everything that may be typed so far; it only ever grows.
    pub fn push(&mut self, append: &str) -> &str {
        if !self.finished && !append.is_empty() {
            self.heard.push_str(append);
            self.step(append, false);
        }
        &self.ready
    }

    /// Nothing more comes. Returns the whole final text, which starts with what `push` returned.
    pub fn finish(&mut self) -> &str {
        if !self.finished {
            self.finished = true;
            self.step("", true);
        }
        &self.ready
    }

    /// Everything that may be typed so far, as `push` returned it.
    pub fn so_far(&self) -> &str {
        &self.ready
    }

    /// Everything that was heard, untouched.
    pub fn heard(&self) -> &str {
        &self.heard
    }

    /// Heard but still waiting, for the pill.
    pub fn held(&self) -> &str {
        &self.held
    }

    fn step(&mut self, new: &str, done: bool) {
        let mut clean = String::new();
        match &mut self.cleaner {
            Some(cleaner) if done => cleaner.finish(&mut clean),
            Some(cleaner) => cleaner.push(new, &mut clean),
            None => clean.push_str(new),
        }
        if let Some(mut first) = self.first.take() {
            first.push_str(&clean);
            let start = first.trim_start();
            let complete = !start.is_empty() && (done || !self.start.mid_sentence || start.contains(char::is_whitespace));
            if complete {
                clean = self.start.fit(start);
            } else {
                clean.clear();
                self.first = Some(first);
            }
        }
        self.replacer.push(&clean, done, &mut self.ready);
        self.held.clear();
        if !done {
            self.held.push_str(&self.replacer.waiting);
            self.held.push_str(self.first.as_deref().unwrap_or_default());
            if let Some(cleaner) = &self.cleaner {
                self.held.push_str(&cleaner.waiting());
            }
        }
    }
}

#[cfg(test)]
mod tests;
