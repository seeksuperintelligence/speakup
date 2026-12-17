//! Downloads Cohere Nano (528 MB) from the real Hugging Face: pause, resume, cancel, a killed process, a
//! damaged file and the full check. Ignored, because it needs the network and takes a few minutes:
//! `SPEAKUP_HF_DIR=/some/folder cargo test -p speakup-store --test hugging_face -- --ignored --nocapture`

use speakup_core::ModelState;
use speakup_store::Downloads;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

const ID: &str = "cohere-transcribe-2.0-nano-Q8_0";
const BYTES: u64 = 527_797_280;
const CHILD: &str = "SPEAKUP_HF_CHILD";

fn folder() -> PathBuf {
    let dir = PathBuf::from(std::env::var("SPEAKUP_HF_DIR").expect("SPEAKUP_HF_DIR: a folder of its own"));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn open(dir: &Path) -> (Downloads, Receiver<ModelState>) {
    let (sender, receiver) = channel();
    let downloads = Downloads::new(dir.to_path_buf(), move |_, state| {
        let _ = sender.send(state);
    });
    (downloads, receiver)
}

fn part(dir: &Path) -> PathBuf {
    dir.join(format!("{ID}.gguf.part"))
}

fn size(path: &Path) -> u64 {
    std::fs::metadata(path).map_or(0, |m| m.len())
}

/// Waits for the first event that `wanted` likes, and fails on a failure it did not expect.
fn until(events: &Receiver<ModelState>, minutes: u64, wanted: impl Fn(&ModelState) -> bool) -> ModelState {
    let end = Instant::now() + Duration::from_secs(60 * minutes);
    loop {
        let state = events.recv_timeout(end.saturating_duration_since(Instant::now())).expect("waited too long");
        if wanted(&state) {
            return state;
        }
        assert!(!matches!(state, ModelState::Failed { .. }), "{state:?}");
    }
}

fn past(mb: u64) -> impl Fn(&ModelState) -> bool {
    move |state| matches!(state, ModelState::Downloading { done, .. } if *done > mb * 1_000_000)
}

/// Run by the test below as a process of its own, which it kills in the middle of the download.
#[test]
#[ignore]
fn child_downloads_until_killed() {
    if std::env::var(CHILD).is_err() {
        return;
    }
    let dir = folder();
    let (downloads, events) = open(&dir);
    downloads.start(ID);
    until(&events, 30, |_| false);
}

#[test]
#[ignore]
fn downloads_cohere_nano_from_hugging_face() {
    if std::env::var(CHILD).is_ok() {
        return;
    }
    let dir = folder();
    let _ = std::fs::remove_file(dir.join(format!("{ID}.gguf")));
    let _ = std::fs::remove_file(part(&dir));
    let (downloads, events) = open(&dir);

    // Pause keeps what arrived, and a resume goes on from there.
    downloads.start(ID);
    until(&events, 5, past(20));
    downloads.pause(ID);
    let ModelState::Paused { done } = until(&events, 1, |s| matches!(s, ModelState::Paused { .. })) else { unreachable!() };
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(size(&part(&dir)), done, "the part file ends where the pause said");
    println!("paused at {done}");
    downloads.start(ID);
    let ModelState::Downloading { done: again, .. } = until(&events, 1, |s| matches!(s, ModelState::Downloading { .. })) else { unreachable!() };
    assert_eq!(again, done, "goes on where it paused");
    until(&events, 5, past(done / 1_000_000 + 20));

    // Cancel deletes it.
    downloads.cancel(ID);
    until(&events, 1, |s| *s == ModelState::Absent);
    std::thread::sleep(Duration::from_millis(500));
    assert!(!part(&dir).exists(), "cancel leaves no part behind");
    drop(downloads);

    // A process killed in the middle: the next one goes on.
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "child_downloads_until_killed", "--nocapture"])
        .env(CHILD, "1")
        .spawn()
        .unwrap();
    let start = Instant::now();
    while size(&part(&dir)) < 60_000_000 {
        assert!(start.elapsed() < Duration::from_secs(300), "the child did not download");
        std::thread::sleep(Duration::from_millis(100));
    }
    child.kill().unwrap();
    child.wait().unwrap();
    let killed = size(&part(&dir));
    println!("killed at {killed}");

    // One damaged byte in what arrived: the end check notices, deletes it, and says so.
    let mut file = std::fs::OpenOptions::new().read(true).write(true).open(part(&dir)).unwrap();
    file.seek(SeekFrom::Start(killed / 2)).unwrap();
    let mut byte = [0];
    file.read_exact(&mut byte).unwrap();
    file.seek(SeekFrom::Start(killed / 2)).unwrap();
    file.write_all(&[byte[0] ^ 0xff]).unwrap();
    drop(file);

    let (downloads, events) = open(&dir);
    assert_eq!(downloads.state(ID), ModelState::Paused { done: killed });
    let began = Instant::now();
    downloads.start(ID);
    let ModelState::Downloading { done, .. } = until(&events, 1, |s| matches!(s, ModelState::Downloading { .. })) else { unreachable!() };
    assert_eq!(done, killed, "goes on after the kill");
    until(&events, 30, |s| *s == ModelState::Checking);
    let failed = until(&events, 2, |s| matches!(s, ModelState::Failed { .. }) || *s == ModelState::Ready);
    println!("damaged: {failed:?} after {:?}", began.elapsed());
    assert_eq!(failed, ModelState::Failed { done: 0, why: "The file arrived damaged. Try again".into() });
    assert!(!part(&dir).exists(), "a damaged file is deleted");
    assert_eq!(downloads.state(ID), failed);

    // Again, all of it, with the full check of the SHA-256.
    let began = Instant::now();
    downloads.start(ID);
    until(&events, 30, |s| *s == ModelState::Ready);
    println!("all of it in {:?}", began.elapsed());
    assert_eq!(size(&dir.join(format!("{ID}.gguf"))), BYTES);
    assert!(!part(&dir).exists());
    assert_eq!(downloads.state(ID), ModelState::Ready);
}
