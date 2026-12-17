//! How the first word fits to what already stands before the cursor.

use crate::cleaner::{key, split};

/// Where the dictation starts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Start {
    /// The cursor touches a letter, so a space belongs first.
    pub space: bool,
    /// The sentence goes on, so the first word needs no capital.
    pub mid_sentence: bool,
}

/// Scripts that write without spaces between the words.
pub fn is_dense(c: char) -> bool {
    matches!(c as u32, 0x0E00..=0x0EFF | 0x1000..=0x109F | 0x1780..=0x17FF | 0x2E80..=0xA4CF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF | 0x20000..=0x3FFFF)
}

impl Start {
    /// From the character before the cursor, `None` at the beginning of the text.
    pub fn after(previous: Option<char>) -> Start {
        let Some(c) = previous else { return Start::default() };
        let closes = matches!(c, '.' | '!' | '?' | '…' | ':' | ';' | ',' | ')' | ']' | '}' | '"' | '”' | '’' | '%');
        Start {
            space: (c.is_alphanumeric() || closes) && !is_dense(c),
            mid_sentence: c.is_alphanumeric() && !is_dense(c) || matches!(c, ',' | ';' | ')' | '%'),
        }
    }

    /// `text` begins with a complete word.
    pub fn fit(self, text: &str) -> String {
        let len = text.find(char::is_whitespace).unwrap_or(text.len());
        let (word, rest) = text.split_at(len);
        let space = if self.space && starts_word(word) { " " } else { "" };
        let word = if self.mid_sentence { lower(word) } else { word.to_string() };
        format!("{space}{word}{rest}")
    }
}

/// A finished text, ready to stand behind `previous`.
pub fn join(previous: Option<char>, text: &str) -> String {
    Start::after(previous).fit(text.trim_start())
}

/// No space belongs before a comma or before Chinese.
fn starts_word(word: &str) -> bool {
    word.chars().next().is_some_and(|c| !is_dense(c) && !matches!(c, ',' | '.' | '!' | '?' | ';' | ':' | ')' | ']' | '}' | '%' | '…'))
}

/// The first word without its capital, unless the capital belongs to the word: I, NASA, iPhone, Monday.
fn lower(word: &str) -> String {
    let (lead, core, tail) = split(word);
    let k = key(core);
    let own = core.chars().skip(1).any(|c| c.is_uppercase() || c.is_ascii_digit())
        || k == "i"
        || k.starts_with("i'")
        || matches!(
            k.trim_end_matches("'s"),
            "monday" | "tuesday" | "wednesday" | "thursday" | "friday" | "saturday" | "sunday" | "january" | "february"
                | "april" | "june" | "july" | "august" | "september" | "october" | "november" | "december" | "english"
        );
    if own {
        return word.to_string();
    }
    let mut chars = core.chars();
    let first: String = chars.next().into_iter().flat_map(char::to_lowercase).collect();
    format!("{lead}{first}{}{tail}", chars.as_str())
}
