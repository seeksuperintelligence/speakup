//! What the engine does without any speech model: every mistake has an answer.
mod common;
use common::Rig;
use speakup_speech::{Event, Speech, trouble};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};

#[test]
fn a_missing_model_says_what_to_do() {
    let r = Rig::new(None);
    r.engine.load(Path::new("/nowhere/model.gguf"));
    let seen = r.until(|e| matches!(e, Event::LoadFailed { .. }));
    assert!(matches!(seen.last(), Some(Event::LoadFailed { why, .. }) if why == trouble::MISSING), "{seen:?}");
    r.engine.begin(3);
    r.play(&common::quiet(0.5));
    r.engine.end();
    let seen = r.answer(3);
    assert!(matches!(seen.last(), Some(Event::Failed { take: 3, why }) if why == trouble::MISSING), "{seen:?}");
}

#[test]
fn a_file_that_is_no_model_says_what_to_do() {
    let r = Rig::new(None);
    for (name, bytes) in [("empty", &b""[..]), ("page", b"<html>Not found</html>"), ("head", b"GGUF\x03\0\0\0")] {
        let file = common::folder().join(format!("{name}.gguf"));
        std::fs::write(&file, bytes).unwrap();
        r.engine.load(&file);
        let seen = r.until(|e| matches!(e, Event::LoadFailed { .. }));
        assert!(matches!(seen.last(), Some(Event::LoadFailed { why, .. }) if why == trouble::DAMAGED), "{name}: {seen:?}");
    }
}

#[test]
fn talking_without_a_model_says_what_to_do() {
    let r = Rig::new(None);
    r.engine.begin(1);
    let seen = r.answer(1);
    assert_eq!(seen, [Event::Failed { take: 1, why: trouble::NO_MODEL.into() }]);
}

#[test]
fn a_panic_is_answered_and_the_engine_lives_on() {
    let once = AtomicBool::new(true);
    let r = Rig::with(None, move |e| {
        if matches!(e, Event::Loading(_)) && once.swap(false, SeqCst) {
            panic!("on purpose");
        }
    });
    r.engine.load(Path::new("/nowhere/model.gguf"));
    r.engine.begin(1);
    assert!(matches!(r.answer(1).last(), Some(Event::Failed { take: 1, .. })));
    r.engine.begin(2);
    assert!(matches!(r.answer(2).last(), Some(Event::Failed { take: 2, why }) if why == trouble::MISSING));
}

#[test]
fn a_panic_during_a_take_fails_that_take() {
    let once = AtomicBool::new(true);
    let r = Rig::with(None, move |e| {
        if matches!(e, Event::LoadFailed { .. }) && once.swap(false, SeqCst) {
            panic!("on purpose");
        }
    });
    r.engine.load(Path::new("/nowhere/model.gguf"));
    r.engine.begin(1);
    assert!(matches!(r.answer(1).last(), Some(Event::Failed { take: 1, .. })));
}

#[test]
fn stray_commands_do_no_harm() {
    let r = Rig::new(None);
    r.engine.cancel();
    r.engine.end();
    r.play(&common::quiet(0.1));
    r.engine.unload();
    r.engine.cancel();
    r.engine.cancel();
    r.engine.begin(9);
    assert!(matches!(r.answer(9).last(), Some(Event::Failed { take: 9, .. })));
}
