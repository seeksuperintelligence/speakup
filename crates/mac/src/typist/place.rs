//! What has the keyboard, and may we type there?

use crate::apps;
use crate::ax::{self, Ax};
use crate::text::{joins_word, mid_sentence};
use std::time::{Duration, Instant};

/// What the next words would meet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    /// A text field in this app.
    Field {
        app: Option<String>,
        /// The cursor touches a word, so the text should begin with a space. The caller puts it there.
        joins_word: bool,
        /// A sentence is under way, so no capital is needed.
        mid_sentence: bool,
    },
    Password,
    /// No text field has the keyboard.
    Nowhere { app: Option<String> },
    NotAllowed,
}

/// Apps that take text but tell Accessibility little or nothing about it. Terminals draw their own
/// text and have no text field, and a remote desktop only shows a picture of another computer.
/// In these the focus on the app itself is the only sign there is, and it is enough: they have
/// nearly always exactly one place where keys go. All other apps must show us a text field.
const PLAIN_APPS: &[&str] = &[
    "com.mitchellh.ghostty",
    "com.apple.Terminal",
    "com.googlecode.iterm2",
    "net.kovidgoyal.kitty",
    "org.alacritty",
    "com.github.wez.wezterm",
    "dev.warp.Warp-Stable",
    "co.zeit.hyper",
    "org.tabby",
    "com.raphaelamorim.rio",
    "com.neovide.neovide",
    "org.vim.MacVim",
    "org.gnu.Emacs",
    "dev.zed.Zed",
    "dev.zed.Zed-Preview",
    "com.sublimetext.4",
    "com.sublimetext.3",
    "com.microsoft.rdc.macos",
    "com.apple.ScreenSharing",
    "com.p5sys.jump.mac.viewer",
    "com.parallels.desktop.console",
    "com.utmapp.UTM",
    "com.vmware.fusion",
    "com.moonlight-stream.Moonlight",
];

/// The field the dictation began in, to find out later whether it still has the keyboard.
pub struct Target {
    /// The app that has the keyboard and gets the events.
    pub pid: i32,
    /// The active app at that moment. Another one while a panel such as Spotlight is open.
    front: Option<i32>,
    pub app: Option<String>,
    /// None in an app of `PLAIN_APPS` that has no field to show.
    field: Option<Ax>,
    frame: Option<[f64; 4]>,
}

/// Why typing has to wait.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wait {
    Elsewhere { app: Option<String> },
}

/// Looks at the keyboard focus. Answers in a few milliseconds in most apps, and in up to
/// `PATIENCE` in an Electron app that was never asked before.
pub fn find() -> (Place, Option<Target>) {
    if !ax::trusted() {
        return (Place::NotAllowed, None);
    }
    // Whoever talks to a locked Mac may not be its owner.
    if ax::locked() {
        return (Place::Password, None);
    }
    Ax::system().limit(0.25);
    let front = front_pid();
    let Some(pid) = keyboard_pid().or(front) else { return (Place::Nowhere { app: None }, None) };
    let app = apps::name(pid);
    // Asking ourselves would wait for our own main thread, which may be waiting for this answer.
    if pid == std::process::id() as i32 {
        return (Place::Nowhere { app }, None);
    }
    let plain = apps::bundle_id(pid).is_some_and(|id| PLAIN_APPS.contains(&id.as_str()));
    let field = editable(pid, plain);
    if field.as_ref().is_some_and(is_password) || secure_here(pid, front) {
        return (Place::Password, None);
    }
    if field.is_none() && !plain {
        return (Place::Nowhere { app }, None);
    }
    let before = field.as_ref().filter(|_| !plain).and_then(before_cursor).unwrap_or_default();
    let place = Place::Field { app: app.clone(), joins_word: joins_word(&before), mid_sentence: mid_sentence(&before) };
    let frame = field.as_ref().and_then(|f| f.frame().ok());
    (place, Some(Target { pid, front, app, field, frame }))
}

/// How long an app may take to build its accessibility tree after it was asked for one.
const PATIENCE: Duration = Duration::from_millis(350);

fn editable(pid: i32, plain: bool) -> Option<Ax> {
    let app = Ax::app(pid);
    let look = || app.element("AXFocusedUIElement").or_else(|_| Ax::system().element("AXFocusedUIElement")).ok().filter(takes_text);
    if let found @ Some(_) = look() {
        return found;
    }
    // Electron and Chromium build their tree only when a helper app asks for it. The other way to ask,
    // AXEnhancedUserInterface, also makes windows animate, which breaks tiling window managers.
    // Apps of other kinds refuse this, so nobody waits for them.
    if plain || !app.set_true("AXManualAccessibility") {
        return None;
    }
    let start = Instant::now();
    while start.elapsed() < PATIENCE {
        std::thread::sleep(Duration::from_millis(25));
        if let found @ Some(_) = look() {
            return found;
        }
    }
    None
}

/// Is this a field whose text can be changed?
fn takes_text(element: &Ax) -> bool {
    if is_password(element) {
        return true;
    }
    if element.boolean("AXEnabled") == Ok(false) {
        return false;
    }
    let role = element.string("AXRole").unwrap_or_default();
    let text_role = matches!(role.as_str(), "AXTextField" | "AXTextArea" | "AXComboBox" | "AXSearchField");
    let writable = element.can_set("AXValue") || element.can_set("AXSelectedText");
    (text_role && writable)
        // A rich text editor on a web page can have any role. Browsers say that it can be edited.
        || element.element("AXEditableAncestor").is_ok()
        || element.element("AXHighestEditableAncestor").is_ok()
        // Text views that apps draw themselves. A slider can be set too, but has no text cursor.
        || (writable && element.can_set("AXSelectedTextRange"))
}

fn is_password(element: &Ax) -> bool {
    element.string("AXSubrole").is_ok_and(|subrole| subrole == "AXSecureTextField")
}

/// Secure input is on, and it is the app in front that wants it. When another app forgot to switch it
/// off, the field in front of the user is still an ordinary one.
fn secure_here(pid: i32, front: Option<i32>) -> bool {
    ax::secure_input() && ax::secure_input_pid().is_none_or(|owner| owner == pid || Some(owner) == front)
}

fn before_cursor(field: &Ax) -> Option<String> {
    let (at, _) = field.range("AXSelectedTextRange").ok()?;
    let len = at.min(24);
    if len == 0 { None } else { field.text_in(at - len, len).ok() }
}

/// With `SPEAKUP_TARGET=<pid>` a rehearsal types into that app as if it was in front, so a test can type
/// into a window in the background and leave the keyboard to the person at the Mac.
#[cfg(feature = "rehearsal")]
fn stand_in() -> Option<i32> {
    std::env::var("SPEAKUP_TARGET").ok()?.parse().ok()
}
#[cfg(not(feature = "rehearsal"))]
fn stand_in() -> Option<i32> {
    None
}

fn front_pid() -> Option<i32> {
    stand_in().or_else(ax::front_pid)
}

fn keyboard_pid() -> Option<i32> {
    stand_in().or_else(ax::keyboard_pid)
}

impl Target {
    /// The text field, when the app shows one.
    pub fn field(&self) -> Option<&Ax> {
        self.field.as_ref()
    }

    /// May the next piece be typed? Takes microseconds, so it is asked before every piece.
    pub fn in_front(&self) -> Result<(), Wait> {
        let front = front_pid();
        if front != self.front {
            return Err(Wait::Elsewhere { app: front.and_then(apps::name) });
        }
        if secure_here(self.pid, self.front) {
            return Err(Wait::Elsewhere { app: self.app.clone() });
        }
        Ok(())
    }

    /// A panel of another app can take the keyboard while the active app stays the same.
    pub fn has_keyboard(&self) -> Result<(), Wait> {
        match keyboard_pid() {
            Some(pid) if pid != self.pid => Err(Wait::Elsewhere { app: apps::name(pid) }),
            // No answer says nothing. The app is busy, and it is still the active one.
            _ => Ok(()),
        }
    }

    /// Does the app still have a text field with the cursor? A dialog that closed takes its field with it,
    /// and keys sent then go nowhere. Asked before each run of letters, so a field that a web page rebuilt
    /// counts as well: any field is enough here, `same_field` looks closer.
    pub fn has_field(&self) -> Result<(), Wait> {
        let Some(field) = &self.field else { return Ok(()) };
        // Some apps tell their focus only to the system-wide element, as `editable` knows.
        let focus = Ax::app(self.pid).element("AXFocusedUIElement").or_else(|error| {
            Ax::system().element("AXFocusedUIElement").ok().filter(|now| now.pid() == Some(self.pid)).ok_or(error)
        });
        match focus {
            Ok(now) if now == *field || (!is_password(&now) && takes_text(&now)) => Ok(()),
            Err(CANNOT_COMPLETE) => Ok(()),
            _ => Err(Wait::Elsewhere { app: self.app.clone() }),
        }
    }

    /// Is the cursor still in the same field? Asked after the user clicked or typed, not all the time,
    /// because web pages may rebuild a field while text arrives.
    pub fn same_field(&self) -> Result<(), Wait> {
        let Some(field) = &self.field else { return Ok(()) };
        let away = || Wait::Elsewhere { app: self.app.clone() };
        let now = match Ax::app(self.pid).element("AXFocusedUIElement") {
            Ok(now) => now,
            // The app is too busy to answer.
            Err(CANNOT_COMPLETE) => return Ok(()),
            Err(_) => return Err(away()),
        };
        if now == *field {
            return Ok(());
        }
        // The page may have made a new element for the same field.
        let same_editor = || matches!((now.element("AXHighestEditableAncestor"), field.element("AXHighestEditableAncestor")), (Ok(a), Ok(b)) if a == b);
        let same_place = || now.frame().ok().zip(self.frame).is_some_and(|(now, then)| near(now, then));
        if !is_password(&now) && takes_text(&now) && (same_editor() || same_place()) { Ok(()) } else { Err(away()) }
    }
}

const CANNOT_COMPLETE: i32 = -25204;

/// Same left edge and width, and the top moved by no more than a line or two: a chat box grows upwards.
fn near(a: [f64; 4], b: [f64; 4]) -> bool {
    (a[0] - b[0]).abs() < 4. && (a[2] - b[2]).abs() < 4. && ((a[1] - b[1]).abs() < 60. || (a[1] + a[3] - b[1] - b[3]).abs() < 4.)
}
