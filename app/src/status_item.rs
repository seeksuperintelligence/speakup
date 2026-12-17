//! The menu bar item. Plain AppKit through objc2: GPUI has no API for it, and it needs no extra crate.
//!
//! Clicks do not call GPUI directly. They go through a channel that a `cx.spawn` task reads, so they can
//! never land in the middle of a GPUI update and panic with "already borrowed".

use futures::channel::mpsc::UnboundedSender;
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained, runtime::AnyObject, sel,
};
use objc2_app_kit::{
    NSApplication, NSControlStateValueOff, NSControlStateValueOn, NSEventMask, NSEventModifierFlags, NSEventTrackingRunLoopMode, NSEventType, NSImage,
    NSMenu, NSMenuItem, NSStatusBar, NSStatusItem, NSVariableStatusItemLength,
};
use objc2_foundation::{NSArray, NSData, NSObject, NSObjectProtocol, NSSize, NSString, ns_string};
use std::cell::{Cell, RefCell};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusEvent {
    Open,
    ToggleRecording,
    /// Put the last dictation on the clipboard.
    CopyLast,
    /// The input at this place in the Microphone submenu: 0 is "Same as the Mac", then the inputs in order.
    Microphone(usize),
    Quit,
}

struct Ivars {
    events: UnboundedSender<StatusEvent>,
    item: Retained<NSStatusItem>,
    /// The menu says "Stop" instead of "Start talking".
    listening: Cell<bool>,
    /// There is a dictation to copy.
    has_last: Cell<bool>,
    /// The Microphone submenu, and the place of the chosen one in it.
    mics: RefCell<(Vec<String>, usize)>,
    /// For tests: close the next menu by itself after this many seconds.
    close_after: Cell<Option<f64>>,
}

define_class!(
    // SAFETY: NSObject has no subclassing rules, and the type does not implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "SpeakUpStatusTarget"]
    #[ivars = Ivars]
    struct Target;

    unsafe impl NSObjectProtocol for Target {}

    impl Target {
        #[unsafe(method(clicked:))]
        fn clicked(&self, _sender: Option<&AnyObject>) {
            let event = NSApplication::sharedApplication(self.mtm()).currentEvent();
            let right = event.is_some_and(|event| {
                event.r#type() == NSEventType::RightMouseUp
                    || event.modifierFlags().contains(NSEventModifierFlags::Control)
            });
            if right { self.show_menu() } else { self.send(StatusEvent::Open) }
        }

        // Our own selectors, not `cut:` or `close:`: GPUI 0.3.0 swizzles those standard ones for its menus.
        #[unsafe(method(openFromMenu:))]
        fn open_from_menu(&self, _sender: Option<&AnyObject>) {
            self.send(StatusEvent::Open);
        }

        #[unsafe(method(toggleFromMenu:))]
        fn toggle_from_menu(&self, _sender: Option<&AnyObject>) {
            self.send(StatusEvent::ToggleRecording);
        }

        #[unsafe(method(copyLastFromMenu:))]
        fn copy_last_from_menu(&self, _sender: Option<&AnyObject>) {
            self.send(StatusEvent::CopyLast);
        }

        #[unsafe(method(micFromMenu:))]
        fn mic_from_menu(&self, sender: Option<&NSMenuItem>) {
            if let Some(item) = sender {
                self.send(StatusEvent::Microphone(item.tag() as usize));
            }
        }

        #[unsafe(method(quitFromMenu:))]
        fn quit_from_menu(&self, _sender: Option<&AnyObject>) {
            self.send(StatusEvent::Quit);
        }

        #[unsafe(method(showMenu:))]
        fn show_menu_later(&self, _sender: Option<&AnyObject>) {
            self.show_menu();
        }
    }
);

impl Target {
    fn send(&self, event: StatusEvent) {
        self.ivars().events.unbounded_send(event).ok();
    }

    fn entry(&self, title: &str, action: objc2::runtime::Sel) -> Retained<NSMenuItem> {
        let entry = NSMenuItem::new(self.mtm());
        entry.setTitle(&NSString::from_str(title));
        // SAFETY: the target implements every selector given here and outlives the menu.
        unsafe {
            entry.setAction(Some(action));
            entry.setTarget(Some(self));
        }
        entry
    }

    /// "Same as the Mac", then every input, with a check at the one in use, as in the footer's list.
    fn microphones(&self) -> Retained<NSMenu> {
        let menu = NSMenu::new(self.mtm());
        menu.setAutoenablesItems(false);
        let (names, chosen) = &*self.ivars().mics.borrow();
        for (place, name) in std::iter::once("Same as the Mac").chain(names.iter().map(String::as_str)).enumerate() {
            let entry = self.entry(name, sel!(micFromMenu:));
            entry.setTag(place as isize);
            entry.setState(if place == *chosen { NSControlStateValueOn } else { NSControlStateValueOff });
            menu.addItem(&entry);
            if place == 0 && !names.is_empty() {
                menu.addItem(&NSMenuItem::separatorItem(self.mtm()));
            }
        }
        menu
    }

    /// A status item with a menu opens it on every click. To keep the left click for ourselves, the menu
    /// is attached only for the moment of a right click.
    fn show_menu(&self) {
        let item = &self.ivars().item;
        let menu = NSMenu::new(self.mtm());
        menu.setAutoenablesItems(false);
        let listening = self.ivars().listening.get();
        menu.addItem(&self.entry("Open SpeakUp", sel!(openFromMenu:)));
        menu.addItem(&self.entry(if listening { "Stop" } else { "Start talking" }, sel!(toggleFromMenu:)));
        let copy = self.entry("Copy last dictation", sel!(copyLastFromMenu:));
        copy.setEnabled(self.ivars().has_last.get());
        menu.addItem(&copy);
        let microphone = NSMenuItem::new(self.mtm());
        microphone.setTitle(ns_string!("Microphone"));
        microphone.setSubmenu(Some(&self.microphones()));
        menu.addItem(&microphone);
        menu.addItem(&NSMenuItem::separatorItem(self.mtm()));
        menu.addItem(&self.entry("Quit SpeakUp", sel!(quitFromMenu:)));
        if let Some(seconds) = self.ivars().close_after.take() {
            // SAFETY: the mode string is a constant, and `cancelTracking` takes no argument.
            unsafe {
                let modes = NSArray::from_slice(&[NSEventTrackingRunLoopMode]);
                let _: () = msg_send![&*menu, performSelector: sel!(cancelTracking), withObject: None::<&AnyObject>,
                    afterDelay: seconds, inModes: &*modes];
            }
        }
        item.setMenu(Some(&menu));
        if let Some(button) = item.button(self.mtm()) {
            // SAFETY: a plain click without a sender. It returns when the menu closes.
            unsafe { button.performClick(None) };
        }
        item.setMenu(None);
    }
}

/// Our own mark: sound that ends in a text cursor, the same as on the app icon.
fn mark(svg: &'static [u8], width: f64, label: &NSString) -> Option<Retained<NSImage>> {
    let image = NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(svg))?;
    image.setSize(NSSize::new(width, 18.));
    image.setTemplate(true);
    image.setAccessibilityDescription(Some(label));
    Some(image)
}

pub struct StatusItem {
    item: Retained<NSStatusItem>,
    idle: Option<Retained<NSImage>>,
    listening: Option<Retained<NSImage>>,
    target: Retained<Target>,
}

impl StatusItem {
    pub fn new(events: UnboundedSender<StatusEvent>) -> Option<Self> {
        let main_thread = MainThreadMarker::new()?;
        let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
        let target = Target::alloc(main_thread).set_ivars(Ivars {
            events,
            item: item.clone(),
            listening: Cell::new(false),
            has_last: Cell::new(false),
            mics: RefCell::default(),
            close_after: Cell::new(None),
        });
        // SAFETY: the plain NSObject initializer.
        let target: Retained<Target> = unsafe { msg_send![super(target), init] };
        let button = item.button(main_thread)?;
        // SAFETY: the target implements `clicked:` and lives as long as the item, in the same struct.
        unsafe {
            button.setTarget(Some(&target));
            button.setAction(Some(sel!(clicked:)));
        }
        button.sendActionOn(NSEventMask::LeftMouseUp | NSEventMask::RightMouseUp);
        let this = Self {
            item,
            idle: mark(include_bytes!("../assets/icon/menu.svg"), 18., ns_string!("SpeakUp")),
            listening: mark(include_bytes!("../assets/icon/menu-listening.svg"), 22., ns_string!("SpeakUp is listening")),
            target,
        };
        this.set_recording(false);
        Some(this)
    }

    /// Changes the icon. Both are template images, so macOS colours them for light and dark menu bars.
    pub fn set_recording(&self, recording: bool) {
        self.target.ivars().listening.set(recording);
        let Some(button) = self.item.button(self.target.mtm()) else { return };
        let (image, label) = if recording {
            (&self.listening, ns_string!("SpeakUp is listening"))
        } else {
            (&self.idle, ns_string!("SpeakUp"))
        };
        button.setImage(image.as_deref());
        button.setToolTip(Some(label));
    }

    /// What the menu offers: whether there is a dictation to copy, the inputs by name, and the place of
    /// the chosen one (0 is "Same as the Mac", then the inputs). It is built from this when it opens.
    pub fn set_menu(&self, has_last: bool, mics: Vec<String>, chosen: usize) {
        let ivars = self.target.ivars();
        ivars.has_last.set(has_last);
        *ivars.mics.borrow_mut() = (mics, chosen);
    }

    /// For tests: does what a left click does, without the mouse.
    pub fn click(&self) {
        if let Some(button) = self.item.button(self.target.mtm()) {
            // SAFETY: as in `show_menu`.
            unsafe { button.performClick(None) };
        }
    }

    /// For tests: opens the menu as a right click does and closes it after `seconds`. It starts from a run
    /// loop timer, like a real click, and not from inside a GPUI task: a menu runs its own event loop, and
    /// GPUI's tasks stand still if that loop is started from one of them.
    pub fn open_menu_for(&self, seconds: f64) {
        self.target.ivars().close_after.set(Some(seconds));
        // SAFETY: the target implements `showMenu:`.
        unsafe {
            let _: () = msg_send![&*self.target, performSelector: sel!(showMenu:), withObject: None::<&AnyObject>, afterDelay: 0.0f64];
        }
    }
}

impl Drop for StatusItem {
    fn drop(&mut self) {
        NSStatusBar::systemStatusBar().removeStatusItem(&self.item);
    }
}
