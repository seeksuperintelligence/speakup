//! Search that does not care about case, accents or the kind of apostrophe.

use objc2_foundation::NSString;
use objc2::{msg_send, rc::Retained};
use std::{cell::RefCell, collections::HashMap, ops::Range};

/// Calls `each` with every plain character of `text` and where the character it came from starts.
fn plain(text: &str, mut each: impl FnMut(usize, char)) {
    for (at, c) in text.char_indices() {
        if c.is_ascii() {
            each(at, c.to_ascii_lowercase());
        } else {
            decomposed(c, |part| each(at, part));
        }
    }
}

/// "É" gives "e", "ß" gives "ss", a lone accent gives nothing.
fn decomposed(c: char, each: impl FnMut(char)) {
    thread_local! {
        // macOS knows how characters come apart. Each one is asked for once.
        static KNOWN: RefCell<HashMap<char, Box<str>>> = RefCell::default();
    }
    KNOWN.with_borrow_mut(|known| {
        known
            .entry(c)
            .or_insert_with(|| {
                let simple = match c {
                    '‘' | '’' | 'ʼ' => "'",
                    '“' | '”' => "\"",
                    '–' | '—' => "-",
                    '\u{a0}' | '\u{202f}' => " ",
                    'ß' => "ss",
                    'æ' | 'Æ' => "ae",
                    'œ' | 'Œ' => "oe",
                    'ø' | 'Ø' => "o",
                    'ł' | 'Ł' => "l",
                    'đ' | 'Đ' => "d",
                    'ı' => "i",
                    _ => {
                        let whole = NSString::from_str(c.encode_utf8(&mut [0; 4]));
                        // SAFETY: a method of NSString without arguments that returns another string.
                        let parts: Retained<NSString> = unsafe { msg_send![&*whole, decomposedStringWithCanonicalMapping] };
                        let parts = parts.to_string();
                        return parts.chars().filter(|c| !is_accent(*c)).flat_map(char::to_lowercase).filter(|c| !is_accent(*c)).collect();
                    }
                };
                simple.into()
            })
            .chars()
            .for_each(each);
    });
}

fn is_accent(c: char) -> bool {
    matches!(c, '\u{300}'..='\u{36f}' | '\u{1ab0}'..='\u{1aff}' | '\u{1dc0}'..='\u{1dff}' | '\u{20d0}'..='\u{20ff}' | '\u{fe20}'..='\u{fe2f}')
}

/// The text as it is searched: lower case, without accents.
pub fn fold(text: &str) -> Box<str> {
    let mut out = String::with_capacity(text.len());
    plain(text, |_, c| out.push(c));
    out.into()
}

/// What is looked for: every word has to be somewhere in the text.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Query(Vec<Box<str>>);

impl Query {
    pub fn new(typed: &str) -> Self {
        Self(fold(typed).split_whitespace().map(Into::into).collect())
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// `folded` comes from `fold`.
    pub fn matches(&self, folded: &str) -> bool {
        self.0.iter().all(|word| folded.contains(&**word))
    }

    /// Where the words are in `text`, in order and without overlaps.
    pub fn hits(&self, text: &str) -> Vec<Range<usize>> {
        if self.is_empty() {
            return Vec::new();
        }
        let (mut folded, mut from) = (String::with_capacity(text.len()), Vec::with_capacity(text.len() + 1));
        plain(text, |at, c| {
            folded.push(c);
            from.resize(folded.len(), at);
        });
        from.push(text.len());
        let mut hits: Vec<Range<usize>> = self
            .0
            .iter()
            .flat_map(|word| folded.match_indices(&**word).map(|(ix, found)| (ix, ix + found.len())))
            .map(|(start, end)| {
                // A match that ends inside a character that became two, such as "ß", covers all of it.
                let (start, last) = (from[start], from[end - 1]);
                let end = from[end..].iter().copied().find(|at| *at > last).unwrap_or(text.len());
                start..end
            })
            .collect();
        hits.sort_by_key(|hit| (hit.start, hit.end));
        let mut merged: Vec<Range<usize>> = Vec::with_capacity(hits.len());
        for hit in hits {
            match merged.last_mut() {
                Some(last) if hit.start <= last.end => last.end = last.end.max(hit.end),
                _ => merged.push(hit),
            }
        }
        merged
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hits<'a>(text: &'a str, typed: &str) -> Vec<&'a str> {
        Query::new(typed).hits(text).into_iter().map(|range| &text[range]).collect()
    }

    #[test]
    fn case_accents_and_quotes_do_not_matter() {
        assert_eq!(hits("Café au lait, CAFE", "cafe"), ["Café", "CAFE"]);
        assert_eq!(hits("Cafe au lait", "Café"), ["Cafe"]);
        assert_eq!(hits("today’s lecture", "today's"), ["today’s"]);
        assert_eq!(hits("Die Straße", "strasse"), ["Straße"]);
        assert_eq!(hits("Smørrebrød in Łódź", "lodz brod"), ["brød", "Łódź"]);
        // An accent that is a character of its own belongs to the letter before it.
        assert_eq!(hits("cafe\u{301} noir", "cafe"), ["cafe\u{301}"]);
        assert_eq!(hits("İstanbul", "istanbul"), ["İstanbul"]);
    }

    #[test]
    fn every_word_has_to_match() {
        let text = fold("Rename the app to SpeakUp, then build it again.");
        assert!(Query::new("build SPEAKUP").matches(&text));
        assert!(!Query::new("build swift").matches(&text));
        assert!(Query::new("   ").is_empty());
    }

    #[test]
    fn hits_that_touch_become_one() {
        assert_eq!(hits("banana", "ana nan"), ["anan"]);
        assert_eq!(hits("日本語のテスト 🎉 ok", "本語 🎉"), ["本語", "🎉"]);
    }

    #[test]
    fn five_thousand_are_found_in_no_time() {
        let texts: Vec<_> = (0..5000).map(|ix| fold(&format!("For the régression question number {ix}, the cubic model will always have a slightly lower training error than the linear one, even when the true line is straight."))).collect();
        let started = std::time::Instant::now();
        let found = texts.iter().filter(|text| Query::new("linear 4999").matches(text)).count();
        println!("searched 5000 in {:?}", started.elapsed());
        assert_eq!(found, 1);
    }
}
