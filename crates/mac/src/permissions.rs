//! What macOS lets us do: type in other apps and hear the shortcut, and use the microphone.

use crate::ax;
use block2::RcBlock;
use objc2::runtime::Bool;
use objc2_app_kit::NSWorkspace;
use objc2_application_services::AXIsProcessTrustedWithOptions;
use objc2_av_foundation::{AVAuthorizationStatus, AVCaptureDevice, AVMediaTypeAudio};
use objc2_core_foundation::{CFBoolean, CFDictionary, CFString, CFType};
use objc2_foundation::{NSString, NSURL};
use std::sync::Mutex;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Accessibility {
    No,
    /// "Choose Apps" in System Settings. It looks granted, but the shortcut hears nothing.
    SomeApps,
    Yes,
}

/// Cheap enough to ask every second. Never shows a question.
pub fn accessibility() -> Accessibility {
    if !ax::trusted() {
        Accessibility::No
    } else if trusted_with("AXTrustedCheckOptionTargetBundleIdentifier", &CFString::from_static_str("*")) {
        Accessibility::Yes
    } else {
        Accessibility::SomeApps
    }
}

/// Adds the app to the list where macOS still allows that (before 27.3), and opens the right page.
pub fn ask_accessibility() {
    trusted_with("AXTrustedCheckOptionPrompt", CFBoolean::new(true));
    open("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility");
}

/// Older versions of macOS do not know the question about all apps ("*") and answer the plain one.
fn trusted_with(option: &'static str, value: &CFType) -> bool {
    let options = CFDictionary::<CFString, CFType>::from_slices(&[&*CFString::from_static_str(option)], &[value]);
    unsafe { AXIsProcessTrustedWithOptions(Some(options.as_opaque())) }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Microphone {
    Unasked,
    Denied,
    Granted,
}

pub fn microphone() -> Microphone {
    let Some(audio) = (unsafe { AVMediaTypeAudio }) else { return Microphone::Unasked };
    match unsafe { AVCaptureDevice::authorizationStatusForMediaType(audio) } {
        AVAuthorizationStatus::Authorized => Microphone::Granted,
        AVAuthorizationStatus::NotDetermined => Microphone::Unasked,
        // Also "restricted", when a company or a parent does not allow it.
        _ => Microphone::Denied,
    }
}

/// Shows the question of macOS if it was never asked. The answer comes on any thread.
pub fn ask_microphone(answer: impl FnOnce(bool) + Send + 'static) {
    let Some(audio) = (unsafe { AVMediaTypeAudio }) else { return answer(false) };
    let answer = Mutex::new(Some(answer));
    let block = RcBlock::new(move |yes: Bool| {
        if let Some(answer) = answer.lock().ok().and_then(|mut answer| answer.take()) {
            answer(yes.as_bool());
        }
    });
    unsafe { AVCaptureDevice::requestAccessForMediaType_completionHandler(audio, &block) };
}

pub fn open_microphone_settings() {
    open("x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone");
}

fn open(address: &str) {
    if let Some(url) = NSURL::URLWithString(&NSString::from_str(address)) {
        NSWorkspace::sharedWorkspace().openURL(&url);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whatever this Mac allows, the answers must fit together and nothing may crash.
    #[test]
    fn answers_without_asking() {
        assert_eq!(accessibility() == Accessibility::No, !ax::trusted());
        microphone();
    }
}
