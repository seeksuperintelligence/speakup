//! From what the device gives to 16 kHz mono in even pieces.

use crate::mix::Mixer;
use crate::recording::{Block, nanos};
use crate::resample::{RATE, Resampler};

/// 20 ms.
pub const PIECE: usize = RATE as usize / 50;

/// Rates that exist. A measured rate is only believed when it is one of these.
const KNOWN_RATES: [f64; 12] =
    [8_000.0, 11_025.0, 12_000.0, 16_000.0, 22_050.0, 24_000.0, 32_000.0, 44_100.0, 48_000.0, 88_200.0, 96_000.0, 192_000.0];

pub struct Converter<A> {
    rate: f64,
    /// What the device last said. A measured rate stays until the device says something new.
    said: f64,
    mixer: Mixer,
    resampler: Resampler,
    clock: Clock,
    mono: Vec<f32>,
    ready: Vec<f32>,
    on_audio: A,
}

impl<A: FnMut(&[f32])> Converter<A> {
    pub fn new(rate: f64, on_audio: A) -> Self {
        Self {
            rate,
            said: rate,
            mixer: Mixer::new(1, rate),
            resampler: Resampler::new(rate),
            clock: Clock::default(),
            mono: Vec::new(),
            ready: Vec::new(),
            on_audio,
        }
    }

    /// The device says it runs at this rate now.
    pub fn set_rate(&mut self, rate: f64) {
        if (rate - self.said).abs() > 0.5 {
            self.said = rate;
            self.use_rate(rate);
        }
    }

    fn use_rate(&mut self, rate: f64) {
        if (rate - self.rate).abs() <= 0.5 {
            return;
        }
        log::info!("the microphone went from {} to {rate} samples a second", self.rate);
        // What the old filter still holds was recorded at the old rate.
        self.resampler.finish(&mut self.ready);
        self.rate = rate;
        self.resampler = Resampler::new(rate);
        self.mixer = Mixer::new(self.mixer.channels(), rate);
        self.clock = Clock::default();
    }

    pub fn push(&mut self, block: &Block, interleaved: &[f32]) {
        if block.channels != self.mixer.channels() {
            self.mixer = Mixer::new(block.channels, self.rate);
        }
        if let Some(rate) = self.clock.measure(block, self.rate) {
            log::warn!("the microphone says {} samples a second but gives {rate}", self.rate);
            self.use_rate(rate);
        }
        self.mono.clear();
        self.mixer.push(interleaved, &mut self.mono);
        self.resampler.push(&self.mono, &mut self.ready);
        self.hand_over(PIECE);
    }

    /// Nothing more comes: the rest, in a shorter last piece.
    pub fn finish(&mut self) {
        self.resampler.finish(&mut self.ready);
        self.hand_over(PIECE);
        self.hand_over(1);
    }

    fn hand_over(&mut self, at_least: usize) {
        let mut done = 0;
        while self.ready.len() - done >= at_least {
            let end = (done + PIECE).min(self.ready.len());
            (self.on_audio)(&self.ready[done..end]);
            done = end;
        }
        self.ready.drain(..done);
    }

    /// How long this many frames of the device last.
    pub fn nanos(&self, frames: usize) -> u64 {
        (frames as f64 / self.rate * 1e9) as u64
    }
}

/// Checks the rate against the clock of the Mac. Some headsets say 48 kHz and give 24 kHz after they switched, and
/// then everybody sounds like a cartoon. Two seconds in a row have to agree before it is believed.
#[derive(Default)]
struct Clock {
    /// Time in nanoseconds and sample number where this second began.
    began: Option<(u64, f64)>,
    last: f64,
    suspect: Option<f64>,
}

impl Clock {
    /// The real rate, if it is certain that `rate` is wrong.
    fn measure(&mut self, block: &Block, rate: f64) -> Option<f64> {
        if block.host_time == 0 {
            return None;
        }
        let now = nanos(block.host_time);
        self.measure_at(now, block.sample_time, rate)
    }

    fn measure_at(&mut self, now: u64, sample: f64, rate: f64) -> Option<f64> {
        let Some((time, first)) = self.began.filter(|(time, _)| now > *time && sample > self.last) else {
            (self.began, self.last) = (Some((now, sample)), sample);
            return None;
        };
        self.last = sample;
        let seconds = (now - time) as f64 / 1e9;
        if seconds < 1.0 {
            return None;
        }
        self.began = Some((now, sample));
        let measured = (sample - first) / seconds;
        let near = |a: f64, b: f64| (a / b - 1.0).abs() < 0.01;
        let real = KNOWN_RATES.into_iter().find(|known| near(measured, *known) && !near(rate, *known));
        let sure = real.filter(|_| real == self.suspect);
        self.suspect = real;
        sure
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn block(frames: usize, channels: usize) -> Block {
        Block { frames, channels, host_time: 0, sample_time: 0.0 }
    }

    fn tone(rate: f64, seconds: f64) -> Vec<f32> {
        (0..(rate * seconds) as usize).map(|i| ((i as f64 / rate * 440.0 * std::f64::consts::TAU).sin() * 0.5) as f32).collect()
    }

    fn hertz(samples: &[f32]) -> f32 {
        samples.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count() as f32 * RATE as f32 / samples.len() as f32
    }

    #[test]
    fn pieces_are_even_and_nothing_is_missing_at_the_end() {
        let pieces = RefCell::new(Vec::new());
        let mut converter = Converter::new(48_000.0, |piece: &[f32]| pieces.borrow_mut().push(piece.to_vec()));
        for part in tone(48_000.0, 1.005).chunks(512) {
            converter.push(&block(part.len(), 1), part);
        }
        converter.finish();
        converter.finish();
        let pieces = pieces.borrow();
        let (last, even) = pieces.split_last().unwrap();
        assert!(even.iter().all(|piece| piece.len() == PIECE) && !last.is_empty());
        assert_eq!(pieces.iter().map(Vec::len).sum::<usize>(), 16_080);
    }

    /// What AirPods do: stereo at 48 kHz for a moment, then mono at 24 kHz.
    #[test]
    fn a_new_rate_and_channel_count_in_the_middle_keep_the_voice() {
        let heard = RefCell::new(Vec::new());
        let mut converter = Converter::new(48_000.0, |piece: &[f32]| heard.borrow_mut().extend_from_slice(piece));
        let stereo: Vec<f32> = tone(48_000.0, 1.0).into_iter().flat_map(|s| [s, s]).collect();
        for part in stereo.chunks(1024) {
            converter.push(&block(part.len() / 2, 2), part);
        }
        converter.set_rate(24_000.0);
        for part in tone(24_000.0, 1.0).chunks(480) {
            converter.push(&block(part.len(), 1), part);
        }
        converter.finish();
        let heard = heard.borrow();
        assert_eq!(heard.len(), 32_000);
        assert!((hertz(&heard[..16_000]) - 440.0).abs() < 3.0 && (hertz(&heard[16_000..]) - 440.0).abs() < 3.0);
    }

    fn clock(says: f64, gives: f64, seconds: f64) -> Option<f64> {
        let mut clock = Clock::default();
        (0..(gives * seconds / 480.0) as u64).find_map(|i| {
            let sample = i as f64 * 480.0;
            // Real devices are a little off, and their clock shakes.
            let shake = if i % 2 == 0 { 300_000 } else { 0 };
            clock.measure_at((sample / gives * 1.0002 * 1e9) as u64 + shake + 5, sample, says)
        })
    }

    #[test]
    fn a_headset_that_lies_about_its_rate_is_found_out() {
        assert_eq!(clock(48_000.0, 24_000.0, 3.0), Some(24_000.0));
        assert_eq!(clock(44_100.0, 16_000.0, 3.0), Some(16_000.0));
        assert_eq!(clock(48_000.0, 24_000.0, 1.5), None, "one second is not enough");
        for rate in KNOWN_RATES {
            assert_eq!(clock(rate, rate, 10.0), None, "{rate}");
        }
        assert_eq!(clock(48_000.0, 40_000.0, 10.0), None, "a rate that does not exist");
    }
}
