//! When to type what. No system calls, so all of it can be tested with a pretend field.

use super::place::Wait;
use crate::text::{Typable, pieces};
use std::time::{Duration, Instant};
use unicode_segmentation::UnicodeSegmentation;

/// After the user's own last key, so that our words do not mix with theirs.
const USER_PAUSE: Duration = Duration::from_secs(1);
/// The engine hands over words about this often.
const FIRST_GAP: Duration = Duration::from_millis(160);
/// A piece is typed out within this, however long the engine took for the next one, so nothing piles up.
/// It is also how much later than without the light the last word may stand there.
const LONGEST: Duration = Duration::from_millis(120);
/// After the key is up, the rest goes out within this. The letters are spread to the very end of it, and
/// the promise is 120 ms, so this leaves room for a slow app.
const LAST: Duration = Duration::from_millis(80);
/// Slower than this per letter looks like somebody typing, not like words flowing in.
const SLOWEST: Duration = Duration::from_millis(18);
/// Faster than this per step, several letters go out at once.
const QUICKEST: Duration = Duration::from_millis(4);
/// How long after the last letter the app is asked where the word ended, so that it has drawn it.
/// Chromium takes about one letter at quick pace to catch up, so it is never measured sooner.
const SETTLE: Duration = SLOWEST;

/// The field, real or pretend.
pub trait Desk {
    /// Asked before every piece, so it must be quick.
    fn in_front(&mut self) -> Result<(), Wait>;
    /// Asked once before each run of pieces. `field` asks for the closer look at the field itself.
    fn ready(&mut self, field: bool) -> Result<(), Wait>;
    fn put(&mut self, text: &str);
    /// A word is about to be typed, at the cursor as it is now.
    fn word_starts(&mut self) {}
    /// The word stands there, and the app had time to draw it.
    fn word_ends(&mut self) {}
    /// The cursor may have moved for another reason, so the open word cannot be measured.
    fn word_dropped(&mut self) {}
}

#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    /// Everything stands there.
    Done,
    /// The user is typing, or the next letter is due then. Ask again then.
    Until(Instant),
    /// Another app or field has the keyboard.
    Away { app: Option<String> },
}

pub struct Flow {
    want: String,
    /// Bytes of `want` that were typed.
    done: usize,
    typable: Typable,
    user_typed: Option<Instant>,
    look_closer: bool,
    /// The field was looked at for this run of letters.
    checked: bool,
    /// Letter by letter, with a report for every word.
    glow: bool,
    /// How long the engine takes from one piece to the next, as seen so far.
    gap: Duration,
    last_set: Option<Instant>,
    /// Each piece stands there by its time: the end of the piece in bytes of `want`, and the time.
    deadlines: Vec<(usize, Instant)>,
    next: Option<Instant>,
    word_open: bool,
    /// The open word has more than punctuation. Punctuation that the engine adds to a word a moment later is
    /// not a word of its own, and a light behind a lone comma looks like a smudge.
    word_letters: bool,
    /// The key is up: what still comes goes out quickly.
    ending: bool,
    /// The last word is complete and is measured then.
    word_close: Option<Instant>,
}

impl Default for Flow {
    fn default() -> Flow {
        Flow {
            want: String::new(),
            done: 0,
            typable: Typable::default(),
            user_typed: None,
            look_closer: false,
            checked: false,
            glow: false,
            gap: FIRST_GAP,
            last_set: None,
            deadlines: vec![],
            next: None,
            word_open: false,
            word_letters: false,
            ending: false,
            word_close: None,
        }
    }
}

impl Flow {
    /// Text only ever grows. Anything that would change what was typed is ignored.
    pub fn set(&mut self, text: &str, now: Instant) {
        if !text.starts_with(&self.want[..self.done]) {
            return;
        }
        if text.len() > self.want.len() {
            if let Some(last) = self.last_set {
                let gap = now.saturating_duration_since(last).clamp(Duration::from_millis(40), Duration::from_millis(400));
                self.gap = (self.gap * 3 + gap) / 4;
            }
            self.last_set = Some(now);
            let within = if self.ending { LAST } else { self.gap.min(LONGEST) };
            self.deadlines.push((text.len(), now + within));
        }
        self.want = text.to_string();
    }

    /// Words flow in letter by letter, and every word is reported.
    pub fn glow(&mut self, on: bool) {
        self.glow = on;
    }

    /// The key is up: whatever is left, and whatever the engine still hears, goes out quickly.
    pub fn ending(&mut self, now: Instant) {
        self.ending = true;
        for (_, at) in &mut self.deadlines {
            *at = (*at).min(now + LAST);
        }
    }

    /// The last words.
    pub fn finish(&mut self, text: &str, now: Instant) {
        self.ending(now);
        self.set(text, now);
    }

    pub fn user_typed(&mut self, now: Instant) {
        self.user_typed = Some(now);
        self.look_closer = true;
    }

    pub fn user_clicked(&mut self) {
        self.look_closer = true;
    }

    pub fn typed(&self) -> &str {
        &self.want[..self.done]
    }

    /// What `text` has beyond the words that were typed.
    pub fn missing<'a>(&self, text: &'a str) -> &'a str {
        let same: usize = self.typed().chars().zip(text.chars()).take_while(|(a, b)| a == b).map(|(a, _)| a.len_utf8()).sum();
        &text[same..]
    }

    fn end_word(&mut self, desk: &mut impl Desk) {
        if self.word_letters { desk.word_ends() } else { desk.word_dropped() }
    }

    fn drop_word(&mut self, desk: &mut impl Desk) {
        if self.word_open || self.word_close.is_some() {
            desk.word_dropped();
        }
        (self.word_open, self.word_close) = (false, None);
    }

    fn away(&mut self, app: Option<String>, desk: &mut impl Desk) -> Step {
        // Somebody else had the keyboard, so the field must be looked at again when it is back.
        self.look_closer = true;
        self.checked = false;
        self.drop_word(desk);
        Step::Away { app }
    }

    /// Types as much as may be typed now.
    pub fn step(&mut self, now: Instant, desk: &mut impl Desk) -> Step {
        if self.done == self.want.len() {
            self.checked = false;
            return match self.word_close {
                Some(at) if at > now => Step::Until(at),
                // Another app may have come in the time the app was given to draw the word: its light would
                // shine on that app's window.
                Some(_) if desk.in_front().is_err() => {
                    self.drop_word(desk);
                    Step::Done
                }
                Some(_) => {
                    self.end_word(desk);
                    self.word_close = None;
                    Step::Done
                }
                None => Step::Done,
            };
        }
        if let Some(until) = self.user_typed.map(|at| at + USER_PAUSE).filter(|until| *until > now) {
            self.checked = false;
            self.drop_word(desk);
            return Step::Until(until);
        }
        if let Some(next) = self.next.filter(|next| *next > now && self.glow) {
            return Step::Until(next);
        }
        if !self.checked {
            if let Err(Wait::Elsewhere { app }) = desk.in_front().and_then(|()| desk.ready(self.look_closer)) {
                return self.away(app, desk);
            }
            (self.look_closer, self.checked) = (false, true);
        }
        // Evenly over the time left, so that every piece is out by its time and nothing piles up.
        let done = self.done;
        self.deadlines.retain(|(end, _)| *end > done);
        let each = self.deadlines.iter().map(|(end, at)| {
            let count = self.want.get(done..*end).map_or(1, |rest| rest.graphemes(true).count().max(1));
            at.saturating_duration_since(now) / count as u32
        }).min().unwrap_or_default().min(SLOWEST);
        if !self.glow || each.is_zero() {
            self.drop_word(desk);
            for piece in pieces(&self.want[self.done..], 20) {
                if let Err(Wait::Elsewhere { app }) = desk.in_front() {
                    return self.away(app, desk);
                }
                let text = self.typable.push(piece);
                if !text.is_empty() {
                    desk.put(&text);
                }
                self.done += piece.len();
            }
            self.checked = false;
            return Step::Done;
        }
        let at_once = QUICKEST.as_nanos().div_ceil(each.as_nanos().max(1)).max(1) as usize;
        // Several letters in one go come too fast to measure each word.
        if at_once > 1 {
            self.drop_word(desk);
        } else if self.word_close.take().is_some() {
            // More came before the last word was measured: it may go on, or end at the next space.
            self.word_open = true;
        }
        for letter in self.want[done..].graphemes(true).take(at_once).map(str::to_owned).collect::<Vec<_>>() {
            if let Err(Wait::Elsewhere { app }) = desk.in_front() {
                return self.away(app, desk);
            }
            let text = self.typable.push(&letter);
            // A line break comes out as a space together with the next letter, and it ends a word too.
            let letters = text.trim_start();
            let space = &text[..text.len() - letters.len()];
            if !space.is_empty() {
                if at_once == 1 && self.word_open {
                    self.end_word(desk);
                    self.word_open = false;
                }
                desk.put(space);
            }
            if !letters.is_empty() {
                if at_once == 1 && !self.word_open {
                    desk.word_starts();
                    (self.word_open, self.word_letters) = (true, false);
                }
                self.word_letters |= letters.chars().any(|c| !c.is_whitespace() && !is_mark(c));
                desk.put(letters);
            }
            self.done += letter.len();
        }
        let mut step = each * at_once as u32;
        // The word is measured right before the space after it: the app gets the time to draw it, as long
        // as that does not make the piece late.
        if at_once == 1 && self.word_open && self.want[self.done..].starts_with(char::is_whitespace) {
            let due = self.deadlines.iter().map(|(_, at)| at.saturating_duration_since(now)).min().unwrap_or_default();
            step = step.max(SETTLE.min(due));
        }
        self.next = Some(now + step);
        if self.done < self.want.len() {
            return Step::Until(now + step);
        }
        self.checked = false;
        if self.word_open {
            self.word_open = false;
            let at = now + SETTLE.max(step);
            self.word_close = Some(at);
            return Step::Until(at);
        }
        Step::Done
    }
}

/// Punctuation, which only ever goes with a word.
fn is_mark(c: char) -> bool {
    c.is_ascii_punctuation() || "…“”‘’«»¿¡–—·".contains(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Pretend {
        field: String,
        away: Option<&'static str>,
        wrong_field: bool,
        /// Another app comes to the front after this many pieces.
        leave_after: Option<usize>,
        /// Every put and word event, with the time of the step.
        log: Vec<(Duration, String)>,
        now: Duration,
    }

    impl Desk for Pretend {
        fn in_front(&mut self) -> Result<(), Wait> {
            match self.away {
                Some(app) => Err(Wait::Elsewhere { app: Some(app.into()) }),
                None => Ok(()),
            }
        }
        fn ready(&mut self, field: bool) -> Result<(), Wait> {
            if field && self.wrong_field { Err(Wait::Elsewhere { app: None }) } else { Ok(()) }
        }
        fn put(&mut self, text: &str) {
            assert!(self.away.is_none(), "typed into another app");
            self.field += text;
            if let Some(left) = &mut self.leave_after {
                *left -= 1;
                if *left == 0 {
                    (self.away, self.leave_after) = (Some("Safari"), None);
                }
            }
            self.log.push((self.now, text.into()));
        }
        fn word_starts(&mut self) {
            self.log.push((self.now, "<".into()));
        }
        fn word_ends(&mut self) {
            self.log.push((self.now, ">".into()));
        }
        fn word_dropped(&mut self) {
            self.log.push((self.now, "x".into()));
        }
    }

    /// Steps whenever the flow asks to, and hands over each text at its time, until `end`.
    fn drive(flow: &mut Flow, desk: &mut Pretend, sets: &[(u64, &str)], finish: Option<u64>, end: u64) {
        let start = Instant::now();
        let mut events: Vec<(u64, Option<&str>)> = sets.iter().map(|(at, text)| (*at, Some(*text))).collect();
        events.extend(finish.map(|at| (at, None)));
        events.sort_by_key(|(at, _)| *at);
        let mut t = Duration::ZERO;
        let mut wake: Option<Duration> = None;
        let mut i = 0;
        while t <= Duration::from_millis(end) {
            while i < events.len() && Duration::from_millis(events[i].0) <= t {
                let text = events[i].1.unwrap_or_else(|| sets.last().unwrap().1);
                match events[i].1 {
                    // The key goes up.
                    Some("") => flow.ending(start + t),
                    Some(_) => flow.set(text, start + t),
                    None => flow.finish(text, start + t),
                }
                i += 1;
            }
            desk.now = t;
            wake = match flow.step(start + t, desk) {
                Step::Until(at) => Some(at - start),
                _ => None,
            };
            let next_event = events.get(i).map(|(at, _)| Duration::from_millis(*at));
            t = match (wake, next_event) {
                (Some(a), Some(b)) => a.min(b),
                (Some(a), None) | (None, Some(a)) => a,
                (None, None) => break,
            };
        }
        assert!(wake.is_none(), "still busy at the end");
    }

    fn glowing() -> Flow {
        let mut flow = Flow::default();
        flow.glow(true);
        flow
    }

    #[test]
    fn types_only_the_new_part() {
        let (mut flow, mut desk, now) = (Flow::default(), Pretend::default(), Instant::now());
        for text in ["Hello", "Hello", "Hello world,", "Hello world,\nthis is é 😀 fine"] {
            flow.set(text, now);
            assert_eq!(flow.step(now, &mut desk), Step::Done);
        }
        assert_eq!(desk.field, "Hello world, this is é 😀 fine");
        assert_eq!(flow.typed(), "Hello world,\nthis is é 😀 fine");
    }

    #[test]
    fn never_takes_anything_back() {
        let (mut flow, mut desk, now) = (Flow::default(), Pretend::default(), Instant::now());
        flow.set("I went to the see", now);
        flow.step(now, &mut desk);
        flow.set("I went to the sea today", now);
        assert_eq!(flow.step(now, &mut desk), Step::Done);
        assert_eq!(desk.field, "I went to the see");
        assert_eq!(flow.missing("I went to the sea today"), "a today");
        assert_eq!(flow.missing("I went to the see, yes"), ", yes");
    }

    #[test]
    fn waits_while_another_app_is_in_front() {
        let (mut flow, now) = (Flow::default(), Instant::now());
        let mut desk = Pretend { leave_after: Some(2), ..Default::default() };
        let text = "one two three four five six seven eight nine ten eleven twelve";
        flow.set(text, now);
        assert_eq!(flow.step(now, &mut desk), Step::Away { app: Some("Safari".into()) });
        assert!(desk.field.len() <= 40 && !desk.field.is_empty());
        assert_eq!(format!("{}{}", flow.typed(), flow.missing(text)), text);
        desk.away = None;
        assert_eq!(flow.step(now, &mut desk), Step::Done);
        assert_eq!(desk.field, text);
    }

    #[test]
    fn looks_at_the_field_after_a_click_and_after_coming_back() {
        let (mut flow, mut desk, now) = (Flow::default(), Pretend { wrong_field: true, ..Default::default() }, Instant::now());
        flow.set("a", now);
        assert_eq!(flow.step(now, &mut desk), Step::Done);
        flow.user_clicked();
        flow.set("ab", now);
        assert_eq!(flow.step(now, &mut desk), Step::Away { app: None });
        assert_eq!(flow.step(now, &mut desk), Step::Away { app: None });
        desk.wrong_field = false;
        assert_eq!(flow.step(now, &mut desk), Step::Done);
        (desk.away, desk.wrong_field) = (Some("Mail"), true);
        flow.set("abc", now);
        flow.step(now, &mut desk);
        desk.away = None;
        assert_eq!(flow.step(now, &mut desk), Step::Away { app: None });
        assert_eq!(desk.field, "ab");
    }

    #[test]
    fn the_users_own_keys_come_first() {
        let (mut flow, mut desk, now) = (Flow::default(), Pretend::default(), Instant::now());
        flow.set("words", now);
        flow.user_typed(now);
        assert_eq!(flow.step(now, &mut desk), Step::Until(now + USER_PAUSE));
        let later = now + Duration::from_millis(900);
        flow.user_typed(later);
        assert_eq!(flow.step(now + USER_PAUSE, &mut desk), Step::Until(later + USER_PAUSE));
        assert_eq!(flow.step(later + USER_PAUSE, &mut desk), Step::Done);
        assert_eq!(desk.field, "words");
    }

    #[test]
    fn letters_flow_in_evenly_and_every_word_is_reported() {
        let (mut flow, mut desk) = (glowing(), Pretend::default());
        let text = "Hello wörld, 👨‍👩‍👧 fine";
        drive(&mut flow, &mut desk, &[(0, "Hello wörld,"), (120, text)], None, 1000);
        assert_eq!(desk.field, text);
        let puts: Vec<_> = desk.log.iter().filter(|(_, e)| !["<", ">", "x"].contains(&e.as_str())).collect();
        assert_eq!(puts.len(), text.graphemes(true).count(), "one letter at a time");
        for pair in puts.windows(2) {
            let gap = pair[1].0 - pair[0].0;
            assert!(gap >= Duration::from_millis(5) && gap <= SLOWEST, "{gap:?}");
        }
        assert!(puts.last().unwrap().0 <= Duration::from_millis(120) + LONGEST);
        let words: String = desk.log.iter().filter(|(_, e)| ["<", ">"].contains(&e.as_str())).map(|(_, e)| e.as_str()).collect();
        assert_eq!(words, "<><><><>");
        // The last word is measured after the app had time to draw it.
        let (end, _) = desk.log.last().unwrap();
        assert!(*end >= puts.last().unwrap().0 + SETTLE);
        // A word ends right before the space after it, and starts right before its first letter.
        let order: Vec<_> = desk.log.iter().map(|(_, e)| e.as_str()).take(8).collect();
        assert_eq!(order, ["<", "H", "e", "l", "l", "o", ">", " "]);
    }

    #[test]
    fn a_mark_that_comes_late_is_no_word_of_its_own() {
        let (mut flow, mut desk) = (glowing(), Pretend::default());
        drive(&mut flow, &mut desk, &[(0, "Hello"), (500, "Hello,"), (700, "Hello, “so”")], None, 2000);
        assert_eq!(desk.field, "Hello, “so”");
        let words: String = desk.log.iter().filter(|(_, e)| ["<", ">", "x"].contains(&e.as_str())).map(|(_, e)| e.as_str()).collect();
        assert_eq!(words, "<><x<>");
    }

    #[test]
    fn after_the_key_is_up_words_come_quickly() {
        let sets = [(0, "One two"), (150, "One two three"), (300, "One two three four"), (450, "One two three four five six seven")];
        // The engine handed over a piece every 150 ms, so a piece is spread over up to `LONGEST`.
        let (mut flow, mut desk) = (glowing(), Pretend::default());
        drive(&mut flow, &mut desk, &sets, None, 2000);
        let last_letter = |desk: &Pretend| desk.log.iter().filter(|(_, e)| e.len() == 1 && !"<>x".contains(e.as_str())).last().unwrap().0;
        assert!(last_letter(&desk) > Duration::from_millis(450) + LAST, "{:?}", last_letter(&desk));
        // With the key up at 400 ms, the last piece goes out within `LAST`.
        let (mut flow, mut desk) = (glowing(), Pretend::default());
        drive(&mut flow, &mut desk, &[sets[0], sets[1], sets[2], (400, ""), sets[3]], None, 2000);
        assert_eq!(desk.field, sets[3].1);
        assert!(last_letter(&desk) <= Duration::from_millis(450) + LAST, "{:?}", last_letter(&desk));
    }

    #[test]
    fn a_word_is_measured_once_the_app_has_drawn_it() {
        let (mut flow, mut desk) = (glowing(), Pretend::default());
        // Quick letters: 8 in 120 ms.
        let text = "aa bb cc";
        drive(&mut flow, &mut desk, &[(0, text)], None, 1000);
        assert_eq!(desk.field, text);
        let mut last_letter = None;
        let mut measured = 0;
        for (at, event) in &desk.log {
            match event.as_str() {
                ">" => {
                    assert!(*at >= last_letter.unwrap() + SETTLE, "{at:?}");
                    measured += 1;
                }
                "<" | "x" | " " => {}
                _ => last_letter = Some(*at),
            }
        }
        assert_eq!(measured, 3);
        assert!(desk.log.last().unwrap().0 <= LONGEST + SETTLE, "quick letters, and still on time");
    }

    #[test]
    fn short_words_go_slowly_but_never_slower_than_typing() {
        let (mut flow, mut desk) = (glowing(), Pretend::default());
        drive(&mut flow, &mut desk, &[(0, "Hi")], None, 1000);
        assert_eq!(desk.log.iter().map(|(at, e)| (at.as_millis(), e.as_str())).collect::<Vec<_>>(), [(0, "<"), (0, "H"), (18, "i"), (36, ">")]);
    }

    #[test]
    fn never_a_backlog() {
        let (mut flow, mut desk) = (glowing(), Pretend::default());
        let mut sets = vec![];
        let mut text = String::new();
        for i in 0..40u64 {
            // Pieces of very different sizes, sometimes late, once a long sentence at once.
            let piece = match i % 7 {
                3 => " and then a much longer piece of a sentence that came in one go,".to_string(),
                5 => " é👍".to_string(),
                _ => format!(" word{i}"),
            };
            text += &piece;
            let at = i * 160 + if i % 4 == 0 { 90 } else { 0 };
            sets.push((at, text.clone()));
        }
        let sets: Vec<(u64, &str)> = sets.iter().map(|(at, t)| (*at, t.as_str())).collect();
        drive(&mut flow, &mut desk, &sets, None, 40 * 160 + 1000);
        assert_eq!(desk.field, text);
        // Each text stands there completely within `LONGEST` of being handed over.
        let mut typed = String::new();
        let mut log = desk.log.iter().filter(|(_, e)| !["<", ">", "x"].contains(&e.as_str()));
        for (at, want) in &sets {
            while !typed.starts_with(*want) {
                let (put, text) = log.next().unwrap();
                assert!(put.as_millis() as u64 <= at + LONGEST.as_millis() as u64, "late at {put:?}");
                typed += text;
            }
        }
    }

    #[test]
    fn the_rest_goes_out_within_120_ms_after_the_key_is_up() {
        let (mut flow, mut desk) = (glowing(), Pretend::default());
        let text = "a rather long last sentence that the engine heard only at the very end of it all";
        drive(&mut flow, &mut desk, &[(0, "a"), (300, text)], Some(310), 2000);
        assert_eq!(desk.field, text);
        let last = desk.log.iter().rfind(|(_, e)| !["<", ">", "x"].contains(&e.as_str())).unwrap().0;
        assert!(last <= Duration::from_millis(310) + LAST, "{last:?}");
    }

    #[test]
    fn a_word_is_dropped_when_another_app_comes_in_between() {
        let (mut flow, now) = (glowing(), Instant::now());
        let mut desk = Pretend { leave_after: Some(3), ..Default::default() };
        flow.set("Hello there", now);
        let mut t = now;
        while let Step::Until(at) = flow.step(t, &mut desk) {
            t = at;
        }
        assert_eq!(desk.field, "Hel");
        assert_eq!(desk.log.last().unwrap().1, "x");
        desk.away = None;
        drive(&mut flow, &mut desk, &[], None, 1000);
        assert_eq!(desk.field, "Hello there");
        assert_eq!(flow.typed(), "Hello there");
    }

    #[test]
    fn the_last_word_is_not_measured_once_another_app_came() {
        let (mut flow, mut desk) = (glowing(), Pretend { leave_after: Some(2), ..Default::default() });
        drive(&mut flow, &mut desk, &[(0, "Hi")], None, 1000);
        let log: Vec<_> = desk.log.iter().map(|(_, e)| e.as_str()).collect();
        assert_eq!(log, ["<", "H", "i", "x"]);
        assert_eq!(flow.typed(), "Hi");
    }

    #[test]
    fn a_line_break_ends_a_word_like_a_space() {
        let (mut flow, mut desk) = (glowing(), Pretend::default());
        drive(&mut flow, &mut desk, &[(0, "one\ntwo")], None, 1000);
        assert_eq!(desk.field, "one two");
        let log: Vec<_> = desk.log.iter().map(|(_, e)| e.as_str()).collect();
        assert_eq!(log, ["<", "o", "n", "e", ">", " ", "<", "t", "w", "o", ">"]);
    }
}
