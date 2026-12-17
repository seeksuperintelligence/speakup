//! "Said this, write that", on text that is still growing. A possible beginning of a phrase waits until
//! it is clear whether the rest follows.

use crate::opening::is_dense;
use speakup_core::Replacement;

pub struct Replacer {
    /// What to look for, as lower case characters, longest first.
    rules: Vec<(Vec<char>, String)>,
    pub waiting: String,
    previous: Option<char>,
}

enum Found {
    Yes(usize),
    No,
    Maybe,
}

fn fold(c: char) -> char {
    match c {
        '’' => '\'',
        '-' => ' ',
        c if c.is_whitespace() => ' ',
        c => c.to_lowercase().next().unwrap_or(c),
    }
}

/// Does a word go on between these two characters? Scripts without spaces have no such thing.
fn joined(a: char, b: char) -> bool {
    a.is_alphanumeric() && b.is_alphanumeric() && !is_dense(a) && !is_dense(b)
}

impl Replacer {
    pub fn new(rules: Vec<Replacement>) -> Self {
        let mut rules: Vec<(Vec<char>, String)> = rules
            .into_iter()
            .map(|r| (r.said.split_whitespace().collect::<Vec<_>>().join(" ").chars().map(fold).collect(), r.write))
            .filter(|(said, write): &(Vec<char>, String)| !said.is_empty() && !write.is_empty())
            .collect();
        rules.sort_by_key(|(said, _)| std::cmp::Reverse(said.len()));
        Replacer { rules, waiting: String::new(), previous: None }
    }

    pub fn push(&mut self, new: &str, done: bool, out: &mut String) {
        if self.rules.is_empty() {
            out.push_str(new);
            return;
        }
        self.waiting.push_str(new);
        let text = std::mem::take(&mut self.waiting);
        let mut at = 0;
        'text: while let Some(c) = text[at..].chars().next() {
            let mut found = None;
            if !self.previous.is_some_and(|p| joined(p, c)) {
                for (said, write) in &self.rules {
                    match look(said, &text[at..], done) {
                        Found::Yes(len) => {
                            found = Some((len, write));
                            break;
                        }
                        Found::Maybe => break 'text,
                        Found::No => {}
                    }
                }
            }
            let len = match found {
                Some((len, write)) => {
                    out.push_str(write);
                    len
                }
                None => {
                    out.push(c);
                    c.len_utf8()
                }
            };
            at += len;
            self.previous = text[..at].chars().next_back();
        }
        self.waiting = text[at..].to_string();
    }
}

fn look(said: &[char], text: &str, done: bool) -> Found {
    let mut chars = text.char_indices().peekable();
    let ends = if done { Found::No } else { Found::Maybe };
    for &want in said {
        let Some((_, c)) = chars.next() else { return ends };
        if fold(c) != want {
            return Found::No;
        }
    }
    match chars.peek() {
        Some((_, next)) if joined(said[said.len() - 1], *next) => Found::No,
        Some((at, _)) => Found::Yes(*at),
        None if done || is_dense(said[said.len() - 1]) => Found::Yes(text.len()),
        None => Found::Maybe,
    }
}
