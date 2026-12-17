//! The list of inputs, and what CoreAudio knows about one of them.

use objc2_core_audio::{
    AudioObjectID, kAudioDevicePropertyDeviceIsAlive, kAudioDevicePropertyDeviceUID, kAudioDevicePropertyIsHidden, kAudioDevicePropertyStreamConfiguration,
    kAudioDevicePropertyTransportType, kAudioDeviceTransportTypeAggregate, kAudioDeviceTransportTypeBluetooth, kAudioDeviceTransportTypeBluetoothLE,
    kAudioDeviceTransportTypeBuiltIn, kAudioDeviceTransportTypeContinuityCaptureWired, kAudioDeviceTransportTypeContinuityCaptureWireless,
    kAudioDeviceTransportTypeUSB, kAudioDeviceTransportTypeVirtual, kAudioHardwarePropertyDefaultInputDevice, kAudioHardwarePropertyDevices,
    kAudioObjectPropertyName, kAudioObjectSystemObject,
};
use objc2_core_audio_types::{AudioBuffer, AudioBufferList};
use speakup_core::{Connection, Mic, mic};

use crate::property::{GLOBAL, INPUT, bytes, list, text, value};

pub const SYSTEM: AudioObjectID = kAudioObjectSystemObject as AudioObjectID;

/// 'ccap', what macOS 13 called every iPhone.
const OLD_CONTINUITY: u32 = 0x6363_6170;
/// 'fgrp', an aggregate macOS puts together by itself.
const AUTO_AGGREGATE: u32 = 0x6667_7270;

/// Every input the Mac has right now, real ones first, with `is_default` set.
pub fn inputs() -> Vec<Mic> {
    let default = value::<u32>(SYSTEM, kAudioHardwarePropertyDefaultInputDevice, GLOBAL);
    let mut mics: Vec<Mic> = Vec::new();
    for device in devices() {
        let Some(uid) = uid(device) else { continue };
        let name = name(device).unwrap_or_else(|| "Microphone".into());
        let hidden = value::<u32>(device, kAudioDevicePropertyIsHidden, GLOBAL).is_some_and(|hidden| hidden != 0);
        if hidden || is_private(&uid, &name) || channels(device) == 0 || mics.iter().any(|known| known.uid == uid) {
            continue;
        }
        mics.push(Mic { uid, name, connection: connection(device), is_default: Some(device) == default });
    }
    mic::sort(&mut mics);
    mics
}

pub fn devices() -> Vec<AudioObjectID> {
    list::<u32>(SYSTEM, kAudioHardwarePropertyDevices, GLOBAL)
}

/// The device with this id, if it is here and has an input.
pub fn find(wanted: &str) -> Option<AudioObjectID> {
    devices().into_iter().find(|&device| uid(device).as_deref() == Some(wanted) && channels(device) > 0)
}

pub fn uid(device: AudioObjectID) -> Option<String> {
    text(device, kAudioDevicePropertyDeviceUID)
}

pub fn name(device: AudioObjectID) -> Option<String> {
    text(device, kAudioObjectPropertyName).map(|name| name.trim().to_string()).filter(|name| !name.is_empty())
}

pub fn connection(device: AudioObjectID) -> Connection {
    connection_of(value::<u32>(device, kAudioDevicePropertyTransportType, GLOBAL).unwrap_or(0))
}

/// A device that is gone answers nothing at all, which also means no.
pub fn is_alive(device: AudioObjectID) -> bool {
    value::<u32>(device, kAudioDevicePropertyDeviceIsAlive, GLOBAL).is_some_and(|alive| alive != 0)
}

/// Input channels over all streams. 0 for speakers and headphones.
pub fn channels(device: AudioObjectID) -> u32 {
    let Some((data, size)) = bytes(device, kAudioDevicePropertyStreamConfiguration, INPUT) else { return 0 };
    let first = std::mem::offset_of!(AudioBufferList, mBuffers);
    if size < first {
        return 0;
    }
    // An AudioBufferList: a count, then that many AudioBuffers. The size says how many really fit.
    let start = data.as_ptr().cast::<u8>();
    let count = unsafe { start.cast::<u32>().read() } as usize;
    let count = count.min((size - first) / size_of::<AudioBuffer>());
    (0..count).map(|i| unsafe { start.add(first).cast::<AudioBuffer>().add(i).read() }.mNumberChannels).sum()
}

/// Devices macOS makes for its own use while an app plays and records at once. Nobody can choose them.
fn is_private(uid: &str, name: &str) -> bool {
    ["CADefaultDeviceAggregate", "VPAUAggregateAudioDevice"].iter().any(|prefix| uid.starts_with(prefix) || name.starts_with(prefix))
}

fn connection_of(transport: u32) -> Connection {
    #[allow(non_upper_case_globals)]
    match transport {
        kAudioDeviceTransportTypeBuiltIn => Connection::BuiltIn,
        kAudioDeviceTransportTypeUSB => Connection::Usb,
        kAudioDeviceTransportTypeBluetooth | kAudioDeviceTransportTypeBluetoothLE => Connection::Bluetooth,
        kAudioDeviceTransportTypeVirtual | kAudioDeviceTransportTypeAggregate | AUTO_AGGREGATE => Connection::Virtual,
        kAudioDeviceTransportTypeContinuityCaptureWired | kAudioDeviceTransportTypeContinuityCaptureWireless | OLD_CONTINUITY => Connection::Phone,
        _ => Connection::Wired,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transport_types_become_the_words_people_know() {
        let of = |code: &[u8; 4]| connection_of(u32::from_be_bytes(*code));
        assert_eq!(of(b"bltn"), Connection::BuiltIn);
        assert_eq!(of(b"usb "), Connection::Usb);
        assert_eq!(of(b"blue"), Connection::Bluetooth);
        assert_eq!(of(b"blea"), Connection::Bluetooth);
        assert_eq!(of(b"virt"), Connection::Virtual);
        assert_eq!(of(b"grup"), Connection::Virtual);
        assert_eq!(of(b"ccwd"), Connection::Phone);
        assert_eq!(of(b"ccwl"), Connection::Phone);
        assert_eq!(of(b"thun"), Connection::Wired);
        assert_eq!(connection_of(0), Connection::Wired);
    }

    #[test]
    fn devices_macos_makes_for_itself_are_hidden() {
        assert!(is_private("CADefaultDeviceAggregate-812-0", "CADefaultDeviceAggregate-812-0"));
        assert!(!is_private("BuiltInMicrophoneDevice", "MacBook Pro Microphone"));
    }

    /// Only reads names, so it needs no permission. The list may be empty on a machine without sound.
    #[test]
    fn the_list_is_sane_on_this_machine() {
        let mics = inputs();
        assert!(mics.iter().filter(|mic| mic.is_default).count() <= 1);
        assert!(mics.iter().all(|mic| !mic.uid.is_empty() && !mic.name.is_empty() && find(&mic.uid).is_some()));
        assert!(find("no such microphone").is_none());
    }
}
