//! Pure text helpers for typing.

use unicode_normalization::UnicodeNormalization;
use unicode_segmentation::UnicodeSegmentation;

/// Turns text into what may be typed, piece by piece: whole letters, and no line break, tab or control
/// character. A line break would press Return in a chat box and send the message, and a tab would leave
/// the field. Both become one space.
#[derive(Default)]
pub struct Typable {
    /// A line break waits to become a space, if more text comes.
    gap: bool,
    /// The last character was a space, or there was none yet.
    open: bool,
    started: bool,
}

impl Typable {
    pub fn push(&mut self, text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        for c in text.nfc() {
            match c {
                '\n' | '\r' | '\t' | '\u{b}' | '\u{c}' | '\u{85}' | '\u{2028}' | '\u{2029}' => self.gap = true,
                c if c.is_control() => {}
                // To AppKit, U+F700 and up are arrow and function keys. The others are invisible marks.
                '\u{e000}'..='\u{f8ff}' | '\u{feff}' | '\u{200b}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => {}
                ' ' if self.gap => {}
                c => {
                    if self.gap && self.started && !self.open {
                        out.push(' ');
                    }
                    out.push(c);
                    (self.gap, self.started, self.open) = (false, true, c == ' ');
                }
            }
        }
        out
    }
}

/// Splits text into pieces of at most `max` UTF-16 units, never inside a character as people see it.
/// Breaks before a space where it can, so that words stay whole.
pub fn pieces(text: &str, max: usize) -> Vec<&str> {
    let mut all = vec![];
    let (mut start, mut len, mut space) = (0, 0, None);
    for (at, character) in text.grapheme_indices(true) {
        let units = utf16(character);
        while len + units > max && at > start {
            let cut = space.take().filter(|space| *space > start).unwrap_or(at);
            all.push(&text[start..cut]);
            start = cut;
            len = utf16(&text[start..at]);
        }
        if character == " " {
            space = Some(at);
        }
        len += units;
    }
    if start < text.len() {
        all.push(&text[start..]);
    }
    all
}

fn utf16(text: &str) -> usize {
    text.chars().map(char::len_utf16).sum()
}

/// The cursor touches a word or its punctuation, so a space belongs before the next word.
pub fn joins_word(before: &str) -> bool {
    before.chars().next_back().is_some_and(|c| !c.is_whitespace() && !"([{<\"'“‘«/@#$-—_\u{fffc}\u{200b}".contains(c))
}

/// A sentence is under way, so the next word needs no capital.
pub fn mid_sentence(before: &str) -> bool {
    let line = before.trim_end_matches([' ', '\u{a0}']);
    let closed = line.trim_end_matches(['"', '\'', '”', '’', ')', ']']);
    closed.chars().next_back().is_some_and(|c| !matches!(c, '.' | '!' | '?' | '…' | '。' | '\u{fffc}' | '\u{200b}') && !c.is_control() && c != '\u{2028}')
        && !line.ends_with(['\n', '\r'])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(text: &str) -> String {
        Typable::default().push(text)
    }

    #[test]
    fn nothing_that_acts_as_a_key_is_typed() {
        assert_eq!(typed("one\ntwo"), "one two");
        assert_eq!(typed("one \r\n two\t"), "one two");
        assert_eq!(typed("\n\nhi\n"), "hi");
        assert_eq!(typed(" hi"), " hi");
        assert_eq!(typed("a\u{1b}[A\u{7f}b"), "a[Ab");
        assert_eq!(typed("up\u{f700}arrow"), "uparrow");
        assert_eq!(typed("caf\u{65}\u{301}"), "café");
        assert_eq!(typed("two  spaces stay"), "two  spaces stay");
        assert_eq!(typed("👨‍👩‍👧 ok"), "👨‍👩‍👧 ok");
    }

    #[test]
    fn a_line_break_between_two_pieces_is_still_one_space() {
        let mut t = Typable::default();
        assert_eq!([t.push("one\n"), t.push("\n two"), t.push(" "), t.push("\nthree")], ["one", " two", " ", "three"]);
    }

    #[test]
    fn pieces_fit_and_join_back() {
        let text = "The quick brown fox é 👨‍👩‍👧 jumps over 🇮🇳 the lazy dog and averyveryverylongwordthatdoesnotfit ok";
        for max in [1, 2, 5, 8, 16, 20, 64, 1000] {
            let all = pieces(text, max);
            assert_eq!(all.concat(), text);
            assert!(all.iter().all(|p| !p.is_empty() && (utf16(p) <= max || p.graphemes(true).count() == 1)), "{max} {all:?}");
        }
        assert_eq!(pieces("one two three", 8), ["one two", " three"]);
        assert!(pieces("", 20).is_empty());
    }

    #[test]
    fn knows_what_stands_before_the_cursor() {
        for before in ["a", "Hello.", "one,", "(ok)", "é"] {
            assert!(joins_word(before), "{before}");
        }
        for before in ["", "a ", "a\n", "(", "say \"", "/"] {
            assert!(!joins_word(before), "{before}");
        }
        for before in ["I went ", "I went", "one, ", "he said (ok) ", "to:"] {
            assert!(mid_sentence(before), "{before}");
        }
        for before in ["", " ", "Done. ", "Really?", "He said \"yes.\" ", "a line\n", "a line\n  "] {
            assert!(!mid_sentence(before), "{before}");
        }
    }
}
