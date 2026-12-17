//! Levels of several inputs at once, for the list of microphones.

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::time::Duration;

use speakup_core::Connection;

use crate::device::{connection, find};
use crate::level::from_power;
use crate::stream::{Buffers, Stream};

/// 20 times a second.
const TICK: Duration = Duration::from_millis(50);
/// What is left of a level after one tick of silence, so the meter falls instead of flickering.
const FALL: f32 = 0.72;

/// Levels of several inputs at once, about 20 times a second, until it is dropped. `on_level` runs on a private thread
/// and is only called when a level changed. Inputs that cannot be opened stay at 0, so they are never reported.
///
/// **Bluetooth inputs and iPhones are not opened, unless one is the only uid given.** A Bluetooth headset switches its
/// music to telephone quality while its microphone is open, and an iPhone lights up and stops what it is doing. Just
/// looking at a list must not do that. So give all uids for the list, and a single one for the input somebody chose.
///
/// Opening an input makes macOS ask for the microphone if it has not asked yet, so check the permission first.
pub struct Meters {
    _stop: Sender<()>,
}

struct Meter {
    uid: String,
    /// The loudest moment since the last tick, as the bits of a positive float. Those sort like the floats.
    power: Arc<AtomicU32>,
    shown: f32,
    _stream: Stream,
}

impl Meters {
    pub fn start(uids: Vec<String>, on_level: impl Fn(&str, f32) + Send + Sync + 'static) -> Meters {
        let (stop, stopped) = channel::<()>();
        let (opened, meters) = channel::<Meter>();
        let mut seen = HashSet::new();
        let uids: Vec<String> = uids.into_iter().filter(|uid| seen.insert(uid.clone())).collect();
        let alone = uids.len() == 1;
        for uid in uids {
            let opened = opened.clone();
            // Each on its own thread: a slow device must not hold up the others. If the meters are gone before the
            // device is open, sending fails and that closes it again.
            spawn("microphone opening", move || {
                if let Some(meter) = open(uid, alone) {
                    let _ = opened.send(meter);
                }
            });
        }
        spawn("microphone levels", move || {
            let mut open: Vec<Meter> = Vec::new();
            while let Err(RecvTimeoutError::Timeout) = stopped.recv_timeout(TICK) {
                open.extend(meters.try_iter());
                for meter in &mut open {
                    let now = from_power(f32::from_bits(meter.power.swap(0, Ordering::Relaxed)));
                    let level = settle(meter.shown, now);
                    if level != meter.shown {
                        meter.shown = level;
                        on_level(&meter.uid, level);
                    }
                }
            }
        });
        Meters { _stop: stop }
    }
}

/// Up at once, down step by step, and really 0 in the end.
fn settle(shown: f32, now: f32) -> f32 {
    let level = now.max(shown * FALL);
    if level < 0.01 { 0.0 } else { level }
}

fn may_open(connection: Connection, alone: bool) -> bool {
    alone || !matches!(connection, Connection::Bluetooth | Connection::Phone)
}

fn open(uid: String, alone: bool) -> Option<Meter> {
    let device = find(&uid).filter(|&device| may_open(connection(device), alone))?;
    let power = Arc::new(AtomicU32::new(0));
    let cell = power.clone();
    let stream = Stream::open(device, move |buffers: &Buffers| {
        cell.fetch_max(buffers.power().max(0.0).to_bits(), Ordering::Relaxed);
    });
    match stream.and_then(|stream| stream.start().map(|()| stream)) {
        Ok(stream) => Some(Meter { uid, power, shown: 0.0, _stream: stream }),
        Err(error) => {
            log::warn!("no level for {uid}: {error}");
            None
        }
    }
}

fn spawn(name: &str, work: impl FnOnce() + Send + 'static) {
    if let Err(error) = std::thread::Builder::new().name(name.into()).spawn(work) {
        log::warn!("could not start the thread \"{name}\": {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looking_at_the_list_leaves_headsets_and_phones_alone() {
        for connection in [Connection::Bluetooth, Connection::Phone] {
            assert!(!may_open(connection, false));
            assert!(may_open(connection, true));
        }
        for connection in [Connection::BuiltIn, Connection::Usb, Connection::Wired, Connection::Virtual] {
            assert!(may_open(connection, false));
        }
    }

    #[test]
    fn a_level_rises_at_once_and_falls_to_nothing() {
        assert_eq!(settle(0.1, 0.8), 0.8);
        let mut level = 0.8;
        let mut ticks = 0;
        while level > 0.0 {
            let next = settle(level, 0.0);
            assert!(next < level);
            (level, ticks) = (next, ticks + 1);
        }
        assert!((8..20).contains(&ticks), "{ticks} ticks");
    }

    #[test]
    fn unknown_inputs_are_no_problem() {
        let meters = Meters::start(vec!["no such microphone".into()], |_, _| panic!("there is nothing to report"));
        std::thread::sleep(Duration::from_millis(150));
        drop(meters);
    }
}
