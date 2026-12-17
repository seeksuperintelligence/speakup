//! An engine with its events, and sentences to say to it.
#![allow(dead_code)] // each test file uses its own part
use speakup_speech::{Config, Engine, Event, Speech, TakeId};
use std::path::PathBuf;
use std::process::Command;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

/// Samples in one piece from the microphone: 20 ms.
pub const PIECE: usize = 320;

pub fn folder() -> PathBuf {
    let dir = std::env::temp_dir().join("speakup-speech-tests");
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Spoken by the Mac's own voice into a file, which makes no sound. 16 kHz mono.
pub fn say(text: &str) -> Vec<f32> {
    let file = folder().join(format!("{}-{:?}.wav", std::process::id(), std::thread::current().id()));
    let done = Command::new("say").args(["-v", "Samantha", "--data-format=LEI16@16000", "-o"]).arg(&file).arg(text).status().unwrap();
    assert!(done.success());
    let bytes = std::fs::read(&file).unwrap();
    std::fs::remove_file(&file).unwrap();
    let data = bytes.windows(4).position(|w| w == b"data").expect("a wav file") + 8;
    bytes[data..].as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b) as f32 / 32768.0).collect()
}

pub fn quiet(seconds: f32) -> Vec<f32> {
    vec![0.0; (seconds * 16_000.0) as usize]
}

/// A room: soft noise, about 50 dB under full scale.
pub fn room(seconds: f32) -> Vec<f32> {
    let mut x = 1u32;
    let mut low = 0.0;
    quiet(seconds)
        .iter()
        .map(|_| {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            low = low * 0.9 + (x as f32 / u32::MAX as f32 - 0.5) * 0.01;
            low
        })
        .collect()
}

pub struct Rig {
    pub engine: Engine,
    pub rx: Receiver<(Instant, Event)>,
}

impl Rig {
    pub fn new(unload_after: Option<Duration>) -> Rig {
        Rig::with(unload_after, |_| {})
    }

    /// `first` sees every event on the engine's own thread.
    pub fn with(unload_after: Option<Duration>, first: impl Fn(&Event) + Send + 'static) -> Rig {
        let (tx, rx) = channel();
        let config = Config { vad_model: folder().join("vad.gguf"), unload_after };
        let engine = Engine::start(config, move |e| {
            first(&e);
            let _ = tx.send((Instant::now(), e));
        });
        Rig { engine, rx }
    }

    /// Every event up to the first one that fits.
    pub fn until(&self, stop: impl Fn(&Event) -> bool) -> Vec<Event> {
        let mut seen = vec![];
        loop {
            let (_, e) = self.rx.recv_timeout(Duration::from_secs(120)).unwrap_or_else(|_| panic!("no answer after {seen:?}"));
            let last = stop(&e);
            seen.push(e);
            if last {
                return seen;
            }
        }
    }

    /// Everything up to the answer to this take.
    pub fn answer(&self, take: TakeId) -> Vec<Event> {
        self.until(|e| match e {
            Event::Done { take: t, .. } | Event::Failed { take: t, .. } | Event::Cancelled(t) => *t == take,
            _ => false,
        })
    }

    /// All of it at once.
    pub fn play(&self, pcm: &[f32]) {
        pcm.chunks(PIECE).for_each(|c| self.engine.audio(c));
    }

    /// As a microphone does it. Returns when the last piece was handed over.
    pub fn speak(&self, pcm: &[f32]) {
        let start = Instant::now();
        for (i, c) in pcm.chunks(PIECE).enumerate() {
            let due = Duration::from_millis(20 * (i as u64 + 1));
            std::thread::sleep(due.saturating_sub(start.elapsed()));
            self.engine.audio(c);
        }
    }
}

/// The text of a finished take, after checking that the live pieces add up to it.
pub fn text(seen: &[Event]) -> String {
    let Some(Event::Done { text, live, take, .. }) = seen.last() else { panic!("not done: {seen:?}") };
    let added: String =
        seen.iter().filter_map(|e| if let Event::Text { take: t, append, .. } = e { (t == take).then_some(append.as_str()) } else { None }).collect();
    assert_eq!(&added, live, "the live pieces are the live text");
    assert_eq!(added.trim(), text, "nothing is taken back at the end");
    text.clone()
}

pub fn words(s: &str) -> Vec<String> {
    s.split_whitespace().map(speakup_speech::agree::key).filter(|w| !w.is_empty()).collect()
}
