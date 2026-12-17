//! What a key is called, in the keyboard layout the user has.

use super::machine::function_key;
use dispatch2::DispatchQueue;
use objc2::MainThreadMarker;
use objc2_core_foundation::{CFData, CFRetained, CFString, CFType};
use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::{Arc, Mutex};

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    static kTISPropertyUnicodeKeyLayoutData: &'static CFString;
    fn TISCopyCurrentKeyboardLayoutInputSource() -> *mut CFType;
    fn TISGetInputSourceProperty(source: &CFType, key: &CFString) -> *const CFData;
    fn LMGetKbdType() -> u8;
    fn UCKeyTranslate(layout: *const c_void, code: u16, action: u16, modifiers: u32, keyboard: u32, options: u32, dead: *mut u32, max: usize, len: *mut usize, out: *mut u16) -> i32;
}

/// The user's keyboard layout. macOS gives it out on the main thread only and stops an app that asks
/// elsewhere, so it is fetched there and kept.
#[derive(Clone, Default)]
pub struct Layout(Arc<Mutex<Option<Vec<u8>>>>);

impl Layout {
    /// Fetches the layout that is in use now: at once on the main thread, else a moment later.
    pub fn refresh(&self) {
        if MainThreadMarker::new().is_some() {
            self.fetch();
        } else {
            let layout = self.clone();
            DispatchQueue::main().exec_async(move || layout.fetch());
        }
    }

    fn fetch(&self) {
        // SAFETY: we are on the main thread. "Copy" hands over one reference, "Get" does not.
        let bytes = unsafe {
            let Some(source) = NonNull::new(TISCopyCurrentKeyboardLayoutInputSource()) else { return };
            let source = CFRetained::from_raw(source);
            let data = TISGetInputSourceProperty(&source, kTISPropertyUnicodeKeyLayoutData);
            data.as_ref().map(|data| data.to_vec())
        };
        if let (Some(bytes), Ok(mut layout)) = (bytes, self.0.lock()) {
            *layout = Some(bytes);
        }
    }

    /// "Space", "F5", "←", or what is printed on the key: "Q", "Ö", "1".
    pub fn name(&self, code: u16) -> String {
        if let Some(n) = function_key(code) {
            return format!("F{n}");
        }
        if let Some(name) = fixed(code) {
            return name.into();
        }
        let printed = self.printed(code).or_else(|| us(code).map(String::from)).unwrap_or_else(|| format!("Key {code}"));
        if matches!(code, 65..=92) { format!("Keypad {printed}") } else { printed }
    }

    fn printed(&self, code: u16) -> Option<String> {
        const DISPLAY: u16 = 3;
        const NO_DEAD_KEYS: u32 = 1;
        let layout = self.0.lock().ok()?;
        let bytes = layout.as_ref()?;
        let (mut dead, mut len, mut out) = (0u32, 0usize, [0u16; 8]);
        // SAFETY: the bytes are a complete UCKeyboardLayout, and `out` has the size we say.
        let result = unsafe { UCKeyTranslate(bytes.as_ptr().cast(), code, DISPLAY, 0, LMGetKbdType() as u32, NO_DEAD_KEYS, &mut dead, out.len(), &mut len, out.as_mut_ptr()) };
        let text = String::from_utf16(out.get(..len)?).ok()?;
        let visible = result == 0 && text.chars().any(|c| !c.is_control() && !c.is_whitespace());
        // "ß" has no single capital letter, so it stays as it is.
        let capital = text.to_uppercase();
        visible.then(|| if capital.chars().count() == text.chars().count() { capital } else { text })
    }
}

/// Keys that are called the same everywhere.
fn fixed(code: u16) -> Option<&'static str> {
    Some(match code {
        49 => "Space",
        36 => "Return",
        76 => "Enter",
        48 => "Tab",
        51 => "Delete",
        117 => "Forward Delete",
        53 => "Esc",
        71 => "Clear",
        114 => "Help",
        115 => "Home",
        119 => "End",
        116 => "Page Up",
        121 => "Page Down",
        123 => "←",
        124 => "→",
        125 => "↓",
        126 => "↑",
        _ => return None,
    })
}

/// The American layout, for the moment before the real one is known.
fn us(code: u16) -> Option<&'static str> {
    const ROW: [&str; 51] = [
        "A", "S", "D", "F", "H", "G", "Z", "X", "C", "V", "§", "B", "Q", "W", "E", "R", "Y", "T", "1", "2", "3", "4", "6", "5", "=", "9", "7", "-",
        "8", "0", "]", "O", "U", "[", "I", "P", "", "L", "J", "'", "K", ";", "\\", ",", "/", "N", "M", ".", "", "", "`",
    ];
    ROW.get(code as usize).copied().filter(|name| !name.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tests do not run on the main thread, so this is the American layout.
    #[test]
    fn every_key_has_a_name() {
        let layout = Layout::default();
        for (code, name) in [(13, "W"), (49, "Space"), (36, "Return"), (126, "↑"), (96, "F5"), (80, "F19"), (50, "`"), (45, "N"), (41, ";"), (200, "Key 200")] {
            assert_eq!(layout.name(code), name);
        }
    }
}
