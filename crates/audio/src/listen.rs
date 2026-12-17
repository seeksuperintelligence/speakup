//! Being told when something about the sound devices changes.

use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::time::Duration;

use objc2_core_audio::{
    AudioObjectAddPropertyListener, AudioObjectID, AudioObjectPropertyAddress, AudioObjectPropertyScope, AudioObjectPropertySelector,
    AudioObjectRemovePropertyListener, kAudioHardwarePropertyDefaultInputDevice, kAudioHardwarePropertyDevices, kAudioHardwarePropertyServiceRestarted,
};

use crate::device::{SYSTEM, inputs};
use crate::property::{GLOBAL, address};

/// One plugged in headset sends several notes. The list is read once they stop coming.
const SETTLE: Duration = Duration::from_millis(120);
/// Some devices show up first and get their input a moment later, so the list is read once more.
const SECOND_LOOK: Duration = Duration::from_millis(1200);

type Call = Arc<dyn Fn() + Send + Sync>;

/// CoreAudio may still call a listener while it is being removed. So it only gets a number, never a pointer to
/// something that could be gone by then.
static CALLS: LazyLock<Mutex<HashMap<usize, Call>>> = LazyLock::new(Default::default);
static NEXT: AtomicUsize = AtomicUsize::new(1);

/// Calls a function, on a thread of CoreAudio, whenever one property changes. Stops when dropped.
pub struct Listener {
    object: AudioObjectID,
    address: AudioObjectPropertyAddress,
    number: usize,
}

impl Listener {
    pub fn new(object: AudioObjectID, selector: AudioObjectPropertySelector, scope: AudioObjectPropertyScope, call: impl Fn() + Send + Sync + 'static) -> Option<Self> {
        let listener = Self { object, address: address(selector, scope), number: NEXT.fetch_add(1, Ordering::Relaxed) };
        calls(|calls| calls.insert(listener.number, Arc::new(call)));
        let status = unsafe { AudioObjectAddPropertyListener(object, NonNull::from(&listener.address), Some(changed), listener.number as *mut c_void) };
        (status == 0).then_some(listener)
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        unsafe { AudioObjectRemovePropertyListener(self.object, NonNull::from(&self.address), Some(changed), self.number as *mut c_void) };
        // Dropped outside the lock: the function may own another listener.
        let call = calls(|calls| calls.remove(&self.number));
        drop(call);
    }
}

fn calls<T>(with: impl FnOnce(&mut HashMap<usize, Call>) -> T) -> T {
    with(&mut CALLS.lock().unwrap_or_else(PoisonError::into_inner))
}

unsafe extern "C-unwind" fn changed(_: AudioObjectID, _: u32, _: NonNull<AudioObjectPropertyAddress>, number: *mut c_void) -> i32 {
    let call = calls(|calls| calls.get(&(number as usize)).cloned());
    if let Some(call) = call {
        call();
    }
    0
}

/// Calls `changed` (any thread) when an input comes or goes or the Mac's default changes. Stops when dropped.
///
/// Headphones without a microphone and other news that does not touch the list of inputs stay quiet.
pub struct Watch {
    _listeners: Vec<Listener>,
    _notes: Sender<()>,
}

impl Watch {
    pub fn start(changed: impl Fn() + Send + Sync + 'static) -> anyhow::Result<Watch> {
        let (notes, inbox) = channel::<()>();
        let listeners: Option<Vec<Listener>> =
            [kAudioHardwarePropertyDevices, kAudioHardwarePropertyDefaultInputDevice, kAudioHardwarePropertyServiceRestarted]
                .into_iter()
                .map(|selector| {
                    let notes = Mutex::new(notes.clone());
                    Listener::new(SYSTEM, selector, GLOBAL, move || {
                        let _ = notes.lock().unwrap_or_else(PoisonError::into_inner).send(());
                    })
                })
                .collect();
        let listeners = listeners.ok_or_else(|| anyhow::anyhow!("macOS does not report changes to the microphones. Restart the Mac if the list stays old."))?;
        let mut known = inputs();
        std::thread::Builder::new().name("microphone list".into()).spawn(move || {
            let mut look = move || {
                let now = inputs();
                if now != known {
                    known = now;
                    changed();
                }
            };
            // Ends when the Watch and its listeners are gone, because then nobody can send any more.
            while inbox.recv().is_ok() {
                let mut wait = SETTLE;
                loop {
                    match inbox.recv_timeout(wait) {
                        Ok(()) => wait = SETTLE,
                        Err(RecvTimeoutError::Timeout) => {
                            look();
                            if wait == SECOND_LOOK {
                                break;
                            }
                            wait = SECOND_LOOK;
                        }
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                }
            }
        })?;
        Ok(Watch { _listeners: listeners, _notes: notes })
    }
}
