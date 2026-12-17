//! One opened input. CoreAudio calls a function on its real time thread with every buffer.

use std::ffi::c_void;
use std::ptr::NonNull;

use anyhow::{anyhow, bail};
use objc2_core_audio::{
    AudioDeviceCreateIOProcID, AudioDeviceDestroyIOProcID, AudioDeviceIOProcID, AudioDeviceStart, AudioDeviceStop, AudioObjectID, AudioObjectSetPropertyData,
    kAudioDevicePropertyIOProcStreamUsage, kAudioDevicePropertyNominalSampleRate, kAudioDevicePropertyStreams, kAudioObjectPropertyScopeOutput,
    kAudioStreamPropertyVirtualFormat,
};
use objc2_core_audio_types::{
    AudioBuffer, AudioBufferList, AudioStreamBasicDescription, AudioTimeStamp, AudioTimeStampFlags, kAudioFormatFlagIsFloat, kAudioFormatLinearPCM,
};

use crate::property::{GLOBAL, INPUT, address, list, value};

/// What CoreAudio hands over in one call. Every buffer is one stream of the device with interleaved channels.
pub struct Buffers<'a> {
    buffers: &'a [AudioBuffer],
    /// When the first sample was recorded, in the clock of the Mac. 0 if unknown.
    pub host_time: u64,
    /// The number of the first sample in the clock of the device.
    pub sample_time: f64,
}

impl Buffers<'_> {
    fn streams(&self) -> impl Iterator<Item = (&[f32], usize)> {
        self.buffers.iter().filter(|buffer| !buffer.mData.is_null() && buffer.mNumberChannels > 0).map(|buffer| {
            let samples = buffer.mDataByteSize as usize / size_of::<f32>();
            // `Stream::open` made sure that the samples are 32 bit floats.
            (unsafe { std::slice::from_raw_parts(buffer.mData.cast::<f32>().cast_const(), samples) }, buffer.mNumberChannels as usize)
        })
    }

    pub fn channels(&self) -> usize {
        self.streams().map(|(_, channels)| channels).sum()
    }

    pub fn frames(&self) -> usize {
        self.streams().map(|(samples, channels)| samples.len() / channels).min().unwrap_or(0)
    }

    /// All samples, frame by frame, over all streams.
    pub fn interleaved(&self) -> impl Iterator<Item = f32> {
        (0..self.frames()).flat_map(move |frame| self.streams().flat_map(move |(samples, channels)| samples[frame * channels..][..channels].iter().copied()))
    }

    /// The mean square around the mean of the loudest channel.
    pub fn power(&self) -> f32 {
        let mut loudest = 0.0f32;
        for (samples, channels) in self.streams() {
            let frames = (samples.len() / channels).max(1) as f32;
            for channel in 0..channels {
                let each = samples.iter().skip(channel).step_by(channels);
                let (sum, squares) = each.fold((0.0f32, 0.0f32), |(sum, squares), s| (sum + s, squares + s * s));
                loudest = loudest.max(squares / frames - (sum / frames).powi(2));
            }
        }
        loudest
    }
}

type Call = Box<dyn FnMut(&Buffers) + Send>;

/// Closed when dropped.
pub struct Stream {
    device: AudioObjectID,
    id: AudioDeviceIOProcID,
    call: NonNull<Call>,
}

// The pointer is owned by the stream, and what it points to is Send.
unsafe impl Send for Stream {}
// A shared stream can only be started, which CoreAudio allows from any thread.
unsafe impl Sync for Stream {}

impl Stream {
    /// Gets everything ready, but does not turn the microphone on yet. `call` runs on the real time thread: no locks,
    /// no memory, no waiting in there.
    pub fn open(device: AudioObjectID, call: impl FnMut(&Buffers) + Send + 'static) -> anyhow::Result<Self> {
        for stream in list::<u32>(device, kAudioDevicePropertyStreams, INPUT) {
            let format = value::<AudioStreamBasicDescription>(stream, kAudioStreamPropertyVirtualFormat, GLOBAL);
            let readable = |f: &AudioStreamBasicDescription| {
                f.mFormatID == kAudioFormatLinearPCM && f.mFormatFlags & kAudioFormatFlagIsFloat != 0 && f.mBitsPerChannel == 32
            };
            if !format.as_ref().is_some_and(readable) {
                bail!("SpeakUp cannot read the sound of this microphone. Choose another one.");
            }
        }
        let call = NonNull::from(Box::leak(Box::new(Box::new(call) as Call)));
        let mut id: AudioDeviceIOProcID = None;
        let status = unsafe { AudioDeviceCreateIOProcID(device, Some(heard), call.as_ptr().cast(), NonNull::from(&mut id)) };
        if status != 0 || id.is_none() {
            drop(unsafe { Box::from_raw(call.as_ptr()) });
            return Err(anyhow!("This microphone could not be opened. Connect it again or choose another one. ({})", code(status)));
        }
        let stream = Self { device, id, call };
        stream.leave_speakers_alone();
        Ok(stream)
    }

    /// Turns the microphone on. A Bluetooth headset can take a second or more in here.
    pub fn start(&self) -> anyhow::Result<()> {
        match unsafe { AudioDeviceStart(self.device, self.id) } {
            0 => Ok(()),
            status => Err(anyhow!("This microphone did not start. Connect it again or choose another one. ({})", code(status))),
        }
    }

    /// A device with both a microphone and speakers would otherwise play silence while it records.
    fn leave_speakers_alone(&self) {
        let outputs = list::<u32>(self.device, kAudioDevicePropertyStreams, kAudioObjectPropertyScopeOutput).len();
        let Some(id) = self.id.filter(|_| outputs > 0) else { return };
        // An AudioHardwareIOProcStreamUsage: the pointer, the number of streams, then a 0 for every stream.
        let mut usage = vec![0u32; 3 + outputs + 1];
        let pointer = (id as usize as u64).to_ne_bytes();
        usage[0] = u32::from_ne_bytes([pointer[0], pointer[1], pointer[2], pointer[3]]);
        usage[1] = u32::from_ne_bytes([pointer[4], pointer[5], pointer[6], pointer[7]]);
        usage[2] = outputs as u32;
        let address = address(kAudioDevicePropertyIOProcStreamUsage, kAudioObjectPropertyScopeOutput);
        let size = ((3 + outputs) * size_of::<u32>()) as u32;
        let status = unsafe { AudioObjectSetPropertyData(self.device, NonNull::from(&address), 0, std::ptr::null(), size, NonNull::from(&mut usage[..]).cast()) };
        if status != 0 {
            log::debug!("the speakers of device {} stay on while it records ({})", self.device, code(status));
        }
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        // Destroying it waits for a call that is still running, so nothing uses `call` afterwards.
        unsafe {
            AudioDeviceStop(self.device, self.id);
            AudioDeviceDestroyIOProcID(self.device, self.id);
            drop(Box::from_raw(self.call.as_ptr()));
        }
    }
}

/// Samples per second, as the device says.
pub fn rate(device: AudioObjectID) -> Option<f64> {
    value::<f64>(device, kAudioDevicePropertyNominalSampleRate, GLOBAL).filter(|rate| rate.is_finite() && *rate >= 1_000.0)
}

/// CoreAudio errors are four letters in a number.
fn code(status: i32) -> String {
    let letters = status.to_be_bytes();
    if letters.iter().all(|b| b.is_ascii_graphic() || *b == b' ') { String::from_utf8_lossy(&letters).into_owned() } else { status.to_string() }
}

unsafe extern "C-unwind" fn heard(
    _: AudioObjectID,
    _: NonNull<AudioTimeStamp>,
    input: NonNull<AudioBufferList>,
    time: NonNull<AudioTimeStamp>,
    _: NonNull<AudioBufferList>,
    _: NonNull<AudioTimeStamp>,
    call: *mut c_void,
) -> i32 {
    unsafe {
        let count = (*input.as_ptr()).mNumberBuffers as usize;
        let buffers = std::slice::from_raw_parts((&raw const (*input.as_ptr()).mBuffers).cast::<AudioBuffer>(), count);
        let time = time.as_ref();
        let host_time = if time.mFlags.contains(AudioTimeStampFlags::HostTimeValid) { time.mHostTime } else { 0 };
        (*call.cast::<Call>())(&Buffers { buffers, host_time, sample_time: time.mSampleTime });
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;

    /// Counts what each thread asks memory for, to prove that the real time thread never does.
    struct Counting;

    thread_local!(static ASKED: Cell<usize> = const { Cell::new(0) });

    unsafe impl GlobalAlloc for Counting {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            let _ = ASKED.try_with(|asked| asked.set(asked.get() + 1));
            unsafe { System.alloc(layout) }
        }

        unsafe fn dealloc(&self, memory: *mut u8, layout: Layout) {
            let _ = ASKED.try_with(|asked| asked.set(asked.get() + 1));
            unsafe { System.dealloc(memory, layout) }
        }
    }

    #[global_allocator]
    static MEMORY: Counting = Counting;

    #[test]
    fn the_real_time_thread_never_asks_for_memory() {
        let mut samples = vec![0.1f32; 1024];
        let mut many = vec![0.1f32; 40 * 512];
        let lists = [[buffer(&mut samples, 2)], [buffer(&mut many, 40)]];
        let mut call = crate::recording::real_time_call(48_000.0, 2);
        let before = ASKED.get();
        // Long enough to fill the ring, which nobody empties here.
        for round in 0..2_000 {
            call(&Buffers { buffers: &lists[round % 2], host_time: 1, sample_time: 0.0 });
        }
        assert_eq!(ASKED.get(), before);
    }

    fn buffer(samples: &mut [f32], channels: u32) -> AudioBuffer {
        AudioBuffer { mNumberChannels: channels, mDataByteSize: size_of_val(samples) as u32, mData: samples.as_mut_ptr().cast() }
    }

    #[test]
    fn several_streams_become_one_row_of_channels() {
        let (mut a, mut b) = ([1.0, 2.0, 3.0, 4.0], [5.0, 6.0]);
        let off = AudioBuffer { mNumberChannels: 2, mDataByteSize: 0, mData: std::ptr::null_mut() };
        let list = [buffer(&mut a, 2), off, buffer(&mut b, 1)];
        let buffers = Buffers { buffers: &list, host_time: 0, sample_time: 0.0 };
        assert_eq!((buffers.channels(), buffers.frames()), (3, 2));
        assert_eq!(buffers.interleaved().collect::<Vec<_>>(), [1.0, 2.0, 5.0, 3.0, 4.0, 6.0]);
        let nothing = Buffers { buffers: &[], host_time: 0, sample_time: 0.0 };
        assert_eq!((nothing.channels(), nothing.frames(), nothing.power()), (0, 0, 0.0));
    }

    #[test]
    fn power_is_the_loudest_channel() {
        let mut samples: Vec<f32> = (0..200).flat_map(|i| [0.0, if i % 2 == 0 { 0.5 } else { -0.5 }]).collect();
        let list = [buffer(&mut samples, 2)];
        assert!((Buffers { buffers: &list, host_time: 0, sample_time: 0.0 }.power() - 0.25).abs() < 1e-6);
    }

    #[test]
    fn errors_are_readable() {
        assert_eq!(code(i32::from_be_bytes(*b"!dev")), "!dev");
        assert_eq!(code(-50), "-50");
    }
}
