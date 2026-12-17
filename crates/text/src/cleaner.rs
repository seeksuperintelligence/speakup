//! Leaves out "um" and small words said twice while the text is still growing.
//!
//! A decision looks back at the last word that stayed and, in a few cases, at finished words ahead.
//! What was shown once is never taken back: letters appear as soon as they arrive, and wait only while
//! their word could still turn out to be left out. A comma waits for the word after it, because an
//! "um" in between takes the comma with it.

use crate::words::{self, FILLERS, FILLERS_ANYWHERE};
use crate::{Language, Options};

pub struct Cleaner {
    options: Options,
    /// Input from the current word on.
    pending: String,
    /// How many bytes of the current word are out already.
    typed: usize,
    /// The white space before the current word. It is complete once a word follows.
    gap: String,
    gap_grows: bool,
    /// The last three words that stayed in this sentence, lower case, the latest first.
    last: String,
    before_last: String,
    third_last: String,
    /// Punctuation after the last word that waits for the next one.
    owed: String,
    /// Something was left out since the last word.
    fenced: bool,
    after: After,
    started: bool,
    /// The next word takes over the capital of a word that was left out.
    capital: bool,
    /// An opening quote or bracket of a word that was left out.
    lead: String,
    /// A word such as "what" was said in this sentence.
    cleft: bool,
    /// Below zero: the words so far are English. Above: another language.
    foreign: i32,
    pub removed: Vec<String>,
}

#[derive(Clone, Copy, PartialEq)]
enum After {
    /// Nothing but perhaps a held comma.
    Word,
    Other,
    Stop,
}

#[derive(PartialEq)]
enum Verdict {
    Keep,
    Drop,
    /// Later words decide.
    Wait,
}

/// A word without spaces, cut into opening punctuation, the word and closing punctuation.
pub fn split(word: &str) -> (&str, &str, &str) {
    let head = word.trim_start_matches(|c: char| !c.is_alphanumeric());
    let core = head.trim_end_matches(|c: char| !c.is_alphanumeric());
    (&word[..word.len() - head.len()], core, &head[core.len()..])
}

/// How words are compared: lower case, straight apostrophes.
pub fn key(core: &str) -> String {
    core.chars().flat_map(char::to_lowercase).map(|c| if c == '’' { '\'' } else { c }).collect()
}

/// "ummm" to "um".
fn squeeze(key: &str) -> String {
    let mut short = String::with_capacity(key.len());
    for c in key.chars() {
        if !short.ends_with(c) {
            short.push(c);
        }
    }
    short
}

fn is_dots(tail: &str) -> bool {
    tail.contains('…') || tail.contains("..")
}
fn is_stop(tail: &str) -> bool {
    tail.contains(['?', '!', '。', '？', '！', '।', '؟']) || tail.contains('.') && !is_dots(tail)
}
/// Punctuation that says nothing without the word it stands at.
fn is_plain(tail: &str) -> bool {
    tail.chars().all(|c| matches!(c, ',' | '.' | '?' | '!' | '…' | '-' | '–' | '—' | ';' | ':'))
}
fn is_acronym(core: &str) -> bool {
    core.chars().count() > 1 && core.chars().any(char::is_uppercase) && !core.chars().any(char::is_lowercase)
}
/// Up to three letters that are no word yet: "th", "wh", "b".
fn is_fragment(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 3
        && key.bytes().all(|b| b.is_ascii_alphabetic())
        && !(2..=key.len()).any(|n| words::SHORT.has(&key[..n]))
}
/// Does punctuation wait for the next word?
fn waits(key: &str, tail: &str) -> bool {
    !tail.is_empty()
        && (tail.chars().all(|c| matches!(c, ',' | '-' | '–' | '—'))
            || tail.chars().all(|c| matches!(c, '.' | '…')) && words::SLIPS.has(key) && words::CANNOT_END.has(key))
}

/// The `n`th complete word ahead.
fn ahead(rest: &str, done: bool, n: usize) -> Option<&str> {
    let mut words = rest.split_whitespace();
    let word = words.by_ref().nth(n)?;
    (done || words.next().is_some() || rest.ends_with(char::is_whitespace)).then_some(word)
}

impl Cleaner {
    pub fn new(options: Options) -> Self {
        Cleaner {
            options,
            pending: String::new(),
            typed: 0,
            gap: String::new(),
            gap_grows: false,
            last: String::new(),
            before_last: String::new(),
            third_last: String::new(),
            owed: String::new(),
            fenced: false,
            after: After::Word,
            started: false,
            capital: false,
            lead: String::new(),
            cleft: false,
            foreign: 0,
            removed: Vec::new(),
        }
    }

    pub fn push(&mut self, new: &str, out: &mut String) {
        self.pending.push_str(new);
        self.run(false, out);
    }

    pub fn finish(&mut self, out: &mut String) {
        self.run(true, out);
        // "It is done, um" ends without the comma.
        if !self.fenced {
            out.push_str(&self.owed);
        }
        self.owed.clear();
    }

    /// Heard, but not shown yet.
    pub fn waiting(&self) -> String {
        let word = self.pending.get(self.typed..).unwrap_or_default();
        let gap = if self.typed == 0 && !word.is_empty() { self.gap.as_str() } else { "" };
        [&self.owed, gap, word].concat()
    }

    fn run(&mut self, done: bool, out: &mut String) {
        let text = std::mem::take(&mut self.pending);
        let mut at = 0;
        loop {
            let space = text[at..].len() - text[at..].trim_start().len();
            if space > 0 {
                if !std::mem::replace(&mut self.gap_grows, true) {
                    self.gap.clear();
                }
                self.gap.push_str(&text[at..at + space]);
                at += space;
            }
            if at == text.len() {
                break;
            }
            self.gap_grows = false;
            let end = text[at..].find(char::is_whitespace).map(|n| at + n);
            if end.is_none() && !done {
                self.unfinished(&text[at..], out);
                break;
            }
            let end = end.unwrap_or(text.len());
            match self.word(&text[at..end], &text[end..], done, out) {
                Some(more) => at = end + more,
                None => break,
            }
        }
        self.pending = text[at..].to_string();
    }

    fn english(&self) -> bool {
        match self.options.language {
            Language::English => true,
            Language::Other => false,
            Language::Auto => self.foreign <= 0,
        }
    }

    fn at_start(&self) -> bool {
        !self.started || self.after == After::Stop
    }

    /// Shows the letters of an unfinished word unless it may still have to be left out.
    fn unfinished(&mut self, word: &str, out: &mut String) {
        let (lead, core, tail) = split(word);
        let key = key(core);
        if self.typed == 0 && (key.is_empty() || self.capital || self.comma_open(&key) || self.may_go(&key, tail)) {
            return;
        }
        let shown = match self.said_twice_in_one(core) {
            Some(once) => lead.len() + once.len(),
            None if waits(&key, tail) => lead.len() + core.len(),
            None => word.len(),
        };
        self.show(&word[..shown], &key, out);
    }

    /// Does the rest of this word decide whether the comma before it stays?
    fn comma_open(&self, key: &str) -> bool {
        self.fenced && self.owed == "," && !words::NO_COMMA_AFTER.has(&self.last) && words::NO_COMMA_BEFORE.any_starts_with(key)
    }

    /// Could a word that starts like this be left out? Saying yes too often only costs a moment.
    fn may_go(&self, key: &str, tail: &str) -> bool {
        let squeezed = squeeze(key);
        if self.options.fillers && FILLERS.iter().chain(FILLERS_ANYWHERE).any(|f| f.starts_with(&squeezed)) {
            return true;
        }
        if !self.english() {
            return false;
        }
        let first = key.split('-').next().unwrap_or_default();
        self.options.repeats && (self.last.starts_with(key) || self.before_last.starts_with(key) && self.may_be_pair())
            || self.options.fillers && is_fragment(first) && (tail.is_empty() || tail.starts_with('-') || key.contains('-'))
            || self.options.asides
                && (self.at_start() || self.owed == ",")
                && ["like", "you", "i", "sort"].iter().any(|a| a.starts_with(key))
    }

    /// "the-the": the word once. Also while the second half is still coming.
    fn said_twice_in_one<'w>(&self, core: &'w str) -> Option<&'w str> {
        let (once, again) = core.split_once('-')?;
        let key_once = key(once);
        (self.options.repeats
            && self.english()
            && words::SLIPS.has(&key_once)
            && !again.is_empty()
            && again.split('-').all(|part| key_once.starts_with(&key(part))))
        .then_some(once)
    }

    /// Adds the part of `shown` that is not out yet, with the space and comma owed before it.
    fn show(&mut self, shown: &str, key: &str, out: &mut String) {
        if self.typed == 0 {
            let comma_goes = self.fenced
                && self.owed == ","
                && (words::NO_COMMA_AFTER.has(&self.last) || words::NO_COMMA_BEFORE.has(key));
            if !comma_goes {
                out.push_str(&self.owed);
            }
            self.owed.clear();
            // The space goes before a word, so punctuation can still follow the word before.
            if self.started {
                out.push_str(&self.gap);
            }
            self.started = true;
            out.push_str(&std::mem::take(&mut self.lead));
            if std::mem::take(&mut self.capital) {
                let (lead, core, _) = split(shown);
                out.push_str(lead);
                out.push_str(&capitalized(core));
                out.push_str(&shown[lead.len() + core.len()..]);
                self.typed = shown.len();
                return;
            }
        }
        if shown.len() > self.typed {
            out.push_str(&shown[self.typed..]);
            self.typed = shown.len();
        }
    }

    /// Decides a complete word. Returns how much of `rest` went with it, or `None` to wait.
    fn word(&mut self, word: &str, rest: &str, done: bool, out: &mut String) -> Option<usize> {
        if self.typed > 0 {
            self.keep(word, out);
            return Some(0);
        }
        let before = (self.removed.len(), self.capital);
        let mut word = word;
        let (_, core, tail) = split(word);
        match self.filler(word, rest, done) {
            Verdict::Wait => return None,
            Verdict::Drop => {
                self.leave_out(word, tail, out);
                return Some(0);
            }
            Verdict::Keep => {}
        }
        if self.options.fillers && self.english() {
            match self.broken_off(core, tail, rest, done) {
                Verdict::Wait => return None,
                Verdict::Drop => {
                    self.capital |= core.starts_with(char::is_uppercase);
                    self.removed.push(word.to_string());
                    return Some(0);
                }
                Verdict::Keep => {}
            }
            // "th-the"
            if let Some((piece, meant)) = core.rsplit_once('-') {
                let (piece_key, meant_key) = (key(piece), key(meant));
                // "D-Day" is a name.
                let name = meant.starts_with(char::is_uppercase);
                let small = words::SHORT.has(&meant_key) || words::SLIPS.has(&meant_key) || words::SLIPS_WITHOUT_COMMA.has(&meant_key);
                if small
                    && !name
                    && piece_key.split('-').all(|p| is_fragment(p) && p != "a" && p != "i" && meant_key.starts_with(p))
                {
                    self.capital |= piece.starts_with(char::is_uppercase);
                    self.removed.push(format!("{piece}-"));
                    word = &word[word.len() - tail.len() - meant.len()..];
                }
            }
        }
        let step = self.aside(word, rest, done, out).or_else(|| self.repeat(word, rest, done, out));
        match step {
            Some(None) => {
                // This word comes again when more was heard.
                self.removed.truncate(before.0);
                self.capital = before.1;
                None
            }
            Some(used) => used,
            None => {
                self.keep(word, out);
                Some(0)
            }
        }
    }

    fn keep(&mut self, word: &str, out: &mut String) {
        let (lead, core, tail) = split(word);
        let key = key(core);
        let once = self.said_twice_in_one(core);
        let shown = match once {
            Some(once) => {
                self.removed.push(core[once.len()..].to_string());
                let mut shown = format!("{lead}{once}");
                if !waits(&key, tail) {
                    shown.push_str(tail);
                }
                shown
            }
            None if waits(&key, tail) => format!("{lead}{core}"),
            None => word.to_string(),
        };
        self.show(&shown, &key, out);
        self.typed = 0;
        self.fenced = false;
        self.foreign += words::foreignness(&key);
        if waits(&key, tail) {
            self.owed = tail.to_string();
        }
        self.after = match tail {
            t if is_stop(t) => After::Stop,
            t if t.is_empty() || !self.owed.is_empty() => After::Word,
            _ => After::Other,
        };
        self.cleft |= words::CLEFT.has(&key);
        self.third_last = std::mem::take(&mut self.before_last);
        self.before_last = std::mem::take(&mut self.last);
        // "We asked IT, it was fine": the department is not the pronoun.
        self.last = if is_acronym(core) { String::new() } else { once.map_or(key, self::key) };
        if self.after == After::Stop {
            self.new_sentence();
        }
    }

    fn new_sentence(&mut self) {
        self.after = After::Stop;
        self.cleft = false;
        self.last.clear();
        self.before_last.clear();
        self.third_last.clear();
    }

    /// Repairs the punctuation and the capital around a word that goes.
    fn leave_out(&mut self, word: &str, tail: &str, out: &mut String) {
        self.removed.push(word.to_string());
        let (lead, core, _) = split(word);
        self.lead.push_str(lead.trim_matches(|c: char| matches!(c, ',' | '.' | '-' | '–' | '—' | '…')));
        if self.at_start() {
            self.capital |= core.starts_with(char::is_uppercase);
        } else if is_stop(tail) {
            // "we can go, um. Then" keeps the full stop.
            self.owed.clear();
            out.push_str(tail);
            self.new_sentence();
            return;
        }
        self.fenced = true;
    }

    fn filler(&self, word: &str, rest: &str, done: bool) -> Verdict {
        use Verdict::{Drop, Keep, Wait};
        let (lead, core, tail) = split(word);
        let key = key(core);
        let squeezed = squeeze(&key);
        let anywhere = FILLERS_ANYWHERE.contains(&squeezed.as_str());
        let english = FILLERS.contains(&squeezed.as_str()) && key != "err";
        if !self.options.fillers || !(anywhere || english) || is_acronym(core) || !is_plain(tail) || lead.contains(['\'', '’', '‘']) {
            return Keep;
        }
        if words::MENTIONS.has(&self.last) && !lead.is_empty() | self.owed.is_empty() {
            return Keep;
        }
        if key == "uh" && tail.is_empty() {
            match ahead(rest, done, 0) {
                Some(next) if matches!(self::key(split(next).1).as_str(), "huh" | "oh") => return Keep,
                None if !done => return Wait,
                _ => {}
            }
        }
        // "The er" without a comma is the emergency room.
        if key == "er" && tail.is_empty() && self.owed.is_empty() && matches!(self.last.as_str(), "the" | "an") {
            return Keep;
        }
        if anywhere || squeezed == "erm" {
            return Drop;
        }
        match self.options.language {
            Language::English => Drop,
            Language::Other => Keep,
            // "Um vier Uhr" and "Er ist da" are German, the words around them tell.
            Language::Auto => {
                let mut foreign = self.foreign;
                for n in 0..5 {
                    if foreign != 0 {
                        break;
                    }
                    match ahead(rest, done, n) {
                        Some(next) => foreign += words::foreignness(&self::key(split(next).1)),
                        None if done => break,
                        None => return Wait,
                    }
                }
                if foreign < 0 || foreign == 0 && key != "er" { Drop } else { Keep }
            }
        }
    }

    /// "I th- think"
    fn broken_off(&self, core: &str, tail: &str, rest: &str, done: bool) -> Verdict {
        let key = key(core);
        if !is_fragment(&key) || key == "a" || key == "i" || tail.is_empty() || !tail.chars().all(|c| matches!(c, '-' | '–' | '—' | ',')) || !tail.starts_with(['-', '–', '—']) {
            return Verdict::Keep;
        }
        match ahead(rest, done, 0) {
            Some(next) if self::key(split(next).1).starts_with(&key) => Verdict::Drop,
            Some(_) => Verdict::Keep,
            None if done => Verdict::Keep,
            None => Verdict::Wait,
        }
    }

    /// "you know", "I mean", "sort of" and "like" where commas show that they only fill a pause.
    fn aside(&mut self, word: &str, rest: &str, done: bool, out: &mut String) -> Option<Option<usize>> {
        let inside = self.owed == ",";
        if !self.options.asides || !self.english() || !(inside || self.at_start()) {
            return None;
        }
        let (_, core, tail) = split(word);
        let first = key(core);
        if first == "like" {
            if !inside || tail != "," {
                return None;
            }
            return match ahead(rest, done, 0) {
                Some(next) => {
                    let next = key(split(next).1);
                    if words::NUMBERS.has(&next) || next.starts_with(|c: char| c.is_ascii_digit()) {
                        return None;
                    }
                    self.leave_out(word, tail, out);
                    Some(Some(0))
                }
                None if done => None,
                None => Some(None),
            };
        }
        let second = match first.as_str() {
            "you" => "know",
            "i" => "mean",
            "sort" => "of",
            _ => return None,
        };
        if !tail.is_empty() {
            return None;
        }
        let Some(next) = ahead(rest, done, 0) else { return (!done).then_some(None) };
        let (lead, next_core, tail) = split(next);
        let closed = tail == "," || inside && matches!(tail, "." | "!");
        // "If you know, you know."
        let echo = self.before_last == first && self.last == second;
        if !lead.is_empty() || key(next_core) != second || !closed || echo || first == "sort" && !inside {
            return None;
        }
        let used = next.as_ptr() as usize - rest.as_ptr() as usize + next.len();
        self.leave_out(word, "", out);
        self.leave_out(next, tail, out);
        Some(Some(used))
    }

    /// Are the last two words a pair that nobody says twice on purpose?
    fn may_be_pair(&self) -> bool {
        let (first, second) = (self.before_last.as_str(), self.last.as_str());
        let opens = self.third_last.is_empty() || words::BEFORE_PAIR.has(&self.third_last);
        words::PAIR_END.has(second) && (words::SLIPS.has(first) || words::SLIPS_WITHOUT_COMMA.has(first))
            || opens && words::SUBJECTS.has(first) && words::PAIR_VERBS.has(second)
            || opens && words::ASKING.has(first) && words::SUBJECTS.has(second)
            || first == "let" && second == "me"
    }

    /// Was the last word said twice by accident, now that it comes again?
    fn is_slip(&self, key: &str, tail: &str, rest: &str, done: bool) -> Verdict {
        let before = self.before_last.as_str();
        let comma = !self.owed.is_empty();
        let opened = words::OPENERS.has(before);
        let next_in = |list: &words::List| ahead(rest, done, 0).map(|next| list.has(&self::key(split(next).1)));
        let slip = match key {
            // "My, my!"
            "my" => !(before.is_empty() && !tail.is_empty()),
            "for" | "in" | "on" | "at" | "to" | "with" | "by" | "of" | "from" => !words::TAKES_PARTICLE.has(before),
            "it" | "you" => opened || before.is_empty() && !comma,
            "is" | "are" | "was" | "were" | "has" => !self.cleft,
            "what" | "how" | "where" => !comma || opened || before.is_empty(),
            "so" if before.is_empty() && tail.is_empty() => match next_in(&words::AFTER_SO) {
                None if !done => return Verdict::Wait,
                next => next == Some(true),
            },
            "this" if !comma || opened => match next_in(&words::AFTER_THIS) {
                None if !done && !is_stop(tail) => return Verdict::Wait,
                next => next != Some(true),
            },
            _ => words::SLIPS.has(key) || words::SLIPS_WITHOUT_COMMA.has(key) && !comma,
        };
        if slip { Verdict::Drop } else { Verdict::Keep }
    }

    /// "the the" and "in the in the": the second copy goes.
    fn repeat(&mut self, word: &str, rest: &str, done: bool, out: &mut String) -> Option<Option<usize>> {
        let (lead, core, tail) = split(word);
        let key = key(core);
        if !self.options.repeats
            || !self.english()
            || self.after != After::Word
            || !lead.is_empty()
            || is_acronym(core)
            || key.is_empty()
            || !is_plain(tail)
        {
            return None;
        }
        if key == self.last {
            match self.is_slip(&key, tail, rest, done) {
                Verdict::Keep => return None,
                Verdict::Wait => return Some(None),
                Verdict::Drop => {}
            }
            self.removed.push(word.to_string());
            self.second_copy_gone(&key, tail, out);
            return Some(Some(0));
        }
        if key != self.before_last || !tail.is_empty() || !self.may_be_pair() {
            return None;
        }
        let Some(next) = ahead(rest, done, 0) else { return (!done).then_some(None) };
        let (lead, next_core, tail) = split(next);
        if !lead.is_empty() || self::key(next_core) != self.last || !is_plain(tail) || is_stop(tail) {
            return None;
        }
        // At the very end "so it is, it is" may be meant.
        let used = next.as_ptr() as usize - rest.as_ptr() as usize + next.len();
        if ahead(&rest[used..], done, 0).is_none() {
            return (!done).then_some(None);
        }
        self.removed.push(format!("{word} {next}"));
        let second = std::mem::take(&mut self.last);
        self.second_copy_gone(&second, tail, out);
        self.last = second;
        Some(Some(used))
    }

    fn second_copy_gone(&mut self, key: &str, tail: &str, out: &mut String) {
        self.owed.clear();
        if is_stop(tail) {
            out.push_str(tail);
            self.new_sentence();
        } else if tail == "," && !words::CANNOT_END.has(key) {
            self.owed.push(',');
        }
    }
}

/// A capital first letter, unless the word has a spelling of its own such as iPhone.
fn capitalized(core: &str) -> String {
    let mut chars = core.chars();
    match chars.next() {
        Some(first) if !core.chars().any(char::is_uppercase) => first.to_uppercase().chain(chars).collect(),
        _ => core.to_string(),
    }
}
