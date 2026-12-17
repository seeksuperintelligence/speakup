//! Drives the real backend without any window: chooses a model, dictates a sound file, switches to another
//! model and back, and deletes the one in use. Both models must already be in `<data>/models`.
//!
//!   cargo build --target-dir target/shots --features shots,rehearsal --example live_models
//!   HOME=<empty folder> SPEAKUP_DATA_DIR=<data> SPEAKUP_MIC_FILE=sentence.wav SPEAKUP_KEYS="0 esc" \
//!     target/shots/debug/examples/live_models <first id> <second id>
//!
//! The empty `HOME` keeps the dictations of the old app where they are. The sound file is 16 kHz mono
//! 16 bit, with the plain 44 byte header.
//! `SPEAKUP_KEYS` only marks a rehearsal, so nothing is typed into the window in front. Its key comes after
//! the model is loaded, so it ends nothing.

use gpui::HeadlessAppContext;
use speakup::{
    app,
    assets::Assets,
    live, logging,
    state::{self, Command, Engine, Permission, Phase, State},
};
use speakup_core::{Connection, Mic, ModelState};
use std::{path::PathBuf, sync::Arc, time::{Duration, Instant}};

fn main() {
    let dir = PathBuf::from(std::env::var_os("SPEAKUP_DATA_DIR").expect("SPEAKUP_DATA_DIR"));
    let ids: Vec<&'static str> = std::env::args().skip(1).map(|id| &*Box::leak(id.into_boxed_str())).collect();
    let [first, second] = ids[..] else { panic!("two model ids") };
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
    let model_file = |id: &str| dir.join("models").join(format!("{id}.gguf"));

    use_model(&mut cx, first);
    let said = dictate(&mut cx);
    println!("{first}: {said:?}");
    assert!(!said.is_empty());

    use_model(&mut cx, second);
    println!("{second}: {:?}", dictate(&mut cx));
    use_model(&mut cx, first);
    println!("{first} again: {:?}", dictate(&mut cx));

    // Deleting the model in use: the file goes, and the other one takes its place.
    act(&mut cx, Command::Remove(first));
    wait(&mut cx, "the other model", |s| s.settings.model.as_deref() == Some(second) && s.engine == Engine::Ready);
    assert!(!model_file(first).exists(), "the deleted model is gone");
    let gone = read(&mut cx, |s| s.model(first).map(|m| m.state.clone()));
    assert_eq!(gone, Some(ModelState::Absent));
    println!("after deleting {first}: {:?}", dictate(&mut cx));
    println!("all good");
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
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn use_model(cx: &mut HeadlessAppContext, id: &'static str) {
    let began = Instant::now();
    act(cx, Command::Use(id));
    wait(cx, id, |s| s.in_use().is_some_and(|m| m.info.id == id) && s.engine == Engine::Ready);
    println!("{id} loaded in {:?}", began.elapsed());
}

/// The sound file stands in for the microphone. Returns what went into the history.
fn dictate(cx: &mut HeadlessAppContext) -> String {
    let before = read(cx, |s| s.history.len());
    // The rehearsal's key comes right after a model is ready, and must not end this dictation.
    for _ in 0..10 {
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(50));
    }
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
    while start.elapsed() < Duration::from_secs(6) {
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(50));
    }
    act(cx, Command::Stop);
    wait(cx, "the text", |s| s.history.len() > before || matches!(s.phase, Phase::Problem(_)));
    read(cx, |s| s.history.first().map(|e| e.text.clone()).unwrap_or_default())
}
