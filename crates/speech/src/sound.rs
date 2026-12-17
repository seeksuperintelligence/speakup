//! The sound of one dictation. Positions count from its start and stay valid when old sound is let
//! go, so a dictation of hours needs no more memory than one of a few minutes.

#[derive(Debug, Default)]
pub struct Sound {
    pcm: Vec<f32>,
    /// Samples from the start that are gone.
    gone: usize,
    /// Keep this many samples, 0 for all.
    keep: usize,
}

/// Old sound is let go in steps of a minute, because the rest has to be moved each time.
const STEP: usize = 60 * 16_000;

impl Sound {
    pub fn keep_last(samples: usize) -> Self {
        Sound { keep: samples, ..Default::default() }
    }

    pub fn push(&mut self, pcm: &[f32]) {
        if self.keep > 0 && self.pcm.len() >= self.keep + STEP {
            let old = self.pcm.len() - self.keep;
            self.pcm.drain(..old);
            self.gone += old;
        }
        self.pcm.extend_from_slice(pcm);
    }

    /// Everything that was ever pushed.
    pub fn len(&self) -> usize {
        self.gone + self.pcm.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Nothing is gone yet.
    pub fn is_whole(&self) -> bool {
        self.gone == 0
    }

    pub fn part(&self, from: usize, to: usize) -> &[f32] {
        let at = |i: usize| i.saturating_sub(self.gone).min(self.pcm.len());
        &self.pcm[at(from)..at(to)]
    }

    pub fn into_pcm(self) -> Vec<f32> {
        self.pcm
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_stay_when_old_sound_goes() {
        let mut s = Sound::keep_last(STEP);
        for i in 0..5 {
            s.push(&vec![i as f32; STEP]);
        }
        assert_eq!(s.len(), 5 * STEP);
        assert!(!s.is_whole());
        assert_eq!(s.part(4 * STEP, 4 * STEP + 2), [4.0, 4.0]);
        assert_eq!(s.part(3 * STEP, 3 * STEP + 1), [3.0]);
        assert!(s.part(0, 10).is_empty());
        assert!(s.into_pcm().len() <= 2 * STEP);
    }
}
