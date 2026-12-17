//! The soft blue light behind each new word while it is typed into another app, and a small glow at the
//! cursor. The words themselves are ordinary text that the other app draws; the light lives in a
//! transparent panel on top. Core Animation runs every fade on its own, so the main thread does nothing
//! per frame, and once the last light is gone the panel is ordered out and costs nothing.
//!
//! Every rectangle comes in accessibility coordinates: points from the top left of the first screen,
//! y going down. Everything here runs on the main thread, outside any GPUI borrow (the panel is not a
//! GPUI window, but AppKit may still tell GPUI about it).

use block2::RcBlock;
use objc2::{
    ClassType, MainThreadMarker, MainThreadOnly, msg_send,
    rc::Retained,
    runtime::{AnyObject, NSObjectProtocol, ProtocolObject},
    sel,
};
use objc2_app_kit::{
    NSBackingStoreType, NSColor, NSPanel, NSScreen, NSView, NSWindowAnimationBehavior, NSWindowCollectionBehavior,
    NSWindowStyleMask, NSWorkspace, NSWorkspaceDidActivateApplicationNotification,
};
use objc2_core_foundation::{CFRetained, CGFloat, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{CGColor, CGPath};
use objc2_foundation::{NSArray, NSNotification, NSNumber, NSObject, NSRect, NSString};
use objc2_quartz_core::{
    CACurrentMediaTime, CAKeyframeAnimation, CALayer, CAMediaTiming, CAMediaTimingFunction, CATransaction,
    kCAFillModeBoth, kCAMediaTimingFunctionEaseInEaseOut, kCAMediaTimingFunctionEaseOut,
    kCAMediaTimingFunctionLinear,
};
use std::{cell::Cell, ptr::NonNull, rc::Rc};

/// #5b8ef5, the light of the design.
const BLUE: (CGFloat, CGFloat, CGFloat) = (0x5b as CGFloat / 255., 0x8e as CGFloat / 255., 0xf5 as CGFloat / 255.);
const WORD_IN: f64 = 0.06;
const WORD_OUT: f64 = 0.9;
const CARET_MOVE: f64 = 0.09;
/// How long the cursor keeps glowing after the last word, then how long it takes to fade.
const CARET_HOLD: f64 = 0.3;
const CARET_OUT: f64 = 0.3;
/// The light reaches a little above and below the letters, as the background of a word does on a web
/// page. Not sideways: the rectangles of neighbouring words touch, and an overlap would show as a seam.
const WORD_PAD: (CGFloat, CGFloat) = (0., 1.);
/// The halo spreads this far past the rectangle before it starts to blur, like `box-shadow 0 0 18px 4px`.
const WORD_SPREAD: CGFloat = 4.;
/// Just below the pill, which sits at NSStatusWindowLevel (25).
const LEVEL: isize = 24;

pub struct Glow {
    panel: Retained<NSPanel>,
    root: Retained<CALayer>,
    caret: Retained<CALayer>,
    /// Lit words with the moment their light is gone, and where they are in the panel.
    words: Vec<(Retained<CALayer>, f64, CGRect)>,
    /// The frame of the screen the panel covers, in Cocoa coordinates.
    screen: Cell<CGRect>,
    /// When the last light is gone.
    lit_until: f64,
    /// When the glow at the cursor is gone; it only slides to the next place while it still shows.
    caret_until: f64,
    /// Rehearsal only: keeps the panel just above this window instead of above everything.
    above: Option<isize>,
    /// Another app came to the front: the panel was ordered out, and the lights it had are no longer wanted.
    stale: Rc<Cell<bool>>,
    /// Watches for that.
    front: Option<Retained<ProtocolObject<dyn NSObjectProtocol>>>,
}

impl Glow {
    /// Makes the panel, hidden.
    pub fn new(main_thread: MainThreadMarker) -> Self {
        let frame = NSRect::new(CGPoint::new(0., 0.), CGSize::new(1., 1.));
        let style = NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel;
        let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
            NSPanel::alloc(main_thread),
            frame,
            style,
            NSBackingStoreType::Buffered,
            false,
        );
        // SAFETY: we own the panel and close it ourselves in Drop.
        unsafe { panel.setReleasedWhenClosed(false) };
        panel.setOpaque(false);
        panel.setBackgroundColor(Some(&NSColor::clearColor()));
        panel.setHasShadow(false);
        panel.setIgnoresMouseEvents(true);
        panel.setLevel(LEVEL);
        panel.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::CanJoinAllApplications
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::Stationary
                | NSWindowCollectionBehavior::IgnoresCycle,
        );
        panel.setHidesOnDeactivate(false);
        panel.setAnimationBehavior(NSWindowAnimationBehavior::None);
        panel.setExcludedFromWindowsMenu(true);
        panel.setBecomesKeyOnlyIfNeeded(true);

        let view = NSView::new(main_thread);
        view.setWantsLayer(true);
        panel.setContentView(Some(&view));
        let root = view.layer().expect("a view that wants a layer has one");
        let caret = CALayer::new();
        caret.setOpacity(0.);
        caret.setShadowColor(Some(&blue(1.)));
        caret.setShadowOpacity(0.69);
        caret.setShadowRadius(7.);
        caret.setShadowOffset(CGSize::new(0., 0.));
        root.addSublayer(&caret);
        let stale = Rc::new(Cell::new(false));
        let front = Some(on_activate(panel.clone(), stale.clone()));
        Glow { panel, root, caret, words: Vec::new(), screen: Cell::new(frame), lit_until: 0., caret_until: 0., above: None, stale, front }
    }

    /// Lights a word that was just typed.
    pub fn word(&mut self, rect: CGRect) {
        self.forget_stale();
        let Some(rect) = self.place(rect) else { return };
        let now = CACurrentMediaTime();
        // Lights whose fade is over are no longer needed.
        self.words.retain(|(layer, until, _)| {
            let gone = *until <= now;
            if gone {
                layer.removeFromSuperlayer();
            }
            !gone
        });
        // The field scrolled or moved when the word is not where the text goes on: the older lights
        // would now sit over the wrong letters.
        if let Some((_, _, last)) = self.words.last()
            && !follows(*last, rect)
        {
            self.drop_words();
        }
        let rect = inset(rect, -WORD_PAD.0, -WORD_PAD.1);
        let layer = CALayer::new();
        without_actions(|| {
            layer.setFrame(rect);
            layer.setCornerRadius(7.);
            // The light is only the shadow of a path: a fill of its own would show its edges and the
            // notches of the round corners between neighbouring words, where the design shows none.
            let halo = inset(CGRect::new(CGPoint::new(0., 0.), rect.size), -WORD_SPREAD, -WORD_SPREAD);
            let radius = 7. + WORD_SPREAD;
            // SAFETY: no transform, and the radii fit inside the rectangle.
            let path = unsafe { CGPath::with_rounded_rect(halo, radius, radius, std::ptr::null()) };
            layer.setShadowPath(Some(&path));
            layer.setShadowColor(Some(&blue(1.)));
            layer.setShadowOpacity(0.42);
            layer.setShadowRadius(9.);
            layer.setShadowOffset(CGSize::new(0., 0.));
            // At rest the light is gone; the animation brings it up and lets it go.
            layer.setOpacity(0.);
        });
        let total = WORD_IN + WORD_OUT;
        layer.addAnimation_forKey(
            &fade(&[0., 1., 0.], &[0., WORD_IN / total, 1.], total),
            Some(&NSString::from_str("light")),
        );
        self.root.insertSublayer_below(&layer, Some(&self.caret));
        self.words.push((layer, now + total, rect));
        self.lit(now + total);
    }

    /// Moves the small glow to the cursor. It fades a moment after the last call.
    pub fn caret(&mut self, rect: CGRect) {
        self.forget_stale();
        let Some(rect) = self.place(rect) else { return };
        let now = CACurrentMediaTime();
        // The glow is a little wider than the cursor, like the spread of a CSS box shadow.
        let rect = inset(rect, -3., -3.);
        let center = CGPoint::new(rect.origin.x + rect.size.width / 2., rect.origin.y + rect.size.height / 2.);
        let bounds = CGRect::new(CGPoint::new(0., 0.), rect.size);
        // It glides along a line, but jumps to the next one: a glide there would cross the text between.
        let same_line = (self.caret.position().y - center.y).abs() < rect.size.height / 2.;
        let moving = now < self.caret_until && self.caret.bounds().size == rect.size && same_line;
        CATransaction::begin();
        CATransaction::setDisableActions(!moving);
        CATransaction::setAnimationDuration(CARET_MOVE);
        CATransaction::setAnimationTimingFunction(Some(&CAMediaTimingFunction::functionWithName(unsafe {
            kCAMediaTimingFunctionEaseInEaseOut
        })));
        self.caret.setPosition(center);
        if !moving {
            self.caret.setBounds(bounds);
            // SAFETY: no transform, and the radii fit inside the rectangle.
            let path = unsafe { CGPath::with_rounded_rect(bounds, 2., 2., std::ptr::null()) };
            self.caret.setShadowPath(Some(&path));
        }
        CATransaction::commit();
        let total = CARET_HOLD + CARET_OUT;
        // While words keep coming the glow holds steady: each call starts the hold over.
        self.caret.addAnimation_forKey(
            &fade(&[1., 1., 0.], &[0., CARET_HOLD / total, 1.], total),
            Some(&NSString::from_str("light")),
        );
        self.caret_until = now + total;
        self.lit(now + total);
    }

    /// Puts every light out at once: Esc, another app in front, a screen change.
    pub fn clear(&mut self) {
        self.drop_words();
        self.caret.removeAllAnimations();
        self.caret_until = 0.;
        self.lit_until = 0.;
        self.cancel_hide();
        self.panel.orderOut(None);
    }

    /// Rehearsal only: keeps the panel just above a test window, so pictures can be taken without
    /// putting anything in front of the user's own windows.
    #[cfg(feature = "rehearsal")]
    pub fn keep_above(&mut self, window_number: isize) {
        // The person at the Mac switches apps as they like, and the test window stays where it is.
        stop_watching(self.front.take());
        self.panel.setLevel(0);
        self.above = Some(window_number);
    }

    /// Rehearsal only: stops every animation where it is, for a picture, and keeps the panel up.
    #[cfg(feature = "rehearsal")]
    pub fn freeze(&self) -> isize {
        self.cancel_hide();
        let local = self.root.convertTime_fromLayer(CACurrentMediaTime(), None);
        self.root.setSpeed(0.);
        self.root.setTimeOffset(local);
        self.panel.windowNumber()
    }

    /// The rectangle in the panel's own coordinates, after moving the panel to the right screen.
    /// None when it is on no screen.
    fn place(&mut self, rect: CGRect) -> Option<CGRect> {
        let main_thread = MainThreadMarker::from(&*self.panel);
        let screens = NSScreen::screens(main_thread);
        // Accessibility coordinates start at the top left of the first screen, Cocoa's at its bottom left.
        let first = screens.firstObject()?.frame();
        let cocoa = CGRect::new(
            CGPoint::new(rect.origin.x, first.size.height - rect.origin.y - rect.size.height),
            rect.size,
        );
        let middle = CGPoint::new(cocoa.origin.x + cocoa.size.width / 2., cocoa.origin.y + cocoa.size.height / 2.);
        let screen = screens.iter().map(|screen| screen.frame()).find(|frame| contains(*frame, middle))?;
        if screen != self.screen.get() {
            self.drop_words();
            self.caret_until = 0.;
            self.panel.setFrame_display(screen, false);
            self.screen.set(screen);
            if let Some(screen) = screens.iter().find(|candidate| candidate.frame() == screen) {
                self.root.setContentsScale(screen.backingScaleFactor());
            }
        }
        Some(CGRect::new(CGPoint::new(cocoa.origin.x - screen.origin.x, cocoa.origin.y - screen.origin.y), cocoa.size))
    }

    fn forget_stale(&mut self) {
        if self.stale.replace(false) {
            self.clear();
        }
    }

    fn drop_words(&mut self) {
        for (layer, _, _) in self.words.drain(..) {
            layer.removeFromSuperlayer();
        }
    }

    /// Shows the panel and orders it out once the last light is gone.
    fn lit(&mut self, until: f64) {
        match self.above {
            Some(number) => self.panel.orderWindow_relativeTo(objc2_app_kit::NSWindowOrderingMode::Above, number),
            None if !self.panel.isVisible() => self.panel.orderFrontRegardless(),
            None => {}
        }
        self.lit_until = self.lit_until.max(until);
        self.cancel_hide();
        let delay = self.lit_until - CACurrentMediaTime() + 0.05;
        // In the common modes, so that the panel also goes while a menu is open or a window is dragged.
        let modes = NSArray::from_retained_slice(&[NSString::from_str("kCFRunLoopCommonModes")]);
        // SAFETY: orderOut: takes one object argument, and nil is allowed; the modes are an array of strings.
        let _: () = unsafe {
            msg_send![&*self.panel, performSelector: sel!(orderOut:), withObject: None::<&AnyObject>, afterDelay: delay, inModes: &*modes]
        };
    }

    fn cancel_hide(&self) {
        // SAFETY: the documented NSObject class method, with the same target, selector and argument.
        let _: () = unsafe {
            msg_send![NSObject::class(), cancelPreviousPerformRequestsWithTarget: &*self.panel, selector: sel!(orderOut:), object: None::<&AnyObject>]
        };
    }
}

impl Drop for Glow {
    fn drop(&mut self) {
        stop_watching(self.front.take());
        self.cancel_hide();
        self.panel.close();
    }
}

/// Orders the panel out at once when another app comes to the front: the lights would stay over its window.
fn on_activate(panel: Retained<NSPanel>, stale: Rc<Cell<bool>>) -> Retained<ProtocolObject<dyn NSObjectProtocol>> {
    let block = RcBlock::new(move |_: NonNull<NSNotification>| {
        // NSWorkspace posts on the main thread; checked anyway, because the panel may only be used there.
        if MainThreadMarker::new().is_some() {
            stale.set(true);
            panel.orderOut(None);
        }
    });
    let center = NSWorkspace::sharedWorkspace().notificationCenter();
    // SAFETY: no object to filter by, no queue so it runs where it is posted (the main thread, checked above).
    unsafe {
        center.addObserverForName_object_queue_usingBlock(Some(NSWorkspaceDidActivateApplicationNotification), None, None, &block)
    }
}

fn stop_watching(observer: Option<Retained<ProtocolObject<dyn NSObjectProtocol>>>) {
    if let Some(observer) = observer {
        // SAFETY: the observer that addObserverForName gave back.
        unsafe { NSWorkspace::sharedWorkspace().notificationCenter().removeObserver(observer.as_ref()) };
    }
}

fn blue(alpha: CGFloat) -> CFRetained<CGColor> {
    CGColor::new_srgb(BLUE.0, BLUE.1, BLUE.2, alpha)
}

/// An opacity animation through three `values`, eased out at the end, which ends at the layer's own
/// opacity of 0.
fn fade(values: &[f64; 3], times: &[f64; 3], duration: f64) -> Retained<CAKeyframeAnimation> {
    let animation = CAKeyframeAnimation::animationWithKeyPath(Some(&NSString::from_str("opacity")));
    let values: Vec<_> = values.iter().map(|value| NSNumber::new_f64(*value)).collect();
    let values = NSArray::from_retained_slice(&values);
    // SAFETY: an array of numbers is an array of objects, and opacity takes numbers.
    unsafe { animation.setValues(Some(&Retained::cast_unchecked::<NSArray>(values))) };
    let times: Vec<_> = times.iter().map(|time| NSNumber::new_f64(*time)).collect();
    animation.setKeyTimes(Some(&NSArray::from_retained_slice(&times)));
    // SAFETY: Apple constants.
    let curves = unsafe { [kCAMediaTimingFunctionLinear, kCAMediaTimingFunctionEaseOut] }
        .map(CAMediaTimingFunction::functionWithName);
    animation.setTimingFunctions(Some(&NSArray::from_retained_slice(&curves)));
    animation.setDuration(duration);
    // SAFETY: an Apple constant.
    animation.setFillMode(unsafe { kCAFillModeBoth });
    animation
}

fn without_actions(change: impl FnOnce()) {
    CATransaction::begin();
    CATransaction::setDisableActions(true);
    change();
    CATransaction::commit();
}

fn inset(rect: CGRect, dx: CGFloat, dy: CGFloat) -> CGRect {
    CGRect::new(
        CGPoint::new(rect.origin.x + dx, rect.origin.y + dy),
        CGSize::new((rect.size.width - 2. * dx).max(0.), (rect.size.height - 2. * dy).max(0.)),
    )
}

fn contains(rect: CGRect, at: CGPoint) -> bool {
    (rect.origin.x..rect.origin.x + rect.size.width).contains(&at.x)
        && (rect.origin.y..rect.origin.y + rect.size.height).contains(&at.y)
}

/// Whether `next` is where text goes on after `last` (both in Cocoa coordinates, y up): further along the
/// same line, or at the start of one of the next lines.
fn follows(last: CGRect, next: CGRect) -> bool {
    let height = last.size.height.max(1.);
    let (last_middle, next_middle) = (last.origin.y + height / 2., next.origin.y + next.size.height / 2.);
    let down = last_middle - next_middle;
    let same_line = down.abs() < height / 2.;
    (same_line && next.origin.x >= last.origin.x - 2.) || (down >= height / 2. && down <= height * 3.)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f64, y: f64) -> CGRect {
        CGRect::new(CGPoint::new(x, y), CGSize::new(40., 20.))
    }

    #[test]
    fn text_goes_on_along_the_line_or_below() {
        assert!(follows(rect(100., 500.), rect(150., 500.)));
        assert!(follows(rect(300., 500.), rect(10., 478.)));
        // Scrolled up a line, or the window moved sideways.
        assert!(!follows(rect(100., 500.), rect(150., 522.)));
        assert!(!follows(rect(100., 500.), rect(40., 500.)));
        assert!(!follows(rect(100., 500.), rect(100., 300.)));
    }
}
