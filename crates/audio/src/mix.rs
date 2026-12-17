//! Several channels to one, without the silent ones.

/// A channel this much weaker than the loudest one (20 dB) counts as silent.
const ACTIVE: f32 = 0.01;
/// How fast a channel comes in or goes out, so that nothing clicks.
const GLIDE_SECONDS: f32 = 0.01;
/// How long a channel is remembered as loud, so that short pauses change nothing.
const MEMORY_SECONDS: f32 = 0.4;

/// Averages the channels that carry sound. A plain average would halve the voice of a microphone on one side of a
/// stereo input, and would add the noise of every unused one.
pub struct Mixer {
    channels: Vec<Channel>,
    glide: f32,
    rate: f32,
}

#[derive(Clone, Default)]
struct Channel {
    energy: f32,
    weight: f32,
    target: f32,
}

impl Mixer {
    pub fn new(channels: usize, rate: f64) -> Self {
        let rate = rate as f32;
        Self { channels: vec![Channel::default(); channels.max(1)], glide: 1.0 - (-1.0 / (GLIDE_SECONDS * rate)).exp(), rate }
    }

    pub fn channels(&self) -> usize {
        self.channels.len()
    }

    /// Adds the mono mix of `interleaved` to `out`. Broken samples (NaN, infinite) become silence.
    pub fn push(&mut self, interleaved: &[f32], out: &mut Vec<f32>) {
        let count = self.channels.len();
        if count == 1 {
            out.extend(interleaved.iter().map(|s| sound(*s)));
            return;
        }
        let frames = interleaved.len() / count;
        if frames == 0 {
            return;
        }
        let keep = (-(frames as f32) / (MEMORY_SECONDS * self.rate)).exp();
        for (index, channel) in self.channels.iter_mut().enumerate() {
            let samples = interleaved.iter().skip(index).step_by(count);
            let now = samples.map(|s| sound(*s).powi(2)).sum::<f32>() / frames as f32;
            // Up at once, down slowly: the first word must not fade in.
            channel.energy = now.max(channel.energy * keep);
        }
        let loudest = self.channels.iter().fold(0.0f32, |max, c| max.max(c.energy));
        let fresh = self.channels.iter().all(|c| c.weight == 0.0);
        for channel in &mut self.channels {
            channel.target = if channel.energy >= loudest * ACTIVE { 1.0 } else { 0.0 };
            if fresh {
                channel.weight = channel.target;
            }
        }
        out.extend(interleaved.chunks_exact(count).map(|frame| {
            let (mut sum, mut weights) = (0.0, 0.0);
            for (sample, channel) in frame.iter().zip(&mut self.channels) {
                channel.weight += (channel.target - channel.weight) * self.glide;
                sum += sound(*sample) * channel.weight;
                weights += channel.weight;
            }
            sum / weights.max(1e-3)
        }));
    }
}

fn sound(sample: f32) -> f32 {
    if sample.is_finite() { sample } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn voice(i: usize) -> f32 {
        (i as f32 * 0.05).sin() * 0.3
    }

    fn mix(channels: usize, frames: usize, sample: impl Fn(usize, usize) -> f32) -> Vec<f32> {
        let input: Vec<f32> = (0..frames * channels).map(|i| sample(i / channels, i % channels)).collect();
        let mut mixer = Mixer::new(channels, 48_000.0);
        let mut out = Vec::new();
        for piece in input.chunks(512 * channels) {
            mixer.push(piece, &mut out);
        }
        assert_eq!(out.len(), frames);
        out
    }

    fn far_off(out: &[f32], want: impl Fn(usize) -> f32) -> f32 {
        out.iter().enumerate().map(|(i, s)| (s - want(i)).abs()).fold(0.0, f32::max)
    }

    #[test]
    fn one_channel_passes_untouched() {
        assert_eq!(mix(1, 1000, |i, _| voice(i)), (0..1000).map(voice).collect::<Vec<_>>());
    }

    #[test]
    fn silent_channels_take_nothing_away() {
        for channels in [2, 4, 18] {
            let out = mix(channels, 9600, |i, c| if c == channels - 1 { voice(i) } else { 0.0 });
            assert!(far_off(&out, voice) < 1e-5, "{channels} channels");
        }
        let hiss = mix(2, 9600, |i, c| if c == 0 { voice(i) } else { 0.001 * (i % 3) as f32 });
        assert!(far_off(&hiss, voice) < 1e-3, "hiss on the other side stays out");
    }

    #[test]
    fn the_same_voice_on_both_sides_keeps_its_level() {
        assert!(far_off(&mix(2, 9600, |i, _| voice(i)), voice) < 1e-5);
    }

    #[test]
    fn a_channel_that_joins_later_does_not_click() {
        let out = mix(2, 48_000, |i, c| if c == 0 || i >= 512 * 40 { voice(i) } else { 0.0 });
        assert!(out.windows(2).all(|w| (w[1] - w[0]).abs() < 0.02));
    }

    #[test]
    fn broken_samples_become_silence() {
        assert!(mix(2, 480, |i, c| if i == 100 && c == 0 { f32::NAN } else { voice(i) }).iter().all(|s| s.is_finite()));
        assert!(mix(1, 480, |i, _| if i == 100 { f32::INFINITY } else { 0.0 }).iter().all(|s| s.is_finite()));
    }
}
