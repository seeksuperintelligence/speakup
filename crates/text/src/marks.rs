//! What was heard next to what was typed, word by word.

use crate::cleaner::{key, split};
use crate::opening::is_dense;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mark {
    pub text: String,
    pub kind: MarkKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkKind {
    Same,
    /// Heard, but not typed.
    Removed,
    /// Typed, but not heard: punctuation, a capital, or the user's own replacement.
    Added,
}

/// A word and the white space before it.
struct Word<'a> {
    space: &'a str,
    text: &'a str,
    key: String,
}

fn words(text: &str) -> Vec<Word<'_>> {
    let mut words = Vec::new();
    let mut at = 0;
    while at < text.len() {
        let rest = &text[at..];
        let space = rest.len() - rest.trim_start().len();
        let body = &rest[space..];
        let Some(first) = body.chars().next() else { break };
        // Chinese and its neighbors have no spaces, there every character counts as a word.
        let len = if is_dense(first) {
            first.len_utf8()
        } else {
            length(body)
        };
        words.push(Word { space: &rest[..space], text: &body[..len], key: key(split(&body[..len]).1) });
        at += space + len;
    }
    words
}

/// "th-the" counts as two words, so that one of them can be left out.
fn length(body: &str) -> usize {
    let mut previous = ' ';
    for (at, c) in body.char_indices() {
        if c.is_whitespace() || is_dense(c) {
            return at;
        }
        if c == '-' && previous.is_alphanumeric() {
            return at + 1;
        }
        previous = c;
    }
    body.len()
}

fn same(a: &Word<'_>, b: &Word<'_>) -> bool {
    a.key == b.key && (!a.key.is_empty() || a.text == b.text)
}

/// How far to look for the place where both texts meet again.
const REACH: usize = 60;

/// Joining `Same` and `Added` gives exactly `typed`. `Same` and `Removed` hold every word of `heard`.
pub fn marks(heard: &str, typed: &str) -> Vec<Mark> {
    let mut out = Marks::default();
    let (a, b) = (words(heard), words(typed));
    let (mut i, mut k) = (0, 0);
    while i < a.len() || k < b.len() {
        if i < a.len() && k < b.len() && same(&a[i], &b[k]) {
            out.word(&a[i], &b[k]);
            i += 1;
            k += 1;
            continue;
        }
        let (skip_a, skip_b) = meeting(&a[i..], &b[k..]);
        for word in &a[i..i + skip_a] {
            out.removed(word);
        }
        for word in &b[k..k + skip_b] {
            out.add(MarkKind::Added, word.space);
            out.add(MarkKind::Added, word.text);
        }
        i += skip_a;
        k += skip_b;
    }
    // White space at the end belongs to what was typed.
    out.add(MarkKind::Same, &typed[typed.trim_end().len()..]);
    out.0
}

/// The fewest words to skip on both sides until the texts agree again, for two words if there are two.
fn meeting(a: &[Word<'_>], b: &[Word<'_>]) -> (usize, usize) {
    for total in 1..=2 * REACH {
        for skip_b in 0..=total.min(b.len()) {
            let skip_a = total - skip_b;
            if skip_a >= a.len() || skip_b >= b.len() || !same(&a[skip_a], &b[skip_b]) {
                continue;
            }
            match (a.get(skip_a + 1), b.get(skip_b + 1)) {
                (Some(x), Some(y)) if !same(x, y) && skip_b > 0 => {}
                _ => return (skip_a, skip_b),
            }
        }
    }
    // Nothing near agrees: step over one piece, or over everything that is left.
    if a.len() > REACH && b.len() > REACH { (REACH, REACH) } else { (a.len(), b.len()) }
}

#[derive(Default)]
struct Marks(Vec<Mark>);

impl Marks {
    fn add(&mut self, kind: MarkKind, text: &str) {
        if text.is_empty() {
            return;
        }
        match self.0.last_mut() {
            Some(last) if last.kind == kind => last.text.push_str(text),
            _ => self.0.push(Mark { text: text.to_string(), kind }),
        }
    }

    fn removed(&mut self, word: &Word<'_>) {
        self.add(MarkKind::Removed, word.space);
        self.add(MarkKind::Removed, word.text);
    }

    fn word(&mut self, heard: &Word<'_>, typed: &Word<'_>) {
        use MarkKind::{Added, Removed, Same};
        let apart = self.0.iter().rev().find(|m| m.kind != Added).is_none_or(|m| m.text.ends_with(char::is_whitespace));
        if typed.space.is_empty() && !apart {
            self.add(Removed, heard.space);
        }
        self.add(Same, typed.space);
        if heard.text == typed.text {
            return self.add(Same, typed.text);
        }
        let (lead_a, core_a, tail_a) = split(heard.text);
        let (lead_b, core_b, tail_b) = split(typed.text);
        self.change(lead_a, lead_b);
        if core_a.chars().count() == core_b.chars().count() {
            for (x, y) in core_a.chars().zip(core_b.chars()) {
                self.change(x.encode_utf8(&mut [0; 4]), y.encode_utf8(&mut [0; 4]));
            }
        } else {
            self.change(core_a, core_b);
        }
        let shared = tail_a.chars().zip(tail_b.chars()).take_while(|(x, y)| x == y).map(|(x, _)| x.len_utf8()).sum::<usize>();
        self.add(Same, &tail_a[..shared]);
        self.add(Removed, &tail_a[shared..]);
        self.add(Added, &tail_b[shared..]);
    }

    fn change(&mut self, heard: &str, typed: &str) {
        if heard == typed {
            self.add(MarkKind::Same, typed);
        } else {
            self.add(MarkKind::Removed, heard);
            self.add(MarkKind::Added, typed);
        }
    }
}
