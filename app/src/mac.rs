//! The few things GPUI does not offer on macOS, done on the real NSWindow with objc2.
//! Everything here must run on the main thread, which is where GPUI calls our code anyway.

use gpui::{App, Bounds, DisplayId, Pixels, Window, point, px, size};
use objc2::{MainThreadMarker, rc::Retained};
use objc2_app_kit::{
    NSAppearance, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSApplication, NSEvent, NSPanel, NSScreen, NSStatusWindowLevel, NSView, NSWindow, NSWindowAnimationBehavior, NSWindowCollectionBehavior,
    NSWindowStyleMask, NSWorkspace,
};
use objc2_foundation::{NSPoint, NSRect, NSSize};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use speakup_core::Look;

/// The NSWindow behind a GPUI window.
pub fn ns_window(window: &Window) -> Option<Retained<NSWindow>> {
    // Spelled out, because `Window` also has its own `window_handle()` that returns something else.
    let handle = HasWindowHandle::window_handle(window).ok()?;
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else { return None };
    // SAFETY: GPUI hands out its live GPUIView, and we are on the main thread.
    let view: &NSView = unsafe { handle.ns_view.cast().as_ref() };
    view.window()
}

/// Turns a GPUI popup window into an overlay: above everything, on every Space and over full screen
/// apps, never key, and clicks fall through to whatever is below.
pub fn make_overlay(window: &NSWindow) {
    // GPUI made it a titled panel, which brings a system shadow and corner mask. `NonactivatingPanel`
    // was set when the panel was created, which is the only moment macOS takes it into account.
    window.setStyleMask(NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel);
    window.setHasShadow(false);
    window.setOpaque(false);
    window.setIgnoresMouseEvents(true);
    // The level of menu bar extras: above normal and floating windows and the Dock.
    window.setLevel(NSStatusWindowLevel);
    window.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::CanJoinAllApplications
            | NSWindowCollectionBehavior::FullScreenAuxiliary
            | NSWindowCollectionBehavior::Stationary
            | NSWindowCollectionBehavior::IgnoresCycle,
    );
    window.setHidesOnDeactivate(false);
    window.setAnimationBehavior(NSWindowAnimationBehavior::None);
    window.setExcludedFromWindowsMenu(true);
    // A click on a button in it must not take the keyboard from the app you write in.
    if let Some(panel) = window.downcast_ref::<NSPanel>() {
        panel.setBecomesKeyOnlyIfNeeded(true);
    }
}

/// Shows a window without activating our app or making the window key.
pub fn show_without_focus(window: &NSWindow) {
    window.orderFrontRegardless();
}

pub fn hide(window: &NSWindow) {
    window.orderOut(None);
}

/// Whether clicks go to whatever is below the window.
pub fn let_clicks_through(window: &NSWindow, through: bool) {
    if window.ignoresMouseEvents() != through {
        window.setIgnoresMouseEvents(through);
    }
}

/// Where the pointer is, in points from the middle of the window, right and up.
pub fn pointer_from_middle(window: &NSWindow) -> (f64, f64) {
    let (frame, pointer) = (window.frame(), NSEvent::mouseLocation());
    (pointer.x - frame.origin.x - frame.size.width / 2., pointer.y - frame.origin.y - frame.size.height / 2.)
}

/// The user asked macOS for less movement. GPUI does not look at this setting by itself.
pub fn reduce_motion() -> bool {
    NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
}

/// The screen the user is working on: the one with the focused window, else the one with the pointer.
pub fn active_screen() -> Option<Retained<NSScreen>> {
    let main_thread = MainThreadMarker::new()?;
    NSScreen::mainScreen(main_thread).or_else(|| {
        let pointer = NSEvent::mouseLocation();
        NSScreen::screens(main_thread).into_iter().find(|screen| contains(screen.frame(), pointer))
    })
}

fn contains(rect: NSRect, at: NSPoint) -> bool {
    (rect.origin.x..rect.origin.x + rect.size.width).contains(&at.x)
        && (rect.origin.y..rect.origin.y + rect.size.height).contains(&at.y)
}

/// Puts a window at the bottom centre of a screen, `gap` points above the Dock or the screen edge.
pub fn place_bottom_center(window: &NSWindow, screen: &NSScreen, width: f64, height: f64, gap: f64) {
    let visible = screen.visibleFrame();
    let frame = NSRect::new(
        NSPoint::new(
            (visible.origin.x + (visible.size.width - width) / 2.).round(),
            (visible.origin.y + gap).round(),
        ),
        NSSize::new(width, height),
    );
    window.setFrame_display(frame, false);
}

/// Who has the keyboard right now. Only used to prove that the pill never changes it.
pub fn frontmost_app() -> String {
    NSWorkspace::sharedWorkspace()
        .frontmostApplication()
        .and_then(|app| app.localizedName())
        .map_or("none".into(), |name| name.to_string())
}

/// `bounds` moved so that it lies on the display, in the display's own coordinates (GPUI's convention).
pub fn fit_on_display(bounds: Bounds<Pixels>, display: DisplayId, cx: &App) -> Bounds<Pixels> {
    let Some(display) = cx.find_display(display) else { return bounds };
    let visible = display.visible_bounds();
    let wanted = size(bounds.size.width.min(visible.size.width), bounds.size.height.min(visible.size.height));
    let x = bounds.origin.x.clamp(visible.left(), (visible.right() - wanted.width).max(visible.left()));
    let y = bounds.origin.y.clamp(visible.top(), (visible.bottom() - wanted.height).max(visible.top()));
    Bounds::new(point(x.max(px(0.)), y), wanted)
}

#[repr(C)]
struct CGSize {
    width: f64,
    height: f64,
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    /// The physical size of a display in millimetres, or zero when the display does not tell.
    fn CGDisplayScreenSize(display: u32) -> CGSize;
}

/// How many points of the display make an inch on the glass. GPUI's display id is the CGDirectDisplayID.
pub fn points_per_inch(display: DisplayId, cx: &App) -> Option<f32> {
    let width = f32::from(cx.find_display(display)?.bounds().size.width);
    // SAFETY: a plain query that accepts any id and answers zero for unknown ones.
    let millimetres = unsafe { CGDisplayScreenSize(u64::from(display) as u32) }.width as f32;
    (millimetres > 50.).then(|| width / (millimetres / 25.4))
}

/// The standard About panel, with the version and the one promise that matters.
pub fn about() {
    use objc2_app_kit::{NSAboutPanelOptionApplicationVersion, NSAboutPanelOptionVersion, NSApplication};
    use objc2_foundation::{NSDictionary, NSString};
    let Some(main_thread) = MainThreadMarker::new() else { return };
    let version = NSString::from_str(env!("CARGO_PKG_VERSION"));
    let (build, promise) = (NSString::from_str(""), NSString::from_str("Nothing you say leaves this Mac."));
    // SAFETY: the statics are AppKit's own keys; "Copyright" is the documented key for that line.
    let keys: [&NSString; 3] =
        unsafe { [NSAboutPanelOptionApplicationVersion, NSAboutPanelOptionVersion, &NSString::from_str("Copyright")] };
    let values: [&objc2::runtime::AnyObject; 3] = [&version, &build, &promise];
    let options = NSDictionary::from_slices(&keys, &values);
    let app = NSApplication::sharedApplication(main_thread);
    // SAFETY: every value is an NSString, which is what these keys take.
    unsafe { app.orderFrontStandardAboutPanelWithOptions(&options) };
}

/// The smallest size the user can make a window, in points.
pub fn set_min_size(window: &Window, width: f32, height: f32) {
    if let Some(ns_window) = ns_window(window) {
        ns_window.setContentMinSize(NSSize::new(width as f64, height as f64));
    }
}

/// Makes every window of the app light or dark, or lets it follow the Mac again. With a window open this
/// calls straight back into GPUI, so it must not run while the App is borrowed.
pub fn set_look(look: Look) {
    let Some(main_thread) = MainThreadMarker::new() else { return };
    // SAFETY: both names are constants that AppKit always has.
    let name = unsafe {
        match look {
            Look::Auto => None,
            Look::Light => Some(NSAppearanceNameAqua),
            Look::Dark => Some(NSAppearanceNameDarkAqua),
        }
    };
    let appearance = name.and_then(|name| NSAppearance::appearanceNamed(name));
    NSApplication::sharedApplication(main_thread).setAppearance(appearance.as_deref());
}
