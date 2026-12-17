//! Real models on real sentences. They need the model files and a few minutes of the GPU:
//!
//!     SPEAKUP_TEST_MODELS=/path/to/models cargo test -p speakup-speech --release --test models -- --ignored --test-threads=1 --nocapture
mod common;
use common::{Rig, quiet, room, say, text, words};
use speakup_speech::{Event, Speech, Wishes, trouble};
use std::path::PathBuf;
use std::time::{Duration, Instant};

const STREAMING: &str = "parakeet-unified-en-0.6b-Q4_K_M.gguf";
const FAST: &str = "parakeet-ultra-Q8_0.gguf";
const WHISPER: &str = "whisper-large-v3-turbo-Q8_0.gguf";
const ALL: [&str; 3] = [STREAMING, FAST, WHISPER];

const SENTENCE: &str = "Good morning everyone. I wanted to share a quick update on the project. Last week we finished the new settings page, and the feedback so far has been positive.";

fn model(name: &str) -> PathBuf {
    let dir = std::env::var_os("SPEAKUP_TEST_MODELS").expect("SPEAKUP_TEST_MODELS is the folder with the models");
    let path = PathBuf::from(dir).join(name);
    assert!(path.exists(), "{} is not there", path.display());
    path
}

fn ready(name: &str) -> Rig {
    let r = Rig::new(None);
    r.engine.wishes(Wishes { language: Some("en".into()), ..Default::default() });
    r.engine.load(&model(name));
    let seen = r.until(|e| matches!(e, Event::Ready { .. } | Event::LoadFailed { .. }));
    println!("{name}: {:?}", seen.last().unwrap());
    r
}

/// How many words are wrong, at least.
fn wrong(want: &str, got: &str) -> usize {
    let (a, b) = (words(want), words(got));
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut diag = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let best = (diag + usize::from(x != y)).min(row[j + 1] + 1).min(row[j] + 1);
            diag = std::mem::replace(&mut row[j + 1], best);
        }
    }
    row[b.len()]
}

/// Speaks at the speed of a person and returns the seconds until the first words.
fn in_real_time(name: &str) {
    let r = ready(name);
    let pcm = say(SENTENCE);
    for take in 1..=3 {
        r.engine.begin(take);
        let start = Instant::now();
        r.speak(&pcm);
        let released = Instant::now();
        r.engine.end();
        let mut seen = vec![];
        let mut first = None;
        let done = loop {
            let (at, e) = r.rx.recv_timeout(Duration::from_secs(60)).expect("an answer");
            if matches!(&e, Event::Text { append, .. } if !append.trim().is_empty()) {
                first.get_or_insert(at - start);
            }
            let last = matches!(e, Event::Done { .. } | Event::Failed { .. });
            seen.push(e);
            if last {
                break at.saturating_duration_since(released);
            }
        };
        let text = text(&seen);
        let pieces = seen.iter().filter(|e| matches!(e, Event::Text { append, .. } if !append.trim().is_empty())).count();
        println!("  take {take}: first words {first:?}, {pieces} pieces, done {done:?} after the release\n  {text}");
        assert!(wrong(SENTENCE, &text) <= 1, "{text}");
        assert!(pieces >= 5, "live, not at the end");
        assert!(done < Duration::from_millis(1500), "{done:?}");
    }
}

#[test]
#[ignore = "needs model files"]
fn streaming_in_real_time() {
    in_real_time(STREAMING);
}

#[test]
#[ignore = "needs model files"]
fn repeating_in_real_time() {
    in_real_time(FAST);
    in_real_time(WHISPER);
}

#[test]
#[ignore = "needs model files"]
fn talking_before_the_model_is_ready_loses_nothing() {
    for name in ALL {
        let r = Rig::new(None);
        let pcm = say(SENTENCE);
        r.engine.load(&model(name));
        r.engine.begin(1);
        r.play(&pcm);
        r.engine.end();
        let seen = r.answer(1);
        assert!(wrong(SENTENCE, &text(&seen)) <= 1, "{name}: {seen:?}");
        assert!(matches!(seen.last(), Some(Event::Done { audio, .. }) if audio.len() == pcm.len()));
        assert!(matches!(seen[0], Event::Loading(_)) && matches!(seen[1], Event::Ready { .. }));
    }
}

#[test]
#[ignore = "needs model files"]
fn cancel_stops_within_a_tenth_of_a_second() {
    let long: Vec<f32> = (0..6).flat_map(|_| say(SENTENCE)).collect();
    for name in ALL {
        let r = ready(name);
        let mut slowest = Duration::ZERO;
        for (take, wait_ms) in [(1, 30), (2, 90), (3, 170), (4, 310), (5, 450), (6, 700)] {
            r.engine.begin(take);
            r.play(&long); // a minute at once: the model is busy for a while
            r.until(|e| matches!(e, Event::Started(t) if *t == take));
            std::thread::sleep(Duration::from_millis(wait_ms));
            let start = Instant::now();
            r.engine.cancel();
            let seen = r.answer(take);
            slowest = slowest.max(start.elapsed());
            assert_eq!(seen.last(), Some(&Event::Cancelled(take)), "{name}");
        }
        // and in the computation after the release
        r.engine.begin(7);
        r.play(&say(SENTENCE));
        r.engine.end();
        r.until(|e| matches!(e, Event::Started(7)));
        std::thread::sleep(Duration::from_millis(60));
        let start = Instant::now();
        r.engine.cancel();
        assert_eq!(r.answer(7).last(), Some(&Event::Cancelled(7)));
        slowest = slowest.max(start.elapsed());
        println!("{name}: slowest cancel {slowest:?}");
        // the next take is not harmed, not even by two cancels in a row
        r.engine.begin(8);
        r.engine.cancel();
        r.engine.begin(9);
        r.engine.cancel();
        r.engine.begin(10);
        r.play(&say("Yes, that is right."));
        r.engine.end();
        let seen = r.answer(10);
        assert_eq!(words(&text(&seen)), ["yes", "that", "is", "right"], "{name}");
        assert!(slowest < Duration::from_millis(100), "{name}: {slowest:?}");
    }
}

#[test]
#[ignore = "needs model files"]
fn cancel_does_not_wait_for_a_load() {
    let r = Rig::new(None);
    r.engine.load(&model(WHISPER));
    r.engine.begin(1);
    r.play(&room(0.2));
    r.until(|e| matches!(e, Event::Loading(_)));
    let start = Instant::now();
    r.engine.cancel();
    let seen = r.answer(1);
    assert!(start.elapsed() < Duration::from_millis(100), "{:?}", start.elapsed());
    assert_eq!(seen, [Event::Cancelled(1)], "answered before the model was ready");
    r.until(|e| matches!(e, Event::Ready { .. }));
}

#[test]
#[ignore = "needs model files"]
fn silence_and_noise_write_nothing() {
    for name in ALL {
        let r = ready(name);
        let mut click = room(3.0);
        click[20_000..20_040].fill(0.8);
        let mut hum = room(4.0);
        hum.iter_mut().enumerate().for_each(|(i, s)| *s += (i as f32 * 0.0196).sin() * 0.05);
        for (take, pcm) in [quiet(3.0), room(8.0), click, hum, vec![], quiet(0.001), room(0.3)].into_iter().enumerate() {
            let take = take as u64;
            r.engine.begin(take);
            r.play(&pcm);
            r.engine.end();
            let seen = r.answer(take);
            assert_eq!(text(&seen), "", "{name}, sound {take}");
            assert!(matches!(seen.last(), Some(Event::Done { had_speech: false, .. })));
        }
    }
}

#[test]
#[ignore = "needs model files"]
fn a_long_pause_writes_nothing_and_loses_nothing() {
    for name in ALL {
        let r = ready(name);
        let pcm = [say("The first part is done."), room(15.0), say("Here comes the second part."), room(8.0)].concat();
        r.engine.begin(1);
        r.play(&pcm);
        r.engine.end();
        let text = text(&r.answer(1));
        assert_eq!(words(&text).join(" "), "the first part is done here comes the second part", "{name}");
    }
}

/// Sound that waited in the queue, for example while the model loaded, comes in big pieces. A long pause
/// inside one piece must still end the stream, or the words after the pause are lost.
#[test]
#[ignore = "needs model files"]
fn pauses_in_a_backlog_lose_nothing() {
    let parts = ["Please send the report today.", "The meeting moved to Monday.", "Open the window and check the build."];
    let r = ready(STREAMING);
    for pause in [6.5, 7.0, 8.0] {
        let pcm: Vec<f32> = parts.iter().flat_map(|part| [say(part), quiet(pause)].concat()).collect();
        r.engine.begin(1);
        r.play(&pcm);
        r.engine.end();
        let text = text(&r.answer(1));
        assert_eq!(wrong(&parts.join(" "), &text), 0, "{pause} s: {text}");
    }
}

#[test]
#[ignore = "needs model files"]
fn minutes_of_talking_stay_fast() {
    let part = [say(SENTENCE), room(0.6)].concat();
    for name in ALL {
        let r = ready(name);
        r.engine.begin(1);
        let mut times = vec![];
        let mut seen = vec![];
        // each round is about ten seconds, worked off completely before the next one
        for _ in 0..40 {
            let start = Instant::now();
            r.play(&part);
            let mut last = start;
            while let Ok((at, e)) = r.rx.recv_timeout(Duration::from_millis(700)) {
                last = at;
                seen.push(e);
            }
            times.push((last - start).as_millis());
        }
        r.engine.end();
        seen.extend(r.answer(1));
        let text = text(&seen);
        let want = SENTENCE.split_whitespace().count() * 40;
        let off = wrong(&[SENTENCE; 40].join(" "), &text);
        println!("{name}: {} s of sound, {off} of {want} words wrong, ms per round {times:?}", part.len() * 40 / 16_000);
        assert!(off * 100 <= want * 4, "{off} of {want}: {text}");
        let (early, late): (u128, u128) = (times[5..15].iter().sum(), times[30..].iter().sum());
        assert!(late < early * 3 / 2, "slower and slower: {times:?}");
    }
}

#[test]
#[ignore = "needs model files"]
fn another_model_waits_for_the_end_of_the_dictation() {
    let r = ready(STREAMING);
    let pcm = say(SENTENCE);
    r.engine.begin(1);
    r.play(&pcm[..pcm.len() / 2]);
    r.engine.load(&model(FAST));
    r.play(&pcm[pcm.len() / 2..]);
    r.engine.end();
    r.engine.begin(2);
    r.play(&pcm);
    r.engine.end();
    let seen = r.answer(1);
    assert!(wrong(SENTENCE, &text(&seen)) <= 1);
    assert!(!seen.iter().any(|e| matches!(e, Event::Loading(_))));
    let seen = r.answer(2);
    assert!(matches!(&seen[0], Event::Loading(p) if p.ends_with(FAST)));
    assert!(wrong(SENTENCE, &text(&seen)) <= 1);
}

#[test]
#[ignore = "needs model files"]
fn half_a_model_says_what_to_do() {
    for name in ALL {
        let whole = std::fs::read(model(name)).unwrap();
        for size in [40_000, 5_000_000, whole.len() / 2, whole.len() - 10_000] {
            let file = common::folder().join("half.gguf");
            std::fs::write(&file, &whole[..size]).unwrap();
            let r = Rig::new(None);
            r.engine.load(&file);
            let seen = r.until(|e| matches!(e, Event::Ready { .. } | Event::LoadFailed { .. }));
            assert!(matches!(seen.last(), Some(Event::LoadFailed { why, .. }) if why == trouble::DAMAGED), "{name} {size}: {seen:?}");
            std::fs::remove_file(&file).unwrap();
        }
    }
}

#[test]
#[ignore = "needs model files"]
fn the_model_leaves_when_idle_and_comes_back_by_itself() {
    let r = Rig::new(Some(Duration::from_millis(300)));
    r.engine.load(&model(STREAMING));
    r.until(|e| matches!(e, Event::Unloaded));
    r.engine.begin(7);
    r.play(&say("Yes, that is right."));
    r.engine.end();
    assert_eq!(words(&text(&r.answer(7))), ["yes", "that", "is", "right"]);
}
