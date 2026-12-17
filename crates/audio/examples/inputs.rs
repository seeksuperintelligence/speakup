//! Lists the inputs and opens each one that is not Bluetooth for 300 ms. Prints how many samples came, and nothing
//! about what was heard. Nothing is stored.
//!
//! `cargo run -p speakup-audio --example inputs`, with `bluetooth` behind it to open those too.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use speakup_audio::{Event, Meters, Recording, inputs};
use speakup_core::Connection;

fn main() -> anyhow::Result<()> {
    let bluetooth = std::env::args().any(|arg| arg == "bluetooth");
    let mics = inputs();
    for mic in &mics {
        println!("{} ({}, {}){}", mic.name, mic.connection.label(), mic.uid, if mic.is_default { ", used by the Mac" } else { "" });
        if matches!(mic.connection, Connection::Bluetooth | Connection::Phone) && !bluetooth {
            println!("  not opened");
            continue;
        }
        let (samples, pieces) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let (started, wait) = std::sync::mpsc::channel();
        let began = Instant::now();
        let (count, calls) = (samples.clone(), pieces.clone());
        let recording = Recording::start(
            &mic.uid,
            move |piece| {
                count.fetch_add(piece.len(), Ordering::Relaxed);
                calls.fetch_add(1, Ordering::Relaxed);
            },
            move |event| {
                let _ = started.send(event);
            },
        )?;
        match wait.recv_timeout(Duration::from_secs(10))? {
            Event::Started => println!("  first sound after {} ms", began.elapsed().as_millis()),
            Event::Lost(why) => println!("  lost: {why}"),
        }
        let sound = Instant::now();
        std::thread::sleep(Duration::from_millis(300));
        let stop = Instant::now();
        recording.stop();
        println!(
            "  {} samples in {} pieces over {} ms, stop took {} ms",
            samples.load(Ordering::Relaxed),
            pieces.load(Ordering::Relaxed),
            sound.elapsed().as_millis(),
            stop.elapsed().as_millis()
        );
    }
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let meters = Meters::start(mics.into_iter().map(|mic| mic.uid).collect(), move |_, _| {
        count.fetch_add(1, Ordering::Relaxed);
    });
    std::thread::sleep(Duration::from_millis(700));
    drop(meters);
    println!("meters: {} changes in 700 ms", calls.load(Ordering::Relaxed));
    Ok(())
}
