//! With real devices, so these only run when asked: `cargo test -p speakup-audio --test devices -- --ignored --test-threads 1`.
//! They need the microphone permission. Nothing that is heard is kept, only counted.
//!
//! To pull a plug without touching any, the tests make an input of their own from a real one. It is private to
//! this process and gone when the test ends.

use std::ffi::CStr;
use std::ptr::NonNull;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use objc2_core_audio::{
    AudioHardwareCreateAggregateDevice, AudioHardwareDestroyAggregateDevice, kAudioAggregateDeviceIsPrivateKey, kAudioAggregateDeviceNameKey,
    kAudioAggregateDeviceSubDeviceListKey, kAudioAggregateDeviceUIDKey, kAudioSubDeviceUIDKey,
};
use objc2_core_foundation::{CFArray, CFDictionary, CFNumber, CFString, CFType};
use speakup_audio::{Event, Meters, Recording, Watch, inputs};
use speakup_core::{Connection, Mic};

/// An input that can be unplugged.
struct Plug {
    id: u32,
    uid: String,
}

impl Plug {
    fn plug_in(real: &str, uid: &str) -> Plug {
        let key = |key: &CStr| CFString::from_str(key.to_str().unwrap());
        let part = CFDictionary::<CFString, CFType>::from_slices(&[&*key(kAudioSubDeviceUIDKey)], &[CFString::from_str(real).as_ref()]);
        let parts = CFArray::from_objects(&[&*part]);
        let name = CFString::from_str("SpeakUp test input");
        let description = CFDictionary::<CFString, CFType>::from_slices(
            &[&*key(kAudioAggregateDeviceUIDKey), &*key(kAudioAggregateDeviceNameKey), &*key(kAudioAggregateDeviceIsPrivateKey), &*key(kAudioAggregateDeviceSubDeviceListKey)],
            &[CFString::from_str(uid).as_ref(), name.as_ref(), CFNumber::new_i32(1).as_ref(), parts.as_ref()],
        );
        let mut id = 0u32;
        let status = unsafe { AudioHardwareCreateAggregateDevice(description.as_opaque(), NonNull::from(&mut id)) };
        assert_eq!(status, 0);
        Plug { id, uid: uid.into() }
    }

    fn pull(self) {}
}

impl Drop for Plug {
    fn drop(&mut self) {
        unsafe { AudioHardwareDestroyAggregateDevice(self.id) };
    }
}

/// A wired input, so that no headset changes its music.
fn wired() -> Mic {
    let mics = inputs();
    let usable = |mic: &&Mic| matches!(mic.connection, Connection::Usb | Connection::Wired | Connection::BuiltIn);
    mics.iter().filter(usable).min_by_key(|mic| mic.connection == Connection::BuiltIn).expect("an input with a cable").clone()
}

fn record(uid: &str) -> (Recording, Arc<AtomicUsize>, Receiver<Event>) {
    let samples = Arc::new(AtomicUsize::new(0));
    let (events, inbox) = channel();
    let count = samples.clone();
    let recording = Recording::start(
        uid,
        move |piece| {
            count.fetch_add(piece.len(), Ordering::Relaxed);
        },
        move |event| {
            let _ = events.send(event);
        },
    );
    (recording.unwrap(), samples, inbox)
}

fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(6);
    while !done() {
        assert!(Instant::now() < until, "{what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
#[ignore = "opens a microphone"]
fn pulling_the_plug_ends_the_recording_with_everything_before_it() {
    let plug = Plug::plug_in(&wired().uid, "speakup-test-pull");
    wait_for("the new input is in the list", || inputs().iter().any(|mic| mic.uid == plug.uid));
    let (recording, samples, events) = record(&plug.uid);
    assert_eq!(events.recv_timeout(Duration::from_secs(5)), Ok(Event::Started));
    std::thread::sleep(Duration::from_millis(400));
    let pulled = Instant::now();
    plug.pull();
    let lost = events.recv_timeout(Duration::from_secs(4)).unwrap();
    println!("{lost:?} after {} ms, {} samples", pulled.elapsed().as_millis(), samples.load(Ordering::Relaxed));
    assert!(matches!(lost, Event::Lost(text) if text.contains("SpeakUp test input")));
    assert!(samples.load(Ordering::Relaxed) > 4_800);
    let stop = Instant::now();
    recording.stop();
    assert!(stop.elapsed() < Duration::from_millis(50));
}

#[test]
#[ignore = "makes an input"]
fn the_list_reports_what_comes_and_goes() {
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let watch = Watch::start(move || {
        count.fetch_add(1, Ordering::Relaxed);
    })
    .unwrap();
    let seen = || calls.load(Ordering::Relaxed);
    let plug = Plug::plug_in(&wired().uid, "speakup-test-watch");
    wait_for("told about the new input", || seen() == 1);
    assert!(inputs().iter().any(|mic| mic.uid == plug.uid && mic.connection == Connection::Virtual));
    plug.pull();
    wait_for("told that it went away", || seen() == 2);
    drop(watch);
    let plug = Plug::plug_in(&wired().uid, "speakup-test-watch-2");
    std::thread::sleep(Duration::from_millis(600));
    plug.pull();
    assert_eq!(seen(), 2, "nothing after it was dropped");
}

#[test]
#[ignore = "opens a microphone"]
fn quick_taps_on_the_key_never_hang() {
    let mic = wired();
    for wait in [0, 1, 5, 20, 60, 150, 0, 0, 0, 30] {
        let (recording, samples, _events) = record(&mic.uid);
        std::thread::sleep(Duration::from_millis(wait));
        let stop = Instant::now();
        recording.stop();
        let (took, count) = (stop.elapsed(), samples.load(Ordering::Relaxed));
        println!("held {wait} ms: {count} samples, stop took {} ms", took.as_millis());
        assert!(took < Duration::from_millis(if count == 0 { 10 } else { 100 }));
        std::thread::sleep(Duration::from_millis(60));
        assert_eq!(samples.load(Ordering::Relaxed), count, "nothing after stop");
    }
}

#[test]
#[ignore = "opens a microphone"]
fn a_recording_is_as_long_as_the_time_it_ran() {
    let (recording, samples, events) = record(&wired().uid);
    assert_eq!(events.recv_timeout(Duration::from_secs(5)), Ok(Event::Started));
    let started = Instant::now();
    std::thread::sleep(Duration::from_secs(4));
    let wanted = started.elapsed().as_secs_f64();
    recording.stop();
    let got = samples.load(Ordering::Relaxed) as f64 / 16_000.0;
    println!("{wanted:.3} s went by, {got:.3} s of sound");
    assert!((got - wanted).abs() < 0.06);
}

/// The list is open while somebody starts to talk.
#[test]
#[ignore = "opens a microphone"]
fn meters_and_a_recording_share_an_input() {
    let mic = wired();
    let levels = Arc::new(AtomicUsize::new(0));
    let count = levels.clone();
    let meters = Meters::start(inputs().into_iter().map(|mic| mic.uid).collect(), move |_, level| {
        assert!((0.0..=1.0).contains(&level));
        count.fetch_add(1, Ordering::Relaxed);
    });
    std::thread::sleep(Duration::from_millis(300));
    let (recording, samples, _events) = record(&mic.uid);
    std::thread::sleep(Duration::from_millis(700));
    drop(meters);
    let before = samples.load(Ordering::Relaxed);
    std::thread::sleep(Duration::from_millis(300));
    recording.stop();
    assert!(samples.load(Ordering::Relaxed) > before + 3_200, "the recording goes on when the meters close");
    println!("{} changes of level", levels.load(Ordering::Relaxed));
}
