//! The microphone of a dictation. With the feature "rehearsal" a sound file can stand in for it, so the
//! whole way from the key to the typed word can be tested without anybody talking.

use anyhow::Result;
use speakup_audio::{Event, Recording};

pub enum Microphone {
    Real(Recording),
    #[cfg(feature = "rehearsal")]
    File(rehearsal::File),
}

impl Microphone {
    pub fn open(uid: &str, hear: impl FnMut(&[f32]) + Send + 'static, event: impl Fn(Event) + Send + Sync + 'static) -> Result<Self> {
        #[cfg(feature = "rehearsal")]
        if let Some(path) = std::env::var_os("SPEAKUP_MIC_FILE") {
            anyhow::ensure!(!rehearsal::is_unplugged(), "This microphone is not connected. Connect it or choose another one.");
            return Ok(Microphone::File(rehearsal::File::play(path.as_ref(), hear, event)?));
        }
        Ok(Microphone::Real(Recording::start(uid, hear, event)?))
    }

    /// Returns after the last sound was handed over.
    pub fn stop(self) {
        match self {
            Microphone::Real(recording) => recording.stop(),
            #[cfg(feature = "rehearsal")]
            Microphone::File(file) => file.stop(),
        }
    }
}

/// Presses the key as `SPEAKUP_KEYS` says, in milliseconds after the model is ready: "0 down, 4000 up".
#[cfg(feature = "rehearsal")]
pub fn press_keys(press: impl Fn(super::KeyEvent) + Send + 'static) {
    use super::KeyEvent;
    let Ok(keys) = std::env::var("SPEAKUP_KEYS") else { return };
    std::thread::spawn(move || {
        let begin = std::time::Instant::now();
        for key in keys.split(',') {
            let (at, what) = key.trim().split_once(' ').expect("a time and a key");
            let at = std::time::Duration::from_millis(at.parse().expect("milliseconds"));
            std::thread::sleep(at.saturating_sub(begin.elapsed()));
            press(match what {
                "down" => KeyEvent::Down,
                "up" => KeyEvent::Up,
                "esc" => KeyEvent::Escape,
                other => panic!("no such key: {other}"),
            });
        }
    });
}

#[cfg(feature = "rehearsal")]
mod rehearsal {
    use super::Event;
    use anyhow::{Result, ensure};
    use std::{
        path::Path,
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        },
        thread::JoinHandle,
        time::{Duration, Instant},
    };

    /// Set once `SPEAKUP_MIC_LOST` pulled the plug: from then on no input opens, as when a dock with all of them is gone.
    static UNPLUGGED: AtomicBool = AtomicBool::new(false);

    pub fn is_unplugged() -> bool {
        UNPLUGGED.load(Ordering::Relaxed)
    }

    /// A 16 kHz mono 16 bit WAV file, played into the app at normal speed and followed by silence.
    /// `SPEAKUP_MIC_LOST=<ms>` unplugs it that long after it started.
    pub struct File {
        stop: Arc<AtomicBool>,
        thread: JoinHandle<()>,
    }

    impl File {
        pub fn play(path: &Path, mut hear: impl FnMut(&[f32]) + Send + 'static, event: impl Fn(Event) + Send + 'static) -> Result<File> {
            let samples = read_wav(&std::fs::read(path)?)?;
            let stop = Arc::new(AtomicBool::new(false));
            let stopped = stop.clone();
            let lost = std::env::var("SPEAKUP_MIC_LOST").ok().and_then(|ms| ms.trim().parse().ok()).map(Duration::from_millis);
            let thread = std::thread::spawn(move || {
                event(Event::Started);
                let begin = Instant::now();
                let quiet = [0.; 320];
                for piece in 0u32.. {
                    if stopped.load(Ordering::Relaxed) {
                        return;
                    }
                    if lost.is_some_and(|lost| begin.elapsed() >= lost) {
                        UNPLUGGED.store(true, Ordering::Relaxed);
                        event(Event::Lost("The test input was disconnected.".into()));
                        return;
                    }
                    let at = piece as usize * 320;
                    hear(samples.get(at..(at + 320).min(samples.len())).filter(|sound| !sound.is_empty()).unwrap_or(&quiet));
                    let due = begin + Duration::from_millis(20) * (piece + 1);
                    std::thread::sleep(due.saturating_duration_since(Instant::now()));
                }
            });
            Ok(File { stop, thread })
        }

        pub fn stop(self) {
            self.stop.store(true, Ordering::Relaxed);
            self.thread.join().ok();
        }
    }

    /// The samples of a 16 kHz mono 16 bit WAV file. Its parts are walked one by one, because tools put
    /// others before and after the sound ("LIST", "JUNK", "bext"), and the sound may not start at byte 44.
    pub(super) fn read_wav(bytes: &[u8]) -> Result<Vec<f32>> {
        ensure!(bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WAVE", "not a WAV file");
        let (mut at, mut format, mut sound) = (12, None, None);
        while at + 8 <= bytes.len() {
            let size = u32::from_le_bytes(bytes[at + 4..at + 8].try_into().unwrap()) as usize;
            // A recording that was cut off says it is longer than it is: take what is there.
            let body = &bytes[at + 8..(at + 8).saturating_add(size).min(bytes.len())];
            match &bytes[at..at + 4] {
                b"fmt " if body.len() >= 16 => format = Some(body),
                b"data" => sound = Some(body),
                _ => {}
            }
            // Every part starts on an even byte.
            at = at.saturating_add(8 + size + (size & 1));
        }
        let format = format.ok_or_else(|| anyhow::anyhow!("the WAV file has no format"))?;
        let number = |from: usize, len: usize| format[from..from + len].iter().rev().fold(0u32, |n, b| n << 8 | *b as u32);
        // 1 is plain numbers, 0xFFFE says so further in.
        ensure!(
            matches!(number(0, 2), 1 | 0xFFFE) && number(2, 2) == 1 && number(4, 4) == 16_000 && number(14, 2) == 16,
            "the file must be 16 kHz mono 16 bit"
        );
        let sound = sound.ok_or_else(|| anyhow::anyhow!("the WAV file has no sound"))?;
        Ok(sound.chunks_exact(2).map(|two| i16::from_le_bytes([two[0], two[1]]) as f32 / 32768.).collect())
    }

    #[cfg(test)]
    mod tests {
        use super::read_wav;

        fn part(name: &[u8; 4], body: &[u8]) -> Vec<u8> {
            let mut out = name.to_vec();
            out.extend((body.len() as u32).to_le_bytes());
            out.extend(body);
            if body.len() % 2 == 1 {
                out.push(0);
            }
            out
        }

        fn wav(parts: &[Vec<u8>]) -> Vec<u8> {
            let body: Vec<u8> = b"WAVE".iter().copied().chain(parts.concat()).collect();
            part(b"RIFF", &body)
        }

        fn format(rate: u32, channels: u16) -> Vec<u8> {
            let mut f = vec![];
            f.extend(1u16.to_le_bytes());
            f.extend(channels.to_le_bytes());
            f.extend(rate.to_le_bytes());
            f.extend((rate * 2 * channels as u32).to_le_bytes());
            f.extend((2 * channels).to_le_bytes());
            f.extend(16u16.to_le_bytes());
            part(b"fmt ", &f)
        }

        fn sound(samples: &[i16]) -> Vec<u8> {
            part(b"data", &samples.iter().flat_map(|s| s.to_le_bytes()).collect::<Vec<_>>())
        }

        #[test]
        fn plain() {
            assert_eq!(read_wav(&wav(&[format(16_000, 1), sound(&[0, 16384, -32768])])).unwrap(), [0., 0.5, -1.]);
        }

        #[test]
        fn other_parts_around_the_sound() {
            // An odd "JUNK" before the format, "LIST" between, and words after the sound that must not be heard.
            let file = wav(&[part(b"JUNK", &[0; 27]), format(16_000, 1), part(b"LIST", b"INFOISFT data here"), sound(&[16384]), part(b"LIST", b"data")]);
            assert_eq!(read_wav(&file).unwrap(), [0.5]);
        }

        #[test]
        fn wrong_kind() {
            assert!(read_wav(&wav(&[format(44_100, 1), sound(&[1])])).is_err());
            assert!(read_wav(&wav(&[format(16_000, 2), sound(&[1])])).is_err());
            assert!(read_wav(&wav(&[format(16_000, 1)])).is_err());
            assert!(read_wav(b"RIFF").is_err());
        }
    }
}
