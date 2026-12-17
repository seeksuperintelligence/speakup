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
            let bytes = std::fs::read(path)?;
            ensure!(bytes.len() > 44 && &bytes[..4] == b"RIFF", "not a WAV file");
            ensure!(bytes[22] == 1 && bytes[24..28] == 16_000u32.to_le_bytes(), "the file must be 16 kHz mono");
            // The sound starts after the word "data" and its length.
            let start = bytes.windows(4).position(|word| word == b"data").map_or(44, |at| at + 8);
            let samples: Vec<f32> = bytes[start..].chunks_exact(2).map(|two| i16::from_le_bytes([two[0], two[1]]) as f32 / 32768.).collect();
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
}
