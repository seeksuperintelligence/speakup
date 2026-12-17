//! Whole words out of sub-word pieces. A streaming model commits "Americ" and then "ans": anything
//! that looks at words (removing "um", typing word by word) must wait until the word is over.

#[derive(Debug, Clone, Default)]
pub struct WordGate {
    held: String,
    since_ms: u64,
}

impl WordGate {
    /// Adds a piece at this point of the audio and returns the words that are complete.
    pub fn push(&mut self, piece: &str, audio_ms: u64) -> String {
        self.held.push_str(piece);
        self.since_ms = audio_ms;
        // the last word starts at the last space that has something after it
        let cut = self.held.trim_end().rfind(char::is_whitespace).unwrap_or(0);
        let rest = self.held.split_off(cut);
        std::mem::replace(&mut self.held, rest)
    }

    /// Nothing new for `quiet_ms` of audio means the last word is over.
    pub fn tick(&mut self, audio_ms: u64, quiet_ms: u64) -> String {
        if !self.held.is_empty() && audio_ms >= self.since_ms + quiet_ms {
            std::mem::take(&mut self.held)
        } else {
            String::new()
        }
    }

    pub fn flush(&mut self) -> String {
        std::mem::take(&mut self.held)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_become_words() {
        let mut g = WordGate::default();
        assert_eq!(g.push("And", 100), "");
        assert_eq!(g.push(" so", 200), "And");
        assert_eq!(g.push(" Americ", 300), " so");
        assert_eq!(g.push("ans", 400), "");
        assert_eq!(g.tick(600, 320), "");
        assert_eq!(g.tick(720, 320), " Americans");
        assert_eq!(g.push(",", 1500), "");
        assert_eq!(g.push(" ask not", 1600), ", ask");
        assert_eq!(g.flush(), " not");
    }
}
