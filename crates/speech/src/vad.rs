//! Speech or not, every 32 ms, from the 1.2 MB Silero model on the CPU.
use crate::trouble;
use std::path::{Path, PathBuf};
use transcribe_cpp as t;

/// The model itself. See `assets/README.md`.
static MODEL: &[u8] = include_bytes!("../assets/silero-vad.gguf.model");

/// Samples per decision: 32 ms.
pub const FRAME: usize = 512;

/// Silero misses clear speech that is merely quiet (peaks under about 0.005), yet even noise raised
/// a hundred times stays far under its threshold. So the voice finder hears the sound raised until
/// its recent peaks reach this level. The model itself still gets the sound as it came.
const LOUD: f32 = 0.5;
/// At most this much: 40 dB.
const MAX_GAIN: f32 = 100.0;
/// How fast the remembered peak fades per sample: by half in about 3 seconds.
const FADE: f32 = 0.999_985_6;

pub struct Vad {
    session: t::VadSession,
    probs: Vec<f32>,
    /// The loudest recent sample, fading.
    peak: f32,
    raised: Vec<f32>,
}

impl Vad {
    /// Reads the model from `path` and puts it there first if it is missing or not the same.
    pub fn open(path: &Path) -> t::Result<Vad> {
        Ok(Vad { session: t::Model::load(unpack(path)?)?.vad_session()?, probs: Vec::new(), peak: 0.0, raised: Vec::new() })
    }

    /// Lets this token stop a long `feed`.
    pub fn stop_with(&mut self, token: &t::CancelToken) {
        self.session.set_cancel_token(token);
    }

    /// Forget everything heard so far.
    pub fn reset(&mut self) {
        self.session.stream_reset();
        self.probs.clear();
        self.peak = 0.0;
    }

    pub fn feed(&mut self, pcm: &[f32]) -> t::Result<()> {
        let loudest = pcm.iter().fold(0f32, |a, s| a.max(s.abs()));
        self.peak = loudest.max(self.peak * FADE.powi(pcm.len() as i32));
        let gain = (LOUD / self.peak.max(f32::MIN_POSITIVE)).clamp(1.0, MAX_GAIN);
        self.raised.clear();
        self.raised.extend(pcm.iter().map(|s| s * gain));
        let r = self.session.stream_feed(&self.raised)?;
        self.probs.extend_from_slice(&r.probs);
        Ok(())
    }

    /// One probability per 32 ms frame since the last reset.
    pub fn probs(&self) -> &[f32] {
        &self.probs
    }
}

/// Writes the model next to `path` and moves it there, so that nobody ever reads half a file. When
/// that folder cannot be written to, the temporary one will do.
fn unpack(path: &Path) -> t::Result<PathBuf> {
    let write = |to: &Path| -> std::io::Result<()> {
        if std::fs::read(to).is_ok_and(|have| have == MODEL) {
            return Ok(());
        }
        if let Some(dir) = to.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let half = to.with_extension(format!("{}.part", std::process::id()));
        std::fs::write(&half, MODEL)?;
        std::fs::rename(&half, to)
    };
    let spare = std::env::temp_dir().join("speakup-silero-vad.gguf");
    for to in [path, &spare] {
        match write(to) {
            Ok(()) => return Ok(to.to_path_buf()),
            Err(e) => log::warn!("{}: {e}", to.display()),
        }
    }
    Err(t::Error::Other(trouble::CANNOT_WRITE.into()))
}

/// What the frames from `from` on say about speech and the pause after it.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Activity {
    /// First and one-past-last frame of speech, if there was any.
    pub speech: Option<(usize, usize)>,
    /// Quiet frames since speech ended (0 while speaking).
    pub quiet: usize,
    /// Speech frames in total.
    pub voiced: usize,
}

/// Silero's own hysteresis: speech starts at `on` and ends once it drops under `on - 0.15`.
/// A run of fewer than `min_speech` frames is a click, not speech.
pub fn activity(probs: &[f32], from: usize, on: f32, min_speech: usize) -> Activity {
    let off = (on - 0.15).max(0.01);
    let mut a = Activity::default();
    let mut run: Option<(usize, usize)> = None; // the current stretch: start, voiced frames
    let mut last_voiced = 0;
    for (i, &p) in probs.iter().enumerate().skip(from) {
        match run {
            None if p >= on => run = Some((i, 1)),
            Some((s, n)) if p >= off => run = Some((s, n + 1)),
            _ => {}
        }
        if let Some((s, n)) = run {
            if p >= off {
                last_voiced = i + 1;
                if n >= min_speech {
                    a.speech = Some((a.speech.map_or(s, |x| x.0), last_voiced));
                }
                a.voiced += 1;
            } else {
                if n < min_speech {
                    a.voiced -= n;
                }
                run = None;
            }
        }
    }
    a.quiet = match a.speech {
        Some((_, e)) => probs.len().saturating_sub(e.max(if run.is_some() { last_voiced } else { 0 })),
        None => 0,
    };
    a
}

/// The frame where the first pause of `len` quiet frames after speech is complete, looking from `from` on.
/// Unlike [`activity`] it also finds a pause that more speech has already followed.
pub fn pause_end(probs: &[f32], from: usize, on: f32, min_speech: usize, len: usize) -> Option<usize> {
    let off = (on - 0.15).max(0.01);
    let mut run: Option<usize> = None; // voiced frames of the current stretch
    let mut spoke_until = None; // one past the last frame of speech
    for (i, &p) in probs.iter().enumerate().skip(from) {
        run = match run {
            None if p >= on => Some(1),
            Some(n) if p >= off => Some(n + 1),
            Some(_) | None => None,
        };
        if run.is_some_and(|n| n >= min_speech) {
            spoke_until = Some(i + 1);
        }
        if run.is_none()
            && let Some(end) = spoke_until
            && i + 1 - end >= len
        {
            return Some(i + 1);
        }
    }
    None
}

/// The quietest frame in `range`, for cutting speech that never pauses.
pub fn quietest(probs: &[f32], range: std::ops::Range<usize>) -> Option<usize> {
    let r = range.start.min(probs.len())..range.end.min(probs.len());
    r.clone().min_by(|&a, &b| probs[a].total_cmp(&probs[b]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_model_is_written_once_and_repaired() {
        let dir = std::env::temp_dir().join(format!("speakup-vad-{}", std::process::id()));
        let path = dir.join("deep/vad.gguf");
        assert_eq!(unpack(&path).unwrap(), path);
        let written = std::fs::metadata(&path).unwrap().modified().unwrap();
        unpack(&path).unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().modified().unwrap(), written);
        std::fs::write(&path, b"half").unwrap();
        let mut vad = Vad::open(&path).unwrap();
        vad.feed(&[0.0; FRAME * 10]).unwrap();
        assert!(vad.probs().len() >= 9 && vad.probs().iter().all(|p| *p < 0.5));
        // a folder that cannot be made does not stop anybody from talking
        assert!(unpack(&path.join("below a file")).unwrap().starts_with(std::env::temp_dir()));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn finds_speech_and_the_pause_after_it() {
        let mut p = vec![0.01; 10];
        p.extend([0.9; 20]);
        p.extend([0.02; 7]);
        let a = activity(&p, 0, 0.5, 3);
        assert_eq!(a, Activity { speech: Some((10, 30)), quiet: 7, voiced: 20 });
        assert_eq!(activity(&p, 30, 0.5, 3).speech, None);
    }

    #[test]
    fn a_click_is_not_speech_and_does_not_end_a_pause() {
        let mut p = vec![0.9; 20];
        p.extend([0.02; 5]);
        p.extend([0.9; 2]);
        p.extend([0.02; 5]);
        let a = activity(&p, 0, 0.5, 3);
        assert_eq!((a.speech, a.quiet, a.voiced), (Some((0, 20)), 12, 20));
        assert_eq!(activity(&[0.0, 0.9, 0.0], 0, 0.5, 3), Activity::default());
    }

    #[test]
    fn finds_a_pause_that_speech_followed() {
        let mut p = vec![0.01; 3];
        p.extend([0.9; 5]);
        p.extend([0.02; 2]);
        p.extend([0.9; 1]); // a click does not end the pause
        p.extend([0.02; 6]);
        p.extend([0.9; 5]);
        assert_eq!(pause_end(&p, 0, 0.5, 2, 8), Some(16));
        assert_eq!(pause_end(&p, 0, 0.5, 2, 9), Some(17));
        assert_eq!(pause_end(&p, 0, 0.5, 2, 10), None);
        // the pause before the first word is no pause after speech
        assert_eq!(pause_end(&p, 0, 0.5, 2, 3), Some(12));
        assert_eq!(pause_end(&[0.01; 30], 0, 0.5, 2, 3), None);
    }

    #[test]
    fn quietest_frame_wins() {
        assert_eq!(quietest(&[0.9, 0.4, 0.8, 0.1, 0.9], 0..3), Some(1));
        assert_eq!(quietest(&[0.9], 5..9), None);
    }
}
