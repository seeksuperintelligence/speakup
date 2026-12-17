//! Reading CoreAudio properties without repeating the pointer work everywhere.

use std::ffi::c_void;
use std::ptr::{NonNull, null};

use objc2_core_audio::{
    AudioObjectGetPropertyData, AudioObjectGetPropertyDataSize, AudioObjectID, AudioObjectPropertyAddress, AudioObjectPropertyScope,
    AudioObjectPropertySelector, kAudioObjectPropertyElementMain, kAudioObjectPropertyScopeGlobal, kAudioObjectPropertyScopeInput,
};
use objc2_core_foundation::{CFRetained, CFString};

pub const GLOBAL: AudioObjectPropertyScope = kAudioObjectPropertyScopeGlobal;
pub const INPUT: AudioObjectPropertyScope = kAudioObjectPropertyScopeInput;

pub fn address(selector: AudioObjectPropertySelector, scope: AudioObjectPropertyScope) -> AudioObjectPropertyAddress {
    AudioObjectPropertyAddress { mSelector: selector, mScope: scope, mElement: kAudioObjectPropertyElementMain }
}

/// Plain data that any bit pattern is valid for, so CoreAudio may fill it in.
///
/// # Safety
/// Only for types without pointers, references or invalid values.
pub unsafe trait Plain: Copy {}
unsafe impl Plain for u32 {}
unsafe impl Plain for f64 {}
unsafe impl Plain for objc2_core_audio_types::AudioStreamBasicDescription {}

/// The raw bytes of a property of any size, in words of eight so that every CoreAudio struct is aligned.
/// The second value is the length in bytes.
pub fn bytes(object: AudioObjectID, selector: AudioObjectPropertySelector, scope: AudioObjectPropertyScope) -> Option<(Vec<u64>, usize)> {
    let address = address(selector, scope);
    let mut size = 0u32;
    let status = unsafe { AudioObjectGetPropertyDataSize(object, NonNull::from(&address), 0, null(), NonNull::from(&mut size)) };
    if status != 0 {
        return None;
    }
    let mut data = vec![0u64; (size as usize).div_ceil(8).max(1)];
    let into = NonNull::new(data.as_mut_ptr().cast::<c_void>())?;
    let status = unsafe { AudioObjectGetPropertyData(object, NonNull::from(&address), 0, null(), NonNull::from(&mut size), into) };
    (status == 0).then_some((data, size as usize))
}

pub fn value<T: Plain>(object: AudioObjectID, selector: AudioObjectPropertySelector, scope: AudioObjectPropertyScope) -> Option<T> {
    list(object, selector, scope).first().copied()
}

pub fn list<T: Plain>(object: AudioObjectID, selector: AudioObjectPropertySelector, scope: AudioObjectPropertyScope) -> Vec<T> {
    let Some((data, size)) = bytes(object, selector, scope) else { return Vec::new() };
    let count = size / size_of::<T>();
    // The buffer holds `size` bytes, is aligned to eight, and T is plain data.
    unsafe { std::slice::from_raw_parts(data.as_ptr().cast::<T>(), count) }.to_vec()
}

pub fn text(object: AudioObjectID, selector: AudioObjectPropertySelector) -> Option<String> {
    let address = address(selector, GLOBAL);
    let mut string: *mut CFString = std::ptr::null_mut();
    let mut size = size_of::<*mut CFString>() as u32;
    let into = NonNull::from(&mut string).cast::<c_void>();
    let status = unsafe { AudioObjectGetPropertyData(object, NonNull::from(&address), 0, null(), NonNull::from(&mut size), into) };
    if status != 0 {
        return None;
    }
    // CoreAudio hands over one reference, which CFRetained gives back when it is dropped.
    let string = unsafe { CFRetained::from_raw(NonNull::new(string)?) };
    Some(string.to_string())
}
