//! One recording: from the real time thread through a ring to 16 kHz pieces on a private thread.

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::thread::Thread;
use std::time::{Duration, Instant};

use anyhow::anyhow;
use objc2_core_audio::{AudioConvertHostTimeToNanos, AudioGetCurrentHostTime, AudioObjectID, kAudioDevicePropertyLatency, kAudioDevicePropertyNominalSampleRate};
use rtrb::{Consumer, Producer, RingBuffer};
use speakup_core::Connection;

use crate::convert::Converter;
use crate::device::{channels, connection, find, is_alive, name};
use crate::listen::Listener;
use crate::property::{GLOBAL, INPUT, value};
use crate::stream::{Buffers, Stream, rate};

/// The ring holds this much, in case the private thread has to wait for something.
const RING_SECONDS: usize = 8;
/// But never more than 32 MB, for studio devices with many channels.
const RING_SAMPLES: usize = 8 << 20;
const MAX_CHANNELS: usize = 32;
const BLOCKS: usize = 4096;
/// How often the private thread looks for new sound.
const LOOK: Duration = Duration::from_millis(8);
/// How often it asks whether the device is still there.
const CHECK: Duration = Duration::from_millis(250);
/// No sound for this long means the input is lost.
const SILENT_FOR: Duration = Duration::from_secs(2);
/// Sound needs this long through the air from a headset or a phone, and CoreAudio does not count it.
const RADIO: Duration = Duration::from_millis(120);
/// After `stop`, the sound made until then is still on its way. Nobody waits longer than this for it.
const TAIL: Duration = Duration::from_millis(300);
/// Longer than any device needs to close. Better to leave a thread behind than to freeze the caller.
const CLOSING: Duration = Duration::from_secs(4);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// The first real sound arrived.
    Started,
    /// The input went away or stopped giving sound. Everything it gave was handed over before. The text can be shown.
    Lost(String),
}

/// 16 kHz mono in pieces of about 20 ms, on a private thread, never on the real time audio thread.
///
/// `start` returns before the microphone is on. `Event::Started` comes with the first sound, and no sound is handed
/// over before it. After `Event::Lost` nothing more comes. Dropping it is the same as `stop`.
///
/// A built in microphone that gives nothing but digital silence for two seconds counts as lost: that is what it does
/// while the lid is closed. Other inputs may be silent on purpose, such as a headset with a mute button.
pub struct Recording {
    phase: Arc<Phase>,
    thread: Thread,
    done: Receiver<()>,
}

impl Recording {
    /// Fails at once if there is no such input. An input that will not turn on is reported as `Event::Lost`.
    pub fn start(uid: &str, on_audio: impl FnMut(&[f32]) + Send + 'static, on_event: impl Fn(Event) + Send + Sync + 'static) -> anyhow::Result<Recording> {
        let device = find(uid).ok_or_else(|| anyhow!("This microphone is not connected. Connect it or choose another one."))?;
        let rate = rate(device).ok_or_else(|| anyhow!("This microphone does not answer. Connect it again or choose another one."))?;
        let (feed, ring) = ring(rate, channels(device) as usize);
        let stream = Stream::open(device, feed.into_call())?;
        let worker = Worker {
            device,
            name: name(device).unwrap_or_else(|| "The microphone".into()),
            connection: connection(device),
            ring,
            converter: Converter::new(rate, on_audio),
            on_event,
        };
        let phase = Arc::new(Phase(AtomicU8::new(OPENING)));
        let (finished, done) = channel::<()>();
        let shared = phase.clone();
        let thread = std::thread::Builder::new().name("microphone".into()).spawn(move || {
            let _finished = finished;
            important();
            worker.run(stream, &shared);
        })?;
        Ok(Recording { phase, thread: thread.thread().clone(), done })
    }

    /// Stops, and returns only after the last samples were handed over. Everything said before the call is in them.
    /// Takes about 20 ms, with a wireless microphone 150 ms, and no time at all when there was no sound yet. After it no
    /// callback runs any more.
    pub fn stop(self) {
        drop(self);
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        let had_sound = self.phase.stop();
        self.thread.unpark();
        if !had_sound {
            // A headset may need another second to open. It closes by itself, and nobody has to wait for that.
            return;
        }
        // Called from inside `on_audio` or `on_event`, waiting for that same thread would never end.
        if std::thread::current().id() != self.thread.id() && self.done.recv_timeout(CLOSING) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
            log::warn!("the microphone takes too long to close, going on without it");
        }
    }
}

/// No rate change is waiting.
const NO_CHANGE: u64 = u64::MAX;

const OPENING: u8 = 0;
const REPORTING: u8 = 1;
const STOPPED: u8 = 2;

/// Decides between the private thread and `stop` who came first. Callbacks only run after `report` said yes.
struct Phase(AtomicU8);

impl Phase {
    /// Before the first callback. No means that somebody stopped already.
    fn report(&self) -> bool {
        self.0.compare_exchange(OPENING, REPORTING, Ordering::AcqRel, Ordering::Acquire) != Err(STOPPED)
    }

    /// Says whether there can have been callbacks, which then have to be waited for.
    fn stop(&self) -> bool {
        self.0.swap(STOPPED, Ordering::AcqRel) == REPORTING
    }

    fn is_stopped(&self) -> bool {
        self.0.load(Ordering::Acquire) == STOPPED
    }
}

/// One call of the real time thread. Its samples are in the other ring, interleaved.
#[derive(Clone, Copy)]
pub struct Block {
    pub frames: usize,
    pub channels: usize,
    pub host_time: u64,
    pub sample_time: f64,
}

/// The real time end of the ring.
struct Feed {
    samples: Producer<f32>,
    blocks: Producer<Block>,
    dropped: Arc<AtomicU64>,
    pushed: Arc<AtomicU64>,
}

/// The other end, on the private thread.
struct Ring {
    samples: Consumer<f32>,
    blocks: Consumer<Block>,
    dropped: Arc<AtomicU64>,
    /// How many blocks the real time thread put in, and how many came out here. A rate change sits between two.
    pushed: Arc<AtomicU64>,
    popped: u64,
    scratch: Vec<f32>,
}

fn ring(rate: f64, channels: usize) -> (Feed, Ring) {
    let (samples, samples_out) = RingBuffer::new((rate as usize * channels.clamp(1, MAX_CHANNELS) * RING_SECONDS).min(RING_SAMPLES));
    let (blocks, blocks_out) = RingBuffer::new(BLOCKS);
    let (dropped, pushed) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
    let feed = Feed { samples, blocks, dropped: dropped.clone(), pushed: pushed.clone() };
    (feed, Ring { samples: samples_out, blocks: blocks_out, dropped, pushed, popped: 0, scratch: Vec::new() })
}

impl Feed {
    fn into_call(mut self) -> impl FnMut(&Buffers) + Send + 'static {
        move |buffers| {
            let (frames, channels) = (buffers.frames(), buffers.channels());
            if channels <= MAX_CHANNELS {
                self.push(Block { frames, channels, host_time: buffers.host_time, sample_time: buffers.sample_time }, buffers.interleaved());
            } else {
                let first = buffers.interleaved().enumerate().filter(|(i, _)| i % channels < MAX_CHANNELS).map(|(_, sample)| sample);
                self.push(Block { frames, channels: MAX_CHANNELS, host_time: buffers.host_time, sample_time: buffers.sample_time }, first);
            }
        }
    }

    /// No locks and no memory in here. A full ring loses this block, never the order of the others.
    fn push(&mut self, block: Block, samples: impl Iterator<Item = f32>) {
        let count = block.frames * block.channels;
        if count == 0 {
            return;
        }
        if self.blocks.is_full() {
            self.dropped.fetch_add(1, Ordering::Relaxed);
            return;
        }
        let Ok(chunk) = self.samples.write_chunk_uninit(count) else {
            self.dropped.fetch_add(1, Ordering::Relaxed);
            return;
        };
        chunk.fill_from_iter(samples);
        // The samples are in the ring before the block that announces them.
        if self.blocks.push(block).is_ok() {
            self.pushed.fetch_add(1, Ordering::Release);
        }
    }
}

impl Ring {
    fn next(&mut self) -> Option<(Block, &[f32])> {
        self.next_until(NO_CHANGE)
    }

    /// Only the blocks that came in before block number `until`.
    fn next_until(&mut self, until: u64) -> Option<(Block, &[f32])> {
        if self.popped >= until {
            return None;
        }
        let block = self.blocks.pop().ok()?;
        self.popped += 1;
        self.scratch.resize(block.frames * block.channels, 0.0);
        self.samples.pop_entire_slice(&mut self.scratch).ok()?;
        Some((block, &self.scratch))
    }
}

struct Worker<A, E> {
    device: AudioObjectID,
    name: String,
    connection: Connection,
    ring: Ring,
    converter: Converter<A>,
    on_event: E,
}

impl<A: FnMut(&[f32]), E: Fn(Event)> Worker<A, E> {
    fn run(mut self, stream: Stream, phase: &Phase) {
        let mut started = false;
        let lost = self.listen(stream, phase, &mut started);
        // The microphone is off now. What is still in the ring belongs to the recording.
        if started {
            while let Some((block, samples)) = self.ring.next() {
                self.converter.push(&block, samples);
            }
            self.converter.finish();
        }
        let dropped = self.ring.dropped.load(Ordering::Relaxed);
        if dropped > 0 {
            log::warn!("{}: {dropped} pieces of sound were lost, the Mac was too busy", self.name);
        }
        if let Some(text) = lost
            && (started || phase.report())
        {
            log::warn!("{text}");
            (self.on_event)(Event::Lost(text));
        }
    }

    /// Until `stop`, or until the input is lost: then with the reason. Turns the microphone off at the end.
    fn listen(&mut self, stream: Stream, phase: &Phase, started: &mut bool) -> Option<String> {
        // Bluetooth headsets change their sample rate while they open.
        // The blocks already in the ring then were recorded at the old rate: the listener notes how many there were.
        let changed = Arc::new(AtomicU64::new(NO_CHANGE));
        let (flag, pushed, worker) = (changed.clone(), self.ring.pushed.clone(), std::thread::current());
        let _listener = Listener::new(self.device, kAudioDevicePropertyNominalSampleRate, GLOBAL, move || {
            // A second change before the first was seen keeps the earlier mark, so no old block gets the new rate.
            let _ = flag.compare_exchange(NO_CHANGE, pushed.load(Ordering::Acquire), Ordering::AcqRel, Ordering::Acquire);
            worker.unpark();
        });
        let turned_on = turn_on(stream);
        let slow = self.is_wireless();
        let built_in = self.connection == Connection::BuiltIn;
        // Digital silence is what a headset sends while it connects. Some inputs never send anything else.
        let patience = Duration::from_secs(if slow { 3 } else { 1 });
        let mut limit = Duration::from_secs(if slow { 10 } else { 5 });
        let opened = Instant::now();
        let (mut heard, mut checked) = (opened, opened);
        // Once the first samples are here: since when, and when the last one was that is not digital silence.
        let mut first = None;
        let mut sounded = opened;
        loop {
            if let Ok(Err(error)) = turned_on.result.try_recv() {
                return Some(if is_alive(self.device) { format!("{}: {error}", self.name) } else { self.gone() });
            }
            let change = changed.swap(NO_CHANGE, Ordering::AcqRel);
            // First what came at the old rate, then the new rate, then the rest.
            for until in [change, NO_CHANGE] {
                if until == NO_CHANGE && change != NO_CHANGE {
                    self.follow_rate();
                }
                while let Some((block, samples)) = self.ring.next_until(until) {
                    (heard, limit) = (Instant::now(), SILENT_FOR);
                    let first = *first.get_or_insert(heard);
                    let sound = samples.iter().any(|s| *s != 0.0);
                    sounded = if sound { heard } else { sounded.max(first) };
                    if !*started && (sound || (first.elapsed() > patience && !built_in)) {
                        if !phase.report() {
                            return None;
                        }
                        *started = true;
                        (self.on_event)(Event::Started);
                    }
                    if *started {
                        self.converter.push(&block, samples);
                    }
                }
            }
            if phase.is_stopped() {
                if *started {
                    self.tail();
                }
                return None;
            }
            if built_in && heard > sounded + SILENT_FOR {
                return Some(format!("{} gives no sound. Open the lid and check the input volume, or choose another microphone.", self.name));
            }
            if checked.elapsed() > CHECK {
                checked = Instant::now();
                if !is_alive(self.device) {
                    return Some(self.gone());
                }
                self.follow_rate();
            }
            if heard.elapsed() > limit {
                return Some(format!("{} stopped giving sound. Connect it again or choose another microphone.", self.name));
            }
            std::thread::park_timeout(LOOK);
        }
    }

    fn is_wireless(&self) -> bool {
        matches!(self.connection, Connection::Bluetooth | Connection::Phone)
    }

    /// From the mouth to the time CoreAudio writes on a sample.
    fn delay(&self) -> Duration {
        let frames = value::<u32>(self.device, kAudioDevicePropertyLatency, INPUT).unwrap_or(0);
        let device = Duration::from_nanos(self.converter.nanos(frames as usize)).min(RADIO);
        if self.is_wireless() { device.max(RADIO) } else { device }
    }

    fn gone(&self) -> String {
        format!("{} was disconnected. Connect it again or choose another microphone.", self.name)
    }

    fn follow_rate(&mut self) {
        if let Some(rate) = rate(self.device) {
            self.converter.set_rate(rate);
        }
    }

    /// The last word is still on its way through the device when somebody lets go of the key.
    fn tail(&mut self) {
        let asked = nanos(unsafe { AudioGetCurrentHostTime() }) + self.delay().as_nanos() as u64;
        let until = Instant::now() + TAIL;
        while Instant::now() < until {
            while let Some((block, samples)) = self.ring.next() {
                self.converter.push(&block, samples);
                if block.host_time != 0 && nanos(block.host_time) + self.converter.nanos(block.frames) >= asked {
                    return;
                }
            }
            std::thread::park_timeout(Duration::from_millis(2));
        }
    }
}

/// An input that is on or about to be. Dropping it turns it off again.
struct TurnedOn {
    result: Receiver<anyhow::Result<()>>,
    _stream: Arc<Stream>,
}

/// On a thread of its own, because a headset that does not answer can hold it up for as long as it likes.
fn turn_on(stream: Stream) -> TurnedOn {
    let stream = Arc::new(stream);
    let (answer, result) = channel();
    let (opening, report) = (stream.clone(), answer.clone());
    let thread = std::thread::Builder::new().name("microphone opening".into()).spawn(move || {
        important();
        let result = opening.start();
        // Before the answer, so that the recording is the one that turns the microphone off.
        drop(opening);
        let _ = report.send(result);
    });
    if let Err(error) = thread {
        let _ = answer.send(Err(error.into()));
    }
    TurnedOn { result, _stream: stream }
}

pub fn nanos(host_time: u64) -> u64 {
    unsafe { AudioConvertHostTimeToNanos(host_time) }
}

/// Asks macOS to run this thread promptly even when the Mac is busy with something else.
fn important() {
    unsafe { libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_USER_INTERACTIVE, 0) };
}

/// What runs on the real time thread, for the test that watches it.
#[cfg(test)]
pub fn real_time_call(rate: f64, channels: usize) -> impl FnMut(&Buffers) {
    let (feed, ring) = ring(rate, channels);
    std::mem::forget(ring);
    feed.into_call()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(frames: usize, channels: usize) -> Block {
        Block { frames, channels, host_time: 0, sample_time: 0.0 }
    }

    #[test]
    fn the_ring_keeps_every_sample_in_order_under_load() {
        let (mut feed, mut ring) = ring(48_000.0, 2);
        let writer = std::thread::spawn(move || {
            let mut next = 0u32;
            for round in 0..20_000usize {
                // Device buffers of any size, far faster than real time.
                let frames = 1 + round * 37 % 700;
                while feed.samples.slots() < frames * 2 || feed.blocks.is_full() {
                    std::thread::yield_now();
                }
                feed.push(block(frames, 2), (0..frames * 2).map(|i| ((next + i as u32) % 1_000_003) as f32));
                next += frames as u32 * 2;
            }
            (next, feed.dropped.load(Ordering::Relaxed))
        });
        let mut got = 0u32;
        while !(writer.is_finished() && ring.blocks.is_empty()) {
            while let Some((block, samples)) = ring.next() {
                assert_eq!(samples.len(), block.frames * block.channels);
                for sample in samples {
                    assert_eq!(*sample, (got % 1_000_003) as f32);
                    got += 1;
                }
            }
        }
        assert_eq!(writer.join().unwrap(), (got, 0));
    }

    #[test]
    fn a_full_ring_loses_whole_blocks_and_says_so() {
        let (mut feed, mut ring) = ring(1_000.0, 1);
        for round in 0..20 {
            feed.push(block(500, 1), std::iter::repeat_n(round as f32, 500));
        }
        assert_eq!(ring.dropped.load(Ordering::Relaxed), 4);
        for round in 0..16 {
            let (_, samples) = ring.next().unwrap();
            assert!(samples.len() == 500 && samples.iter().all(|s| *s == round as f32));
        }
        assert!(ring.next().is_none());
    }

    /// A fake headset: 300 ms at 48 kHz, then it says 16 kHz while those blocks still wait in the ring, then 300 ms
    /// at 16 kHz. Every block must be read at the rate it was recorded at, so out come 600 ms at 16 kHz.
    #[test]
    fn a_rate_change_reads_the_old_blocks_at_the_old_rate() {
        let (mut feed, mut ring) = ring(48_000.0, 1);
        let out = std::cell::Cell::new(0usize);
        let mut converter = Converter::new(48_000.0, |piece: &[f32]| out.set(out.get() + piece.len()));
        for _ in 0..3 {
            feed.push(block(4_800, 1), std::iter::repeat_n(0.1, 4_800));
        }
        // What the rate listener notes when the headset says it changed.
        let mark = feed.pushed.load(Ordering::Acquire);
        for _ in 0..3 {
            feed.push(block(1_600, 1), std::iter::repeat_n(0.1, 1_600));
        }
        while let Some((block, samples)) = ring.next_until(mark) {
            converter.push(&block, samples);
        }
        converter.set_rate(16_000.0);
        while let Some((block, samples)) = ring.next() {
            converter.push(&block, samples);
        }
        converter.finish();
        let got = out.get();
        assert!(got.abs_diff(9_600) <= 32, "got {got} samples at 16 kHz, said were 9600");
    }

    #[test]
    fn stop_waits_only_when_there_was_something_to_hand_over() {
        let phase = || Phase(AtomicU8::new(OPENING));
        let early = phase();
        assert!(!early.stop() && early.is_stopped());
        assert!(!early.report(), "no callback after an early stop");
        let normal = phase();
        assert!(normal.report() && normal.report() && !normal.is_stopped());
        assert!(normal.stop() && normal.is_stopped());
    }

    #[test]
    fn an_unknown_input_fails_at_once_and_says_what_to_do() {
        let error = Recording::start("no such microphone", |_| {}, |_| {}).err().unwrap().to_string();
        assert!(error.contains("choose another one"), "{error}");
    }
}
