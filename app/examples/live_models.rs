//! Drives the real backend without any window, through every model given: loads each, dictates every
//! sound file of a list with it and compares the words with the truth, then switches between all of them,
//! lets the engine unload the model after a quiet while and load it again, and deletes the one in use.
//! The models must already be in `<data>/models`.
//!
//!   cargo build --target-dir target/shots --features shots,rehearsal --example live_models
//!   HOME=<empty folder> SPEAKUP_DATA_DIR=<data> SPEAKUP_KEYS="99999999 esc" SPEAKUP_UNLOAD_AFTER=3000 \
//!     target/shots/debug/examples/live_models <clips.tsv> <model id>...
//!
//! Each line of `clips.tsv` is a sound file, its length in seconds and the words said, split by tabs.
//! The sound files are 16 kHz mono 16 bit WAV. The empty `HOME` keeps the dictations of the old app where
//! they are. `SPEAKUP_KEYS` only marks a rehearsal, so nothing is typed into the window in front; its key
//! comes a day after a model is ready, so it never ends a dictation.
//! The last model given is deleted at the end: give it as a real copy, not a clone, to see the space come back.

use gpui::HeadlessAppContext;
use speakup::{
    app,
    assets::Assets,
    live, logging,
    state::{self, Command, Engine, Permission, Phase, State},
};
use speakup_core::{Connection, Mic, ModelState};
use std::{
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

struct Clip {
    path: String,
    seconds: f64,
    truth: String,
}

fn main() {
    let dir = PathBuf::from(std::env::var_os("SPEAKUP_DATA_DIR").expect("SPEAKUP_DATA_DIR"));
    let mut args = std::env::args().skip(1);
    let clips: Vec<Clip> = std::fs::read_to_string(args.next().expect("a list of clips"))
        .expect("the list of clips")
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            let mut parts = line.split('\t');
            let (path, seconds, truth) = (parts.next().unwrap(), parts.next().unwrap(), parts.next().unwrap());
            Clip { path: path.into(), seconds: seconds.parse().expect("seconds"), truth: truth.into() }
        })
        .collect();
    let ids: Vec<&'static str> = args.map(|id| &*Box::leak(id.into_boxed_str())).collect();
    assert!(ids.len() >= 2, "at least two model ids");
    logging::start(&dir);
    let mut cx = HeadlessAppContext::with_platform(
        Arc::new(gpui_platform_apple::AppleTextSystem::new()),
        Arc::new(Assets),
        gpui_platform::current_headless_renderer,
    );
    cx.update(|cx| {
        let (settings, backend) = live::backend(&dir).expect("backend");
        app::init(settings, backend, cx);
    });
    println!("start: {} MB", megabytes());

    println!("model\tclip\tseconds\twords\twrong\tdropped\tadded\tlast word ms\tMB");
    let mut summary = vec![];
    for &id in &ids {
        let loaded = use_model(&mut cx, id);
        let (mut words, mut wrong, mut dropped, mut added, mut delays, mut most) = (0, 0, 0, 0, vec![], 0);
        for clip in &clips {
            let (said, delay) = dictate(&mut cx, clip);
            let errors = compare(&clip.truth, &said);
            let mb = megabytes();
            let name = Path::new(&clip.path).file_stem().unwrap().to_string_lossy();
            println!("{id}\t{name}\t{:.1}\t{}\t{}\t{}\t{}\t{}\t{mb}", clip.seconds, errors.words, errors.changed, errors.dropped, errors.added, delay.as_millis());
            if errors.changed + errors.dropped + errors.added > 0 {
                println!("  truth: {}\n  heard: {said}", clip.truth);
            }
            words += errors.words;
            wrong += errors.changed;
            dropped += errors.dropped;
            added += errors.added;
            delays.push(delay.as_millis());
            most = most.max(mb);
        }
        delays.sort();
        let wer = 100. * (wrong + dropped + added) as f64 / words as f64;
        summary.push(format!(
            "{id}: load {} ms, WER {wer:.1}% ({wrong} changed, {dropped} dropped, {added} added of {words}), last word median {} ms, worst {} ms, most {most} MB",
            loaded.as_millis(),
            delays[delays.len() / 2],
            delays[delays.len() - 1]
        ));
    }
    println!("\n{}", summary.join("\n"));

    // Every model after every other: the memory has to stay that of one model.
    let short = clips.iter().min_by(|a, b| a.seconds.total_cmp(&b.seconds)).unwrap();
    for round in 0..2 {
        for &id in &ids {
            let took = use_model(&mut cx, id);
            let (said, _) = dictate(&mut cx, short);
            println!("switch {round} to {id}: {} ms, {} MB, {said:?}", took.as_millis(), megabytes());
        }
    }

    // A quiet while lets the engine free the memory, and the next dictation brings the model back.
    if std::env::var_os("SPEAKUP_UNLOAD_AFTER").is_some() {
        let before = megabytes();
        let quiet = Instant::now();
        wait(&mut cx, "the unload", |s| s.engine == Engine::Empty);
        println!("unloaded after {} ms quiet: {before} MB -> {} MB", quiet.elapsed().as_millis(), megabytes());
        let began = Instant::now();
        let (said, delay) = dictate(&mut cx, short);
        println!("after the unload: {said:?}, {} ms in all, last word {} ms, {} MB", began.elapsed().as_millis(), delay.as_millis(), megabytes());
        assert_eq!(compare(&short.truth, &said).changed, 0);
    }

    // Deleting the model in use: the file goes, its space comes back, and another one takes its place.
    let last = *ids.last().unwrap();
    use_model(&mut cx, last);
    let file = dir.join("models").join(format!("{last}.gguf"));
    let own = std::fs::metadata(&file).unwrap().blocks() * 512;
    let free = speakup_store::free_bytes(&dir);
    act(&mut cx, Command::Remove(last));
    wait(&mut cx, "another model", |s| s.settings.model.as_deref().is_some_and(|m| m != last) && s.engine == Engine::Ready);
    assert!(!file.exists(), "the deleted model is gone");
    assert_eq!(read(&mut cx, |s| s.model(last).map(|m| m.state.clone())), Some(ModelState::Absent));
    let back = speakup_store::free_bytes(&dir) as i64 - free as i64;
    println!("deleted {last} in use: file held {} MB, free space grew by {} MB", own >> 20, back >> 20);
    let now = read(&mut cx, |s| s.settings.model.clone().unwrap());
    println!("now {now}: {:?}, {} MB", dictate(&mut cx, short).0, megabytes());
    println!("all good");
}

#[derive(Default)]
struct Errors {
    words: usize,
    changed: usize,
    dropped: usize,
    added: usize,
}

/// Lowercase words without punctuation, so only the words themselves count.
fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| c.is_whitespace() || c == '-')
        .map(|word| word.chars().filter(|c| c.is_alphanumeric() || *c == '\'').collect::<String>())
        .filter(|word| !word.is_empty())
        .collect()
}

/// The fewest changes that turn the truth into what was heard.
fn compare(truth: &str, heard: &str) -> Errors {
    let (truth, heard) = (words(truth), words(heard));
    let mut cost = vec![vec![(0usize, 0usize, 0usize); heard.len() + 1]; truth.len() + 1];
    let total = |c: (usize, usize, usize)| c.0 + c.1 + c.2;
    for i in 0..=truth.len() {
        for j in 0..=heard.len() {
            cost[i][j] = match (i, j) {
                (0, 0) => (0, 0, 0),
                (0, _) => (0, 0, j),
                (_, 0) => (0, i, 0),
                _ => {
                    let (a, b, c) = (cost[i - 1][j - 1], cost[i - 1][j], cost[i][j - 1]);
                    let same = truth[i - 1] == heard[j - 1];
                    let swap = if same { a } else { (a.0 + 1, a.1, a.2) };
                    [swap, (b.0, b.1 + 1, b.2), (c.0, c.1, c.2 + 1)].into_iter().min_by_key(|c| total(*c)).unwrap()
                }
            };
        }
    }
    let (changed, dropped, added) = cost[truth.len()][heard.len()];
    Errors { words: truth.len(), changed, dropped, added }
}

/// What this process holds in memory, as Activity Monitor's "Memory" column counts it.
fn megabytes() -> u64 {
    let out = std::process::Command::new("footprint").args(["-p", &std::process::id().to_string()]).output();
    let text = out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    // "Footprint: 1234 MB" or "... KB" on the first line about the process.
    let line = text.lines().find(|l| l.contains("Footprint:")).unwrap_or_default();
    let mut parts = line.split("Footprint:").nth(1).unwrap_or_default().split_whitespace();
    let number: f64 = parts.next().and_then(|n| n.parse().ok()).unwrap_or(0.);
    match parts.next() {
        Some("GB") => (number * 1024.) as u64,
        Some("KB") => (number / 1024.) as u64,
        _ => number as u64,
    }
}

fn act(cx: &mut HeadlessAppContext, command: Command) {
    cx.update(|cx| state::act(command, cx));
}

fn read<R>(cx: &mut HeadlessAppContext, f: impl FnOnce(&State) -> R) -> R {
    cx.update(|cx| f(state::state(cx).read(cx)))
}

fn wait(cx: &mut HeadlessAppContext, what: &str, done: impl Fn(&State) -> bool) {
    let end = Instant::now() + Duration::from_secs(120);
    loop {
        cx.run_until_parked();
        if read(cx, &done) {
            return;
        }
        if let Engine::Failed(why) = read(cx, |s| s.engine.clone()) {
            panic!("waiting for {what}: the engine failed: {why}");
        }
        assert!(Instant::now() < end, "waited too long for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn use_model(cx: &mut HeadlessAppContext, id: &'static str) -> Duration {
    let began = Instant::now();
    act(cx, Command::Use(id));
    wait(cx, id, |s| s.in_use().is_some_and(|m| m.info.id == id) && s.engine == Engine::Ready);
    began.elapsed()
}

/// The sound file stands in for the microphone, and the key goes up a moment after its end, as a person
/// lets go. Returns what went into the history, and how long after the key that was.
fn dictate(cx: &mut HeadlessAppContext, clip: &Clip) -> (String, Duration) {
    let before = read(cx, |s| s.history.len());
    // SAFETY: the app reads it only when a dictation opens the microphone, on this thread, below.
    unsafe { std::env::set_var("SPEAKUP_MIC_FILE", &clip.path) };
    // The sound file is the microphone: no question to macOS, and no device needed.
    cx.update(|cx| {
        state::state(cx).update(cx, |s, _| {
            s.allowed.microphone = Permission::Granted;
            if s.mics.is_empty() {
                s.mics.push(Mic { uid: "file".into(), name: "Sound file".into(), connection: Connection::BuiltIn, is_default: true });
            }
        })
    });
    act(cx, Command::Start);
    wait(cx, "listening", |s| matches!(s.phase, Phase::Listening { .. } | Phase::Problem(_)));
    if let Phase::Problem(problem) = read(cx, |s| s.phase.clone()) {
        panic!("could not start: {problem:?}");
    }
    let start = Instant::now();
    let length = Duration::from_secs_f64(clip.seconds) + Duration::from_millis(300);
    while start.elapsed() < length {
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
    let released = Instant::now();
    act(cx, Command::Stop);
    wait(cx, "the text", |s| s.history.len() > before || matches!(s.phase, Phase::Problem(_)));
    let delay = released.elapsed();
    (read(cx, |s| s.history.first().map(|e| e.text.clone()).unwrap_or_default()), delay)
}
