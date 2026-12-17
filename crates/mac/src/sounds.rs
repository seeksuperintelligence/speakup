//! Three very soft ticks, made here instead of shipped as files.

use std::ffi::c_void;
use std::ptr::{NonNull, null, null_mut};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tick {
    Start,
    Stop,
    Cancel,
}

const RATE: f32 = 48_000.;
/// The tick itself, and the way through the hardware, which is long for Bluetooth.
const HEARD: Duration = Duration::from_millis(600);

/// One tick, mono. A sine with a quick start and a fast decay sounds like a fingertip on wood.
fn render(tick: Tick) -> Vec<f32> {
    // Pitch in Hz, how fast it dies away in seconds, and how loud. Low tones need more to be heard.
    let (pitch, decay, volume) = match tick {
        Tick::Start => (1175., 0.016, 0.055),
        Tick::Stop => (880., 0.018, 0.060),
        Tick::Cancel => (440., 0.022, 0.075),
    };
    let len = decay * 8.;
    (0..(len * RATE) as usize)
        .map(|i| {
            let t = i as f32 / RATE;
            // Both ends reach zero smoothly. A jump would be heard as a click.
            let rise = (t / 0.002).min(1.);
            let fall = ((len - t) / 0.01).min(1.);
            let tone = (std::f32::consts::TAU * pitch * t).sin() + 0.18 * (std::f32::consts::TAU * pitch * 2. * t).sin();
            tone * (-t / decay).exp() * rise * fall * volume
        })
        .collect()
}

/// Plays on the Mac's output, from its own thread, so that nobody waits for the sound hardware.
pub struct Sounds {
    ticks: Sender<Tick>,
}

impl Default for Sounds {
    fn default() -> Self {
        Self::new()
    }
}

impl Sounds {
    pub fn new() -> Self {
        let (ticks, inbox) = channel();
        let player = std::thread::Builder::new().name("sounds".into()).spawn(move || {
            let [start, stop, cancel] = [Tick::Start, Tick::Stop, Tick::Cancel].map(render);
            // The queue of the last tick stays until it was heard, but never makes the next tick wait.
            let mut playing: Option<Queue> = None;
            loop {
                let next = match playing {
                    Some(_) => inbox.recv_timeout(HEARD),
                    None => inbox.recv().map_err(|_| RecvTimeoutError::Disconnected),
                };
                let samples = match next {
                    Ok(Tick::Start) => &start,
                    Ok(Tick::Stop) => &stop,
                    Ok(Tick::Cancel) => &cancel,
                    Err(RecvTimeoutError::Timeout) => {
                        playing = None;
                        continue;
                    }
                    Err(RecvTimeoutError::Disconnected) => return,
                };
                playing = Queue::play(samples).map_err(|code| log::warn!("a tick could not be played: {code}")).ok();
            }
        });
        if let Err(error) = player {
            log::warn!("no sounds: {error}");
        }
        Sounds { ticks }
    }

    /// Returns at once.
    pub fn play(&self, tick: Tick) {
        let _ = self.ticks.send(tick);
    }
}

/// AudioStreamBasicDescription
#[repr(C)]
struct Format {
    rate: f64,
    id: u32,
    flags: u32,
    bytes_per_packet: u32,
    frames_per_packet: u32,
    bytes_per_frame: u32,
    channels: u32,
    bits: u32,
    reserved: u32,
}

/// The beginning of AudioQueueBuffer. The fields after these are not used.
#[repr(C)]
struct Buffer {
    capacity: u32,
    data: NonNull<c_void>,
    size: u32,
}

#[link(name = "AudioToolbox", kind = "framework")]
unsafe extern "C" {
    fn AudioQueueNewOutput(format: *const Format, done: extern "C" fn(*mut c_void, *mut c_void, *mut Buffer), user: *mut c_void, run_loop: *const c_void, mode: *const c_void, flags: u32, queue: *mut *mut c_void) -> i32;
    fn AudioQueueAllocateBuffer(queue: *mut c_void, bytes: u32, buffer: *mut *mut Buffer) -> i32;
    fn AudioQueueEnqueueBuffer(queue: *mut c_void, buffer: *mut Buffer, packets: u32, descriptions: *const c_void) -> i32;
    fn AudioQueueStart(queue: *mut c_void, at: *const c_void) -> i32;
    fn AudioQueueDispose(queue: *mut c_void, now: u8) -> i32;
}

extern "C" fn played(_: *mut c_void, _: *mut c_void, _: *mut Buffer) {}

/// An audio queue with one tick in it. There is a new one for every tick: it goes to the output that
/// is the Mac's default right now, and the sound hardware may sleep in between.
struct Queue(*mut c_void);

impl Queue {
    fn play(samples: &[f32]) -> Result<Queue, i32> {
        let check = |code: i32| if code == 0 { Ok(()) } else { Err(code) };
        let format = Format {
            rate: RATE as f64,
            id: u32::from_be_bytes(*b"lpcm"),
            flags: 1 | 8, // float, packed
            bytes_per_packet: 4,
            frames_per_packet: 1,
            bytes_per_frame: 4,
            channels: 1,
            bits: 32,
            reserved: 0,
        };
        let bytes = size_of_val(samples) as u32;
        let (mut queue, mut buffer) = (null_mut(), null_mut());
        // SAFETY: the buffer is as large as the samples, and the queue lives until `drop`.
        unsafe {
            check(AudioQueueNewOutput(&format, played, null_mut(), null(), null(), 0, &mut queue))?;
            let queue = Queue(queue);
            check(AudioQueueAllocateBuffer(queue.0, bytes, &mut buffer))?;
            (*buffer).data.cast::<f32>().copy_from_nonoverlapping(NonNull::from(samples).cast(), samples.len());
            (*buffer).size = bytes;
            check(AudioQueueEnqueueBuffer(queue.0, buffer, 0, null()))?;
            check(AudioQueueStart(queue.0, null()))?;
            Ok(queue)
        }
    }
}

impl Drop for Queue {
    fn drop(&mut self) {
        unsafe { AudioQueueDispose(self.0, 1) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ticks_are_short_soft_and_without_a_click() {
        for tick in [Tick::Start, Tick::Stop, Tick::Cancel] {
            let samples = render(tick);
            let peak = samples.iter().fold(0f32, |peak, s| peak.max(s.abs()));
            assert!((0.02..0.08).contains(&peak), "{tick:?} peak {peak}");
            assert!(samples.len() as f32 / RATE < 0.2);
            assert!(samples[0].abs() < 1e-4 && samples[samples.len() - 1].abs() < 1e-4);
            // The loudest part is over quickly, and nothing hangs on.
            let half = samples.len() / 2;
            let power = |part: &[f32]| part.iter().map(|s| s * s).sum::<f32>();
            assert!(power(&samples[half..]) < power(&samples[..half]) * 0.01);
        }
    }

    #[test]
    fn start_is_the_highest_and_cancel_the_lowest() {
        let crossings = |tick| render(tick)[..960].windows(2).filter(|w| w[0] < 0. && w[1] >= 0.).count();
        assert!(crossings(Tick::Start) > crossings(Tick::Stop) && crossings(Tick::Stop) > crossings(Tick::Cancel));
    }
}
