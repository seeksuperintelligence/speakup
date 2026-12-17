//! Posting text as if it was typed.

use crate::text::pieces;
use objc2_core_foundation::CFRetained;
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventFilterMask, CGEventFlags, CGEventSource, CGEventSourceStateID, CGEventSuppressionState,
};

/// Marks our own events, so that the shortcut tap can tell them from the user's keys. "SpkUp" in ASCII.
pub const TAG: i64 = 0x53_70_6b_55_70;

/// More than 20 UTF-16 units in one key event are cut off by some apps.
const UNITS: usize = 20;

pub struct Poster {
    source: CFRetained<CGEventSource>,
    /// The events go straight to this app, so the words can never land in another one, not even when
    /// the user switches apps in the same instant.
    pid: i32,
}

// SAFETY: the source is only used by the thread that owns the poster.
unsafe impl Send for Poster {}

impl Poster {
    pub fn new(pid: i32) -> Option<Poster> {
        // A private source does not know that the user holds the shortcut, so our letters never turn
        // into Option or Command combinations.
        let source = CGEventSource::new(CGEventSourceStateID::Private)?;
        CGEventSource::set_user_data(Some(&source), TAG);
        // By default macOS holds back the user's real keys for a moment after posted ones.
        CGEventSource::set_local_events_suppression_interval(Some(&source), 0.0);
        let all = CGEventFilterMask(
            CGEventFilterMask::PermitLocalMouseEvents.0
                | CGEventFilterMask::PermitLocalKeyboardEvents.0
                | CGEventFilterMask::PermitSystemDefinedEvents.0,
        );
        for state in [
            CGEventSuppressionState::EventSuppressionStateSuppressionInterval,
            CGEventSuppressionState::EventSuppressionStateRemoteMouseDrag,
        ] {
            CGEventSource::set_local_events_filter_during_suppression_state(Some(&source), all, state);
        }
        Some(Poster { source, pid })
    }

    /// Types text that went through `text::Typable`, so it holds no line breaks.
    pub fn text(&self, text: &str) {
        for piece in pieces(text, UNITS) {
            let units: Vec<u16> = piece.encode_utf16().collect();
            for down in [true, false] {
                let Some(event) = CGEvent::new_keyboard_event(Some(&self.source), 0, down) else { continue };
                CGEvent::set_flags(Some(&event), CGEventFlags(0));
                CGEvent::set_integer_value_field(Some(&event), CGEventField::EventSourceUserData, TAG);
                unsafe { CGEvent::keyboard_set_unicode_string(Some(&event), units.len() as _, units.as_ptr()) };
                CGEvent::post_to_pid(self.pid, Some(&event));
            }
        }
    }
}
