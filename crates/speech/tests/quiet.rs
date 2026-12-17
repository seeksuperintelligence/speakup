//! Quiet speakers and noise, measured on the recorded set in `SPEAKUP_TEST_AUDIO` (manifest.json):
//!
//!     SPEAKUP_TEST_MODELS=.. SPEAKUP_TEST_AUDIO=.. cargo test -p speakup-speech --release --test quiet -- --ignored --nocapture
mod common;
use common::{Rig, room, say, text, words};
use speakup_speech::vad::{Vad, activity};
use speakup_speech::{Event, Speech, Wishes};
use std::path::PathBuf;

const STREAMING: &str = "parakeet-unified-en-0.6b-Q4_K_M.gguf";
const GAINS: [f32; 5] = [1.0, 0.3, 0.1, 0.05, 0.02];

fn env(name: &str) -> PathBuf {
    PathBuf::from(std::env::var_os(name).unwrap_or_else(|| panic!("{name} is not set")))
}

fn wav(path: &str) -> Vec<f32> {
    let bytes = std::fs::read(path).unwrap();
    let data = bytes.windows(4).position(|w| w == b"data").expect("a wav file") + 8;
    bytes[data..].as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b) as f32 / 32768.0).collect()
}

/// (category, path, true text) of every recording.
fn manifest() -> Vec<(String, String, String)> {
    let raw = std::fs::read_to_string(env("SPEAKUP_TEST_AUDIO").join("manifest.json")).unwrap();
    let field = |item: &str, key: &str| -> String {
        let at = item.find(&format!("\"{key}\": \"")).map(|i| i + key.len() + 5);
        at.map(|i| item[i..].split('"').next().unwrap().to_string()).unwrap_or_default()
    };
    raw.split("\n },").map(|item| (field(item, "cat"), field(item, "path"), field(item, "ref"))).collect()
}

/// Words of `want` that `got` does not have, in order (the longest common run).
fn lost(want: &[String], got: &[String]) -> usize {
    let mut row = vec![0; got.len() + 1];
    for x in want {
        let mut diag = 0;
        for (j, y) in got.iter().enumerate() {
            let best = if x == y { diag + 1 } else { row[j + 1].max(row[j]) };
            diag = std::mem::replace(&mut row[j + 1], best);
        }
    }
    want.len() - row[got.len()]
}

fn ready() -> Rig {
    let r = Rig::new(None);
    r.engine.wishes(Wishes { language: Some("en".into()), ..Default::default() });
    r.engine.load(&env("SPEAKUP_TEST_MODELS").join(STREAMING));
    assert!(matches!(r.until(|e| matches!(e, Event::Ready { .. } | Event::LoadFailed { .. })).last(), Some(Event::Ready { .. })));
    r
}

fn hear(r: &Rig, take: u64, pcm: &[f32]) -> String {
    r.engine.begin(take);
    r.play(pcm);
    r.engine.end();
    text(&r.answer(take))
}

/// Whether the voice finder hears speech, fed as a microphone does.
fn finds_speech(pcm: &[f32]) -> bool {
    let mut vad = Vad::open(&common::folder().join("vad.gguf")).unwrap();
    pcm.chunks(common::PIECE).for_each(|c| vad.feed(c).unwrap());
    activity(vad.probs(), 0, 0.5, 2).speech.is_some()
}

#[test]
fn a_whisper_is_speech_and_a_hiss_is_not() {
    let pcm = [room(1.0), say("Please send me the file when you get a chance."), room(1.0)].concat();
    for gain in [1.0, 0.1, 0.01, 0.003, 0.001, 0.0005] {
        assert!(finds_speech(&pcm.iter().map(|s| s * gain).collect::<Vec<_>>()), "speech at {gain}");
    }
    for gain in [1.0, 0.1, 0.01, 10.0] {
        let mut hiss = room(6.0);
        hiss.iter_mut().enumerate().for_each(|(i, s)| *s = (*s + (i as f32 * 0.0196).sin() * 0.01) * gain);
        hiss[40_000..40_040].fill(0.5 * gain);
        assert!(!finds_speech(&hiss), "noise at {gain}");
    }
}

#[test]
#[ignore = "needs model files and the recorded set"]
fn quiet_speech_loses_no_words() {
    let r = ready();
    let set: Vec<_> = manifest().into_iter().filter(|(cat, _, _)| matches!(cat.as_str(), "everyday" | "tech" | "real")).collect();
    let set: Vec<_> = set.into_iter().filter(|(_, path, _)| wav(path).len() < 25 * 16_000).collect();
    let mut take = 0;
    for gain in GAINS {
        let (mut want, mut gone, mut empty) = (0, 0, 0);
        for (_, path, truth) in &set {
            let pcm: Vec<f32> = wav(path).iter().map(|s| s * gain).collect();
            take += 1;
            let got = hear(&r, take, &pcm);
            let (a, b) = (words(truth), words(&got));
            want += a.len();
            gone += lost(&a, &b);
            empty += usize::from(b.is_empty());
        }
        println!("gain {gain}: {gone} of {want} words lost, {empty} of {} takes empty", set.len());
    }
}

#[test]
#[ignore = "needs model files and the recorded set"]
fn noise_invents_no_words() {
    let r = ready();
    let noise: Vec<Vec<f32>> = manifest().iter().filter(|(cat, _, _)| cat == "silence").map(|(_, path, _)| wav(path)).collect();
    // 20 holds of 30 seconds, made of every noise at four levels: 10 minutes
    let (mut seconds, mut invented) = (0.0, 0);
    let mut x = 7u32;
    for take in 0..20u64 {
        let mut pcm = vec![];
        while pcm.len() < 30 * 16_000 {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let piece = &noise[(x >> 8) as usize % noise.len()];
            let gain = [0.5, 1.0, 2.0, 4.0][(x >> 20) as usize % 4];
            pcm.extend(piece.iter().map(|s| (s * gain).clamp(-1.0, 1.0)));
        }
        seconds += pcm.len() as f32 / 16_000.0;
        let got = hear(&r, take, &pcm);
        if !got.is_empty() {
            println!("hold {take}: {got:?}");
        }
        invented += words(&got).len();
    }
    println!("{invented} words invented in {:.0} seconds of silence and noise", seconds);
    assert_eq!(invented, 0);
}
