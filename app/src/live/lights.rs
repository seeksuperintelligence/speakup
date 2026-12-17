//! Carries the typist's lit words to the light panel of `glow.rs`. The reports are handled inside a GPUI
//! update, where AppKit must not be called (it may call back into GPUI), so they wait here until the
//! update is over and the main thread is free.

use crate::glow::Glow;
use objc2::MainThreadMarker;
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use speakup_mac::typist::Rect;
use std::{cell::RefCell, rc::Rc};

enum Light {
    Word { word: Rect, caret: Rect },
    /// Every light out: Esc, or another app took the keyboard.
    Clear,
}

#[derive(Clone, Default)]
pub(super) struct Lights {
    waiting: Rc<RefCell<Vec<Light>>>,
    glow: Rc<RefCell<Option<Glow>>>,
}

impl Lights {
    pub(super) fn word(&self, word: Rect, caret: Rect) {
        // Positions only, never the words, so a rehearsal can be checked against the test window.
        #[cfg(feature = "rehearsal")]
        log::info!("lit {:.1} {:.1} {:.1} {:.1} caret {:.1} {:.1} {:.1} {:.1}", word.x, word.y, word.w, word.h, caret.x, caret.y, caret.w, caret.h);
        self.waiting.borrow_mut().push(Light::Word { word, caret });
    }

    pub(super) fn clear(&self) {
        let mut waiting = self.waiting.borrow_mut();
        waiting.clear();
        // Only when something may be lit: the panel is made at the first word, not before.
        if self.glow.borrow().is_some() {
            waiting.push(Light::Clear);
        }
    }

    /// Shows what came in. Only on the main thread, outside every GPUI borrow.
    pub(super) fn shine(&self) {
        let waiting = std::mem::take(&mut *self.waiting.borrow_mut());
        if waiting.is_empty() {
            return;
        }
        let Some(main_thread) = MainThreadMarker::new() else { return };
        let mut glow = self.glow.borrow_mut();
        let glow = glow.get_or_insert_with(|| panel(main_thread));
        for light in waiting {
            match light {
                Light::Word { word, caret } => {
                    glow.word(cg(word));
                    glow.caret(cg(caret));
                }
                Light::Clear => glow.clear(),
            }
        }
    }
}

fn panel(main_thread: MainThreadMarker) -> Glow {
    #[allow(unused_mut)]
    let mut glow = Glow::new(main_thread);
    // A rehearsal films a test window in the background: the light stays just above it, under the user's
    // own windows.
    #[cfg(feature = "rehearsal")]
    if let Some(number) = std::env::var("SPEAKUP_GLOW_ABOVE").ok().and_then(|number| number.parse().ok()) {
        glow.keep_above(number);
    }
    glow
}

fn cg(rect: Rect) -> CGRect {
    CGRect::new(CGPoint::new(rect.x, rect.y), CGSize::new(rect.w, rect.h))
}
