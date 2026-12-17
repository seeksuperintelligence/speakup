//! Decides which words of a repeated decode are safe to hand out for good.
//!
//! A model that cannot stream is run over the open segment again and again. Two passes that agree
//! on a word, with at least `hold` newer words after it, are good enough to commit it. Committed
//! words are never taken back, because they may already be typed into somebody else's window.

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
    /// What each recent pass said after the committed words, newest last.
    history: Vec<Vec<String>>,
}

impl Agreement {
    pub fn new(need: usize, hold: usize) -> Self {
        Agreement { need: need.max(1), hold, committed: vec![], history: vec![] }
    }

    pub fn committed(&self) -> &[String] {
        &self.committed
    }

    /// Words seen in the last pass that are not certain yet.
    pub fn tentative(&self) -> &[String] {
        self.history.last().map_or(&[], |v| v)
    }

    /// Takes one pass over the whole open segment; returns the words that became certain.
    pub fn update(&mut self, text: &str) -> Vec<String> {
        let words: Vec<String> = text.split_whitespace().map(String::from).collect();
        let rest = words[continues_at(&self.committed, &words)..].to_vec();
        self.history.push(rest);
        if self.history.len() < self.need {
            return vec![];
        }
        let recent = &self.history[self.history.len() - self.need..];
        let newest = recent.last().unwrap();
        let mut n = newest.len().saturating_sub(self.hold);
        for old in &recent[..recent.len() - 1] {
            n = n.min(old.iter().zip(newest).take_while(|(a, b)| key(a) == key(b)).count());
        }
        let sure: Vec<String> = newest[..n].to_vec();
        if n > 0 {
            for h in &mut self.history {
                h.drain(..n.min(h.len()));
            }
            self.committed.extend(sure.iter().cloned());
        }
        let keep = self.need.max(2);
        if self.history.len() > keep {
            self.history.drain(..self.history.len() - keep);
        }
        sure
    }

    /// The segment is over: everything in this last pass counts. Starts a new segment.
    pub fn finish(&mut self, text: &str) -> Vec<String> {
        let words: Vec<String> = text.split_whitespace().map(String::from).collect();
        let rest = words[continues_at(&self.committed, &words)..].to_vec();
        self.committed.clear();
        self.history.clear();
        rest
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

    #[test]
    fn commits_what_two_passes_agree_on_but_holds_the_newest_word() {
        let mut a = Agreement::new(2, 1);
        assert!(a.update("Hello what are").is_empty());
        assert_eq!(a.update("Hello, what are you"), ["Hello,", "what", "are"]);
        assert_eq!(a.tentative(), ["you"]);
        assert_eq!(a.update("Hello, what are you doing?"), ["you"]);
        assert_eq!(a.finish("Hello, what are you doing? Are you fine?"), ["doing?", "Are", "you", "fine?"]);
        assert!(a.committed().is_empty());
    }

    #[test]
    fn disagreement_waits() {
        let mut a = Agreement::new(2, 0);
        a.update("I scream");
        assert_eq!(a.update("Ice cream"), Vec::<String>::new());
        assert_eq!(a.update("Ice cream please"), ["Ice", "cream"]);
    }

    #[test]
    fn a_committed_word_that_changes_later_is_not_repeated() {
        let mut a = Agreement::new(2, 0);
        a.update("we met Shivan");
        assert_eq!(a.update("we met Shivan"), ["we", "met", "Shivan"]);
        // the next pass spells it differently and as two words
        assert_eq!(a.finish("We met Shiv on Monday morning"), ["on", "Monday", "morning"]);
        a.update("so so good");
        assert_eq!(a.update("so so good"), ["so", "so", "good"]);
        assert_eq!(a.finish("so good to see you"), ["to", "see", "you"]);
    }

    #[test]
    fn repeated_words_stay_in_step() {
        let mut a = Agreement::new(2, 0);
        a.update("no no no");
        assert_eq!(a.update("no no no"), ["no", "no", "no"]);
        assert_eq!(a.finish("no no no no stop"), ["no", "stop"]);
    }
}
