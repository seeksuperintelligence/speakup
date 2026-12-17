//! Other apps, the Finder and the clipboard.

use crate::ax;
use objc2_app_kit::{NSPasteboard, NSPasteboardTypeString, NSRunningApplication, NSWorkspace};
use objc2_foundation::{NSArray, NSString, NSURL};
use std::path::Path;

/// The name of the app the user is working in.
pub fn front() -> Option<String> {
    ax::front_pid().and_then(name)
}

pub(crate) fn name(pid: i32) -> Option<String> {
    Some(NSRunningApplication::runningApplicationWithProcessIdentifier(pid)?.localizedName()?.to_string())
}

pub(crate) fn bundle_id(pid: i32) -> Option<String> {
    Some(NSRunningApplication::runningApplicationWithProcessIdentifier(pid)?.bundleIdentifier()?.to_string())
}

/// Opens the folder with the file selected.
pub fn reveal_in_finder(path: &Path) {
    let file = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
    NSWorkspace::sharedWorkspace().activateFileViewerSelectingURLs(&NSArray::from_retained_slice(&[file]));
}

/// Puts text on the clipboard.
pub fn copy(text: &str) {
    if !write(&NSPasteboard::generalPasteboard(), text) {
        log::warn!("the clipboard did not take the text");
    }
}

fn write(board: &NSPasteboard, text: &str) -> bool {
    board.clearContents();
    board.setString_forType(&NSString::from_str(text), unsafe { NSPasteboardTypeString })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// On a clipboard of its own, so that the user's stays as it is.
    #[test]
    fn copies_the_exact_text() {
        let board = NSPasteboard::pasteboardWithUniqueName();
        let text = "café, 👨‍👩‍👧 and a\nnew line";
        assert!(write(&board, text));
        assert_eq!(board.stringForType(unsafe { NSPasteboardTypeString }).unwrap().to_string(), text);
        board.clearContents();
    }
}
