//! From samples to the height of a meter.

/// Quieter than this is an empty room.
const FLOOR_DB: f32 = -55.0;
/// Louder than this is as loud as anybody talks.
const CEILING_DB: f32 = -12.0;

/// 0 to 1 for a meter, from a piece of sound. Speech at a normal distance reaches about 0.6 to 0.9, silence is 0.
pub fn loudness(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let count = samples.len() as f32;
    let (sum, squares) = samples.iter().fold((0.0f32, 0.0f32), |(sum, squares), s| (sum + s, squares + s * s));
    from_power(squares / count - (sum / count).powi(2))
}

/// The same from the mean square around the mean. A constant offset, which cheap inputs have, is not sound.
pub fn from_power(power: f32) -> f32 {
    if !power.is_finite() || power <= 0.0 {
        return 0.0;
    }
    let t = ((10.0 * power.log10() - FLOOR_DB) / (CEILING_DB - FLOOR_DB)).clamp(0.0, 1.0);
    // Soft at both ends: room noise stays near 0, and loud speech does not stick to the top.
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(db: f32) -> Vec<f32> {
        let peak = 10f32.powf(db / 20.0) * 2f32.sqrt();
        (0..320).map(|i| (i as f32 / 320.0 * 5.0 * std::f32::consts::TAU).sin() * peak).collect()
    }

    #[test]
    fn numbers_for_silence_rooms_and_voices() {
        assert_eq!(loudness(&[]), 0.0);
        assert_eq!(loudness(&[0.0; 320]), 0.0);
        assert_eq!(loudness(&tone(-60.0)), 0.0);
        assert!(loudness(&tone(-50.0)) < 0.05, "an empty room");
        let voice = [-32.0, -28.0, -24.0, -20.0].map(|db| loudness(&tone(db)));
        assert!(voice.iter().all(|v| (0.54..0.92).contains(v)), "{voice:?}");
        assert!((loudness(&tone(-33.5)) - 0.5).abs() < 0.01, "the middle");
        assert!(loudness(&tone(-12.0)) > 0.999);
        assert!(loudness(&tone(-1.0)) <= 1.0);
    }

    #[test]
    fn it_only_ever_rises_with_the_sound_and_never_jumps() {
        let levels: Vec<f32> = (-70..=0).map(|db| loudness(&tone(db as f32))).collect();
        assert!(levels.windows(2).all(|w| w[1] >= w[0] && w[1] - w[0] < 0.04));
    }

    #[test]
    fn an_offset_or_a_broken_sample_is_not_sound() {
        assert_eq!(loudness(&[0.25; 320]), 0.0);
        assert_eq!(loudness(&[f32::NAN; 320]), 0.0);
        assert_eq!(loudness(&[f32::INFINITY; 320]), 0.0);
    }
}
