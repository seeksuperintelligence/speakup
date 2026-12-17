//! Thin, safe wrappers over the Accessibility calls we need. They work on any thread.

use objc2_application_services::{AXError, AXUIElement, AXValue, AXValueType};
use objc2_core_foundation::{CFArray, CFBoolean, CFDictionary, CFNumber, CFRange, CFRetained, CFString, CFType, CGPoint, CGRect, CGSize};
use objc2_core_graphics::CGSessionCopyCurrentDictionary;
use std::ffi::c_void;
use std::ptr::NonNull;

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn IsSecureEventInputEnabled() -> u8;
}

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn GetFrontProcess(serial: *mut [u32; 2]) -> i32;
    fn GetProcessPID(serial: *const [u32; 2], pid: *mut i32) -> i32;
}

/// Accessibility permission. Cheap, never shows a prompt.
pub fn trusted() -> bool {
    unsafe { objc2_application_services::AXIsProcessTrusted() }
}

/// Some app hides what is typed from everybody else (a password field).
pub fn secure_input() -> bool {
    unsafe { IsSecureEventInputEnabled() != 0 }
}

/// Which app switched secure input on. Some apps forget to switch it off again and then stand in
/// the way for hours, so it matters who it is.
pub fn secure_input_pid() -> Option<i32> {
    session("kCGSSessionSecureInputPID")?.downcast_ref::<CFNumber>()?.as_i32().filter(|pid| *pid > 0)
}

/// The lock screen is in front. The key is only there while it is, as a boolean or, on some
/// versions, a number.
pub fn locked() -> bool {
    session("CGSSessionScreenIsLocked").is_some_and(|locked| {
        locked.downcast_ref::<CFBoolean>().map(|b| b.as_bool()).or_else(|| locked.downcast_ref::<CFNumber>()?.as_i32().map(|n| n != 0)).unwrap_or(false)
    })
}

/// One fact about the login session.
fn session(name: &'static str) -> Option<CFRetained<CFType>> {
    let session = CGSessionCopyCurrentDictionary()?;
    // SAFETY: the keys of this dictionary are strings, the values are property list types.
    let session: &CFDictionary<CFString, CFType> = unsafe { session.cast_unchecked() };
    session.get(&CFString::from_static_str(name))
}

/// The active app. An old Carbon call, but it answers in microseconds and on any thread, unlike
/// NSWorkspace, which only notices a change while the main run loop turns.
pub fn front_pid() -> Option<i32> {
    let mut serial = [0u32; 2];
    let mut pid = 0;
    let ok = unsafe { GetFrontProcess(&mut serial) == 0 && GetProcessPID(&serial, &mut pid) == 0 };
    (ok && pid > 0).then_some(pid)
}

/// The app that has the keyboard. Differs from the active one while a panel such as Spotlight is open.
pub fn keyboard_pid() -> Option<i32> {
    Ax::system().element("AXFocusedApplication").ok()?.pid()
}

/// One accessibility element.
#[derive(Clone)]
pub struct Ax(CFRetained<AXUIElement>);

// SAFETY: an AXUIElement is a token (a pid and an opaque id). Every call on it is a message to the other process.
unsafe impl Send for Ax {}
unsafe impl Sync for Ax {}

impl PartialEq for Ax {
    fn eq(&self, other: &Ax) -> bool {
        let (a, b): (&CFType, &CFType) = (&self.0, &other.0);
        a == b
    }
}

/// The number is the AXError.
pub type AxResult<T> = Result<T, i32>;

/// The value has another type than expected.
const WRONG_TYPE: i32 = -1;

impl Ax {
    pub fn system() -> Ax {
        Ax(unsafe { AXUIElement::new_system_wide() })
    }
    pub fn app(pid: i32) -> Ax {
        Ax(unsafe { AXUIElement::new_application(pid) })
    }
    /// How long one call may wait when the other app hangs. The system's own limit is 6 seconds.
    /// On the system-wide element it counts for every element.
    pub fn limit(&self, seconds: f32) {
        unsafe { self.0.set_messaging_timeout(seconds) };
    }
    pub fn pid(&self) -> Option<i32> {
        let mut pid = 0;
        let result = unsafe { self.0.pid(NonNull::from(&mut pid)) };
        (result == AXError::Success).then_some(pid)
    }
    pub fn get(&self, name: &str) -> AxResult<CFRetained<CFType>> {
        let mut out: *const CFType = std::ptr::null();
        let result = unsafe { self.0.copy_attribute_value(&CFString::from_str(name), NonNull::from(&mut out)) };
        owned(result, out)
    }
    fn ask(&self, name: &str, about: &CFType) -> AxResult<CFRetained<CFType>> {
        let mut out: *const CFType = std::ptr::null();
        let result = unsafe { self.0.copy_parameterized_attribute_value(&CFString::from_str(name), about, NonNull::from(&mut out)) };
        owned(result, out)
    }
    pub fn can_set(&self, name: &str) -> bool {
        let mut yes = 0u8;
        let result = unsafe { self.0.is_attribute_settable(&CFString::from_str(name), NonNull::from(&mut yes)) };
        result == AXError::Success && yes != 0
    }
    pub fn set_true(&self, name: &str) -> bool {
        unsafe { self.0.set_attribute_value(&CFString::from_str(name), CFBoolean::new(true)) == AXError::Success }
    }
    pub fn element(&self, name: &str) -> AxResult<Ax> {
        self.get(name)?.downcast::<AXUIElement>().map(Ax).map_err(|_| WRONG_TYPE)
    }
    pub fn string(&self, name: &str) -> AxResult<String> {
        self.get(name)?.downcast::<CFString>().map(|s| s.to_string()).map_err(|_| WRONG_TYPE)
    }
    pub fn boolean(&self, name: &str) -> AxResult<bool> {
        self.get(name)?.downcast::<CFBoolean>().map(|b| b.as_bool()).map_err(|_| WRONG_TYPE)
    }
    #[cfg(test)]
    pub fn press(&self) {
        unsafe { self.0.perform_action(&CFString::from_static_str("AXPress")) };
    }
    /// Start and length in UTF-16 units.
    pub fn range(&self, name: &str) -> AxResult<(usize, usize)> {
        let mut range = CFRange { location: 0, length: 0 };
        read(&*self.get(name)?, AXValueType::CFRange, &mut range)?;
        Ok((range.location.try_into().map_err(|_| WRONG_TYPE)?, range.length.try_into().map_err(|_| WRONG_TYPE)?))
    }
    /// Left, top, width and height on the screen.
    pub fn frame(&self) -> AxResult<[f64; 4]> {
        let (mut at, mut size) = (CGPoint { x: 0., y: 0. }, CGSize { width: 0., height: 0. });
        read(&*self.get("AXPosition")?, AXValueType::CGPoint, &mut at)?;
        read(&*self.get("AXSize")?, AXValueType::CGSize, &mut size)?;
        Ok([at.x, at.y, size.width, size.height])
    }
    /// Left, top, width and height of a range of the text, in UTF-16 units.
    pub fn range_bounds(&self, start: usize, len: usize) -> AxResult<[f64; 4]> {
        let range = CFRange { location: start as isize, length: len as isize };
        let range = unsafe { AXValue::new(AXValueType::CFRange, NonNull::from(&range).cast::<c_void>()) }.ok_or(WRONG_TYPE)?;
        rect(&*self.ask("AXBoundsForRange", &range)?)
    }
    /// The selection as an opaque text marker range, the way web views count.
    pub fn marker_range(&self) -> AxResult<CFRetained<CFType>> {
        self.get("AXSelectedTextMarkerRange")
    }
    pub fn marker_bounds(&self, range: &CFType) -> AxResult<[f64; 4]> {
        rect(&*self.ask("AXBoundsForTextMarkerRange", range)?)
    }
    /// From the start of one marker range to the end of another.
    pub fn marker_span(&self, from: &CFType, to: &CFType) -> AxResult<CFRetained<CFType>> {
        let start = self.ask("AXStartTextMarkerForTextMarkerRange", from)?;
        let end = self.ask("AXEndTextMarkerForTextMarkerRange", to)?;
        let both = CFArray::<CFType>::from_retained_objects(&[start, end]);
        self.ask("AXTextMarkerRangeForUnorderedTextMarkers", &both)
    }
    /// The previous character of a marker range, from its start back.
    pub fn marker_before(&self, range: &CFType) -> AxResult<CFRetained<CFType>> {
        let start = self.ask("AXStartTextMarkerForTextMarkerRange", range)?;
        let before = self.ask("AXPreviousTextMarkerForTextMarker", &start)?;
        let both = CFArray::<CFType>::from_retained_objects(&[before, start]);
        self.ask("AXTextMarkerRangeForUnorderedTextMarkers", &both)
    }
    pub fn text_in(&self, start: usize, len: usize) -> AxResult<String> {
        let range = CFRange { location: start as isize, length: len as isize };
        let range = unsafe { AXValue::new(AXValueType::CFRange, NonNull::from(&range).cast::<c_void>()) }.ok_or(WRONG_TYPE)?;
        self.ask("AXStringForRange", &range)?.downcast::<CFString>().map(|s| s.to_string()).map_err(|_| WRONG_TYPE)
    }
}

fn owned(result: AXError, value: *const CFType) -> AxResult<CFRetained<CFType>> {
    match (result, NonNull::new(value.cast_mut())) {
        // SAFETY: the "Copy" calls hand over one reference.
        (AXError::Success, Some(value)) => Ok(unsafe { CFRetained::from_raw(value) }),
        (AXError::Success, None) => Err(AXError::NoValue.0),
        (error, _) => Err(error.0),
    }
}

fn rect(value: &CFType) -> AxResult<[f64; 4]> {
    let mut out = CGRect { origin: CGPoint { x: 0., y: 0. }, size: CGSize { width: 0., height: 0. } };
    read(value, AXValueType::CGRect, &mut out)?;
    Ok([out.origin.x, out.origin.y, out.size.width, out.size.height])
}

/// Reads a point, size or range. `T` must be the C type that belongs to `kind`.
fn read<T>(value: &CFType, kind: AXValueType, into: &mut T) -> AxResult<()> {
    let value = value.downcast_ref::<AXValue>().ok_or(WRONG_TYPE)?;
    unsafe { value.value(kind, NonNull::from(into).cast::<c_void>()) }.then_some(()).ok_or(WRONG_TYPE)
}
