//! Any sample rate to 16 kHz, with a filter that keeps everything speech needs and lets nothing fold back.

pub const RATE: u32 = 16_000;

/// The output filter passes speech up to here untouched. The lower of the two rates sets the scale.
const PASS: f64 = 0.46;
/// From here on everything is gone (80 dB down). Above 0.5 it would fold back into the sound; the little that is
/// left between 0.5 and here lands at the very top, where the speech models hear nothing.
const STOP: f64 = 0.52;
const STOP_DB: f64 = 80.0;

/// A polyphase filter. The ratio is a whole fraction, so it never drifts, however long somebody talks.
pub struct Resampler {
    /// `up` filters of `taps` each, one for every position between two input samples.
    phases: Vec<f32>,
    taps: usize,
    up: u64,
    down: u64,
    /// Input that is still needed. Its first sample is number `first` of the stream, minus the lead-in.
    input: Vec<f32>,
    first: u64,
    fed: u64,
    made: u64,
}

impl Resampler {
    pub fn new(rate: f64) -> Self {
        let rate = (rate.round() as u32).clamp(1_000, 1_536_000);
        let divisor = gcd(rate, RATE);
        let (up, down) = (u64::from(RATE / divisor), u64::from(rate / divisor));
        let (phases, taps) = if up == down { (Vec::new(), 0) } else { design(up, rate) };
        // Silence before the first sample, so that the first output already has a full filter.
        let input = vec![0.0; taps / 2];
        Self { phases, taps, up, down, input, first: 0, fed: 0, made: 0 }
    }

    /// Adds everything that is ready to `out`.
    pub fn push(&mut self, samples: &[f32], out: &mut Vec<f32>) {
        self.fed += samples.len() as u64;
        if self.taps == 0 {
            out.extend_from_slice(samples);
            return;
        }
        self.input.extend_from_slice(samples);
        self.run(u64::MAX, out);
    }

    /// The end: what the filter still held back. Together it is exactly as long as the input was.
    pub fn finish(&mut self, out: &mut Vec<f32>) {
        if self.taps == 0 {
            return;
        }
        self.input.resize(self.input.len() + self.taps, 0.0);
        self.run((self.fed * self.up).div_ceil(self.down), out);
    }

    fn run(&mut self, until: u64, out: &mut Vec<f32>) {
        while self.made < until {
            // Output n sits at n * down / up in the input: a whole sample and a phase.
            let position = self.made * self.down;
            let start = (position / self.up - self.first) as usize;
            let phase = (position % self.up) as usize * self.taps;
            let Some(window) = self.input.get(start..start + self.taps) else { break };
            let filter = &self.phases[phase..phase + self.taps];
            out.push(dot(window, filter));
            self.made += 1;
        }
        let used = ((self.made * self.down / self.up - self.first) as usize).min(self.input.len());
        self.input.drain(..used);
        self.first += used as u64;
    }
}

/// In lanes, so that the compiler may use the vector unit.
fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut lanes = [0.0f32; 8];
    let ((a, a_rest), (b, b_rest)) = (a.as_chunks::<8>(), b.as_chunks::<8>());
    let rest: f32 = a_rest.iter().zip(b_rest).map(|(x, y)| x * y).sum();
    for (x, y) in a.iter().zip(b) {
        for i in 0..8 {
            lanes[i] += x[i] * y[i];
        }
    }
    lanes.iter().sum::<f32>() + rest
}

/// A sinc under a Kaiser window, cut into `up` phases. Every phase adds up to 1, so the level stays the same.
fn design(up: u64, rate: u32) -> (Vec<f32>, usize) {
    let rate = f64::from(rate);
    let low = rate.min(f64::from(RATE));
    let (pass, stop) = (PASS * low / rate, STOP * low / rate);
    let cutoff = (pass + stop) / 2.0;
    let taps = ((STOP_DB - 8.0) / (2.285 * std::f64::consts::TAU * (stop - pass))).ceil() as usize;
    let taps = taps.next_multiple_of(8);
    let beta = 0.1102 * (STOP_DB - 8.7);
    let half = taps as f64 / 2.0;
    let mut phases = Vec::with_capacity(taps * up as usize);
    for phase in 0..up {
        let offset = phase as f64 / up as f64;
        let row: Vec<f64> = (0..taps)
            .map(|tap| {
                let x = tap as f64 - half - offset;
                let sinc = if x.abs() < 1e-9 { 1.0 } else { (std::f64::consts::TAU * cutoff * x).sin() / (std::f64::consts::TAU * cutoff * x) };
                let edge = 1.0 - (x / (half + 1.0)).powi(2);
                sinc * bessel(beta * edge.max(0.0).sqrt())
            })
            .collect();
        let sum: f64 = row.iter().sum();
        phases.extend(row.iter().map(|v| (v / sum) as f32));
    }
    (phases, taps)
}

/// The modified Bessel function of order 0, by its series.
fn bessel(x: f64) -> f64 {
    let (mut sum, mut term) = (1.0, 1.0);
    for k in 1..60 {
        term *= (x / (2.0 * f64::from(k))).powi(2);
        sum += term;
        if term < sum * 1e-12 {
            break;
        }
    }
    sum
}

fn gcd(a: u32, b: u32) -> u32 {
    if b == 0 { a } else { gcd(b, a % b) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    const RATES: [u32; 8] = [8_000, 11_025, 16_000, 24_000, 44_100, 48_000, 96_000, 192_000];

    fn sine(hertz: f64, rate: u32, seconds: f64) -> Vec<f32> {
        (0..(f64::from(rate) * seconds) as u64).map(|i| ((TAU * hertz * i as f64 / f64::from(rate)).sin() * 0.5) as f32).collect()
    }

    fn convert(samples: &[f32], rate: u32, piece: usize) -> Vec<f32> {
        let mut resampler = Resampler::new(f64::from(rate));
        let mut out = Vec::new();
        for piece in samples.chunks(piece) {
            resampler.push(piece, &mut out);
        }
        resampler.finish(&mut out);
        out
    }

    fn rms(samples: &[f32]) -> f32 {
        (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
    }

    #[test]
    fn a_sine_comes_out_as_the_same_sine() {
        for rate in RATES {
            for hertz in [100.0, 440.0, 3_000.0] {
                let out = convert(&sine(hertz, rate, 1.0), rate, 512);
                let want = sine(hertz, RATE, 1.0);
                assert_eq!(out.len(), want.len(), "{rate} Hz");
                let worst = out[400..15_600].iter().zip(&want[400..15_600]).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
                assert!(worst < 0.001, "{hertz} Hz at {rate} Hz is off by {worst}");
            }
        }
    }

    #[test]
    fn everything_speech_needs_passes_and_nothing_folds_back() {
        for rate in [24_000, 44_100, 48_000, 96_000] {
            let top = rms(&convert(&sine(7_200.0, rate, 1.0), rate, 480)[400..15_600]);
            assert!((top - 0.3535).abs() < 0.005, "7.2 kHz at {rate} Hz: {top}");
            for hertz in [8_500.0, 10_000.0, 11_500.0] {
                let left = rms(&convert(&sine(hertz, rate, 1.0), rate, 480)[400..15_600]);
                assert!(left < 0.3535 * 2e-4, "{hertz} Hz at {rate} Hz leaves {left}");
            }
        }
    }

    #[test]
    fn sixty_seconds_do_not_drift() {
        for rate in [24_000, 44_100, 48_000] {
            let out = convert(&sine(440.0, rate, 60.0), rate, 470);
            assert_eq!(out.len(), 960_000, "{rate} Hz");
            // The very last second still lies exactly on the sine it should be.
            let want = sine(440.0, RATE, 60.0);
            let worst = out[943_000..959_000].iter().zip(&want[943_000..959_000]).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
            assert!(worst < 0.001, "{rate} Hz is off by {worst} after a minute");
        }
    }

    #[test]
    fn the_size_of_the_pieces_changes_nothing() {
        let sound = sine(300.0, 44_100, 0.7);
        let whole = convert(&sound, 44_100, usize::MAX);
        for piece in [1, 7, 441, 4096] {
            assert_eq!(convert(&sound, 44_100, piece), whole);
        }
    }

    #[test]
    fn it_holds_back_only_a_few_milliseconds() {
        for rate in [24_000, 44_100, 48_000] {
            let mut out = Vec::new();
            Resampler::new(f64::from(rate)).push(&vec![0.1; rate as usize / 10], &mut out);
            assert!(out.len() > 1_600 - 80, "{rate} Hz: {} of 1600", out.len());
        }
    }

    #[test]
    fn strange_rates_and_empty_recordings_are_fine() {
        assert!(convert(&[], 48_000, 1).is_empty());
        assert_eq!(convert(&[0.1; 3], 48_000, 1).len(), 1);
        assert_eq!(convert(&sine(440.0, 47_999, 1.0), 47_999, 512).len(), 16_000);
    }
}
