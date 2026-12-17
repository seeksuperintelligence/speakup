//! Decides which words of a repeated decode are safe to hand out for good.
//!
//! A model that cannot stream is run over the open segment again and again. Two passes that agree
//! on a word, with at least `hold` newer words after it, are good enough to commit it. Committed
//! words are never taken back, because they may already be typed into somebody else's window.

/// What one pass made certain.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sure {
    /// Closing marks for the last word handed out before ("," or "."), now that more is known.
    pub mark: String,
    /// New words. The closing mark of the very last one is kept back until the next pass.
    pub words: Vec<String>,
}

impl Sure {
    /// The text to append; `first` when nothing was written before.
    pub fn text(&self, first: bool) -> String {
        let mut s = self.mark.clone();
        for w in &self.words {
            if !(first && s.is_empty()) {
                s.push(' ');
            }
            s.push_str(w);
        }
        s
    }
}

/// Splits closing punctuation off a word: "fine?" is "fine" and "?".
fn split_mark(word: &str) -> (&str, &str) {
    let body = word.trim_end_matches(['.', ',', '?', '!', ';', ':', '\u{2026}']);
    if body.is_empty() { (word, "") } else { word.split_at(body.len()) }
}

/// A word as compared between passes: no case, no punctuation.
pub fn key(word: &str) -> String {
    word.chars().filter(|c| c.is_alphanumeric() || *c == '\'').flat_map(|c| c.to_lowercase()).collect()
}

#[derive(Debug, Clone)]
pub struct Agreement {
    /// Passes in a row that must agree.
    need: usize,
    /// Newest words that are never committed before the segment is over.
    hold: usize,
    committed: Vec<String>,
    /// The last word handed out still lacks its closing mark.
    owes_mark: bool,
    /// What each recent pass said after the committed words, newest last.
    history: Vec<Vec<String>>,
}

impl Agreement {
    pub fn new(need: usize, hold: usize) -> Self {
        Agreement { need: need.max(1), hold, committed: vec![], owes_mark: false, history: vec![] }
    }

    pub fn committed(&self) -> &[String] {
        &self.committed
    }

    /// Words seen in the last pass that are not certain yet.
    pub fn tentative(&self) -> &[String] {
        self.history.last().map_or(&[], |v| v)
    }

    /// Takes one pass over the whole open segment. `paused` means the speaker is quiet, so every
    /// word of this pass was heard to its end and counts at once.
    pub fn update(&mut self, text: &str, paused: bool) -> Sure {
        let words: Vec<String> = text.split_whitespace().map(String::from).collect();
        let at = continues_at(&self.committed, &words);
        self.history.push(words[at..].to_vec());
        let newest = self.history.last().unwrap();
        let mut n = newest.len();
        if !paused {
            if self.history.len() < self.need {
                return Sure::default();
            }
            n = n.saturating_sub(self.hold);
            for old in self.history.iter().rev().skip(1).take(self.need - 1) {
                n = n.min(old.iter().zip(newest).take_while(|(a, b)| key(a) == key(b)).count());
            }
        }
        if n == 0 {
            self.trim();
            return Sure::default();
        }
        let mut sure = Sure { mark: self.mark(&words, at), words: newest[..n].to_vec() };
        for h in &mut self.history {
            h.drain(..n.min(h.len()));
        }
        self.committed.extend(sure.words.iter().cloned());
        let last = sure.words.last_mut().unwrap();
        let (body, mark) = split_mark(last);
        self.owes_mark = !mark.is_empty() || self.history.last().is_none_or(|h| h.is_empty());
        *last = body.to_string();
        self.trim();
        sure
    }

    /// The segment is over: everything in this last pass counts. Starts a new segment.
    pub fn finish(&mut self, text: &str) -> Sure {
        let words: Vec<String> = text.split_whitespace().map(String::from).collect();
        let at = continues_at(&self.committed, &words);
        let sure = Sure { mark: self.mark(&words, at), words: words[at..].to_vec() };
        self.committed.clear();
        self.history.clear();
        self.owes_mark = false;
        sure
    }

    /// The closing mark the newest pass puts behind the last word handed out.
    fn mark(&self, words: &[String], at: usize) -> String {
        match (self.owes_mark && at > 0).then(|| &words[at - 1]) {
            Some(w) => split_mark(w).1.to_string(),
            None => String::new(),
        }
    }

    fn trim(&mut self) {
        let keep = self.need.max(2);
        if self.history.len() > keep {
            self.history.drain(..self.history.len() - keep);
        }
    }
}

/// Where `words` goes on after what was already committed. The new pass may spell a committed word
/// differently, split it or drop it, so this finds the cut with the fewest differences.
pub(crate) fn continues_at(committed: &[String], words: &[String]) -> usize {
    if committed.is_empty() {
        return 0;
    }
    let a: Vec<String> = committed.iter().map(|w| key(w)).collect();
    let b: Vec<String> = words.iter().map(|w| key(w)).collect();
    if b.len() >= a.len() && a[..] == b[..a.len()] {
        return a.len();
    }
    // edit distance from all of `a` to every prefix of `b`
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut diag = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let best = (diag + usize::from(x != y)).min(row[j + 1] + 1).min(row[j] + 1);
            diag = row[j + 1];
            row[j + 1] = best;
        }
    }
    let last = a.last().unwrap();
    (0..=b.len())
        .min_by_key(|&j| {
            let ends_alike = j > 0 && b[j - 1] == *last;
            (row[j], !ends_alike, j.abs_diff(a.len()))
        })
        .unwrap_or(words.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Plays passes through and returns everything written, checking that it only grows.
    fn write(a: &mut Agreement, passes: &[(&str, bool)], last: &str) -> String {
        let mut out = String::new();
        for (p, quiet) in passes {
            let t = a.update(p, *quiet).text(out.is_empty());
            out.push_str(&t);
        }
        let t = a.finish(last).text(out.is_empty());
        out.push_str(&t);
        out
    }

    #[test]
    fn commits_what_two_passes_agree_on_but_holds_the_newest_word() {
        let mut a = Agreement::new(2, 1);
        assert_eq!(a.update("Hello what are", false), Sure::default());
        assert_eq!(a.update("Hello, what are you", false).text(true), "Hello, what are");
        assert_eq!(a.tentative(), ["you"]);
        assert_eq!(a.update("Hello, what are you doing?", false).text(false), " you");
        assert_eq!(a.finish("Hello, what are you doing? Are you fine?").text(false), " doing? Are you fine?");
        assert!(a.committed().is_empty());
    }

    #[test]
    fn a_pause_releases_the_last_word_and_its_mark_follows_later() {
        let mut a = Agreement::new(2, 1);
        a.update("I think so.", false);
        // in the pause the word is out, but not the full stop: the sentence may go on
        assert_eq!(a.update("I think so.", true).text(true), "I think so");
        a.update("I think so, but", false);
        assert_eq!(a.update("I think so, but maybe", false).text(false), ", but");
        assert_eq!(a.finish("I think so, but maybe not.").text(false), " maybe not.");

        let mut b = Agreement::new(2, 1);
        assert_eq!(write(&mut b, &[("Yes.", true), ("Yes.", true)], "Yes."), "Yes.");
        assert_eq!(write(&mut b, &[("Stop", false), ("Stop.", true)], "Stop it now."), "Stop it now.");
        assert_eq!(write(&mut b, &[("Well.", true), ("Well, then", false), ("Well, then we", false)], "Well, then we go."), "Well, then we go.");
    }

    #[test]
    fn disagreement_waits() {
        let mut a = Agreement::new(2, 0);
        a.update("I scream", false);
        assert_eq!(a.update("Ice cream", false), Sure::default());
        assert_eq!(a.update("Ice cream please", false).words, ["Ice", "cream"]);
    }

    #[test]
    fn a_committed_word_that_changes_later_is_not_repeated() {
        let mut a = Agreement::new(2, 0);
        a.update("we met Shivan", false);
        assert_eq!(a.update("we met Shivan", false).words, ["we", "met", "Shivan"]);
        // the next pass spells it differently
        assert_eq!(a.finish("We met Shiv on Monday morning").words, ["on", "Monday", "morning"]);
        a.update("so so good", false);
        assert_eq!(a.update("so so good", false).words, ["so", "so", "good"]);
        assert_eq!(a.finish("so good to see you").words, ["to", "see", "you"]);
    }

    #[test]
    fn repeated_words_stay_in_step() {
        let mut a = Agreement::new(2, 0);
        a.update("no no no", false);
        assert_eq!(a.update("no no no", false).words, ["no", "no", "no"]);
        assert_eq!(a.finish("no no no no stop").words, ["no", "stop"]);
    }
}
