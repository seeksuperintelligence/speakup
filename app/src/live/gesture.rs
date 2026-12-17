//! What a press of the shortcut means. Pure logic: it gets key events with their time and answers what
//! to do, so every case can be tested without a keyboard.
//!
//! Hold: talk while the key is down. A quick double press keeps listening until the next press.
//! Press: one press starts, the next one stops.
//!
//! The microphone opens on the very first press, so the first word is never cut. The pill and the sound
//! wait until the press means talking: with Command as the shortcut, Command-C and Command-click start
//! a dictation that is thrown away again before anybody sees it.

use speakup_core::Trigger;
use std::time::{Duration, Instant};

/// Shorter than this is a tap, not a word.
const TAP: Duration = Duration::from_millis(280);
/// A second press this soon after a tap means "keep listening".
const AGAIN: Duration = Duration::from_millis(400);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Nothing,
    Start,
    /// Start, but show nothing yet: it may still turn out to be a tap or another shortcut.
    Listen,
    /// What `Listen` started is meant: show it.
    Show,
    /// Finish and type what was said.
    Finish,
    /// Throw it away without a word, it was only a tap.
    Drop,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Now {
    #[default]
    Idle,
    /// The key is down since then. Shown once it was held long enough to mean it.
    Held { since: Instant, shown: bool },
    /// A tap ended. Listening goes on for a moment, in case a second press follows.
    Tapped(Instant),
    /// Listening without the key.
    Free {
        /// The press that started it is still down, so its release must not end anything.
        down: bool,
    },
}

#[derive(Debug, Default)]
pub struct Gesture {
    now: Now,
}

impl Gesture {
    pub fn down(&mut self, trigger: Trigger, at: Instant) -> Act {
        let (next, act) = match (self.now, trigger) {
            (Now::Idle, Trigger::Hold) => (Now::Held { since: at, shown: false }, Act::Listen),
            (Now::Idle, Trigger::Press) => (Now::Free { down: true }, Act::Start),
            (Now::Tapped(_), _) => (Now::Free { down: true }, Act::Show),
            (Now::Free { .. }, _) => (Now::Idle, Act::Finish),
            // A repeated press without a release in between.
            (held @ Now::Held { .. }, _) => (held, Act::Nothing),
        };
        self.now = next;
        act
    }

    pub fn up(&mut self, at: Instant) -> Act {
        match self.now {
            Now::Held { since, .. } if at.duration_since(since) < TAP => {
                self.now = Now::Tapped(at);
                Act::Nothing
            }
            Now::Held { .. } => {
                self.now = Now::Idle;
                Act::Finish
            }
            Now::Free { .. } => {
                self.now = Now::Free { down: false };
                Act::Nothing
            }
            Now::Idle | Now::Tapped(_) => Act::Nothing,
        }
    }

    /// When `tick` has to be called, if it has to.
    pub fn waits_until(&self) -> Option<Instant> {
        match self.now {
            Now::Tapped(at) => Some(at + AGAIN),
            Now::Held { since, shown: false } => Some(since + TAP),
            _ => None,
        }
    }

    /// Time has passed: a tap that was not followed by a second press meant nothing, and a key held this
    /// long means talking.
    pub fn tick(&mut self, at: Instant) -> Act {
        match (self.now, self.waits_until()) {
            (_, Some(until)) if at < until => Act::Nothing,
            (Now::Tapped(_), _) => {
                self.now = Now::Idle;
                Act::Drop
            }
            (Now::Held { since, shown: false }, _) => {
                self.now = Now::Held { since, shown: true };
                Act::Show
            }
            _ => Act::Nothing,
        }
    }

    /// The dictation was started by something else, such as the menu: the next press ends it.
    pub fn started_elsewhere(&mut self) {
        self.now = Now::Free { down: false };
    }

    /// The dictation is over, for whatever reason.
    pub fn reset(&mut self) {
        self.now = Now::Idle;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Keys(Gesture, Instant, Trigger);

    impl Keys {
        fn new(trigger: Trigger) -> Self {
            Keys(Gesture::default(), Instant::now(), trigger)
        }
        fn at(&self, ms: u64) -> Instant {
            self.1 + Duration::from_millis(ms)
        }
        fn down(&mut self, ms: u64) -> Act {
            let at = self.at(ms);
            self.0.down(self.2, at)
        }
        fn up(&mut self, ms: u64) -> Act {
            let at = self.at(ms);
            self.0.up(at)
        }
        fn tick(&mut self, ms: u64) -> Act {
            let at = self.at(ms);
            self.0.tick(at)
        }
    }

    #[test]
    fn hold_and_let_go() {
        let mut k = Keys::new(Trigger::Hold);
        assert_eq!(k.down(0), Act::Listen);
        assert_eq!(k.down(90), Act::Nothing);
        assert_eq!(k.tick(279), Act::Nothing);
        assert_eq!(k.tick(280), Act::Show);
        assert_eq!(k.tick(400), Act::Nothing);
        assert_eq!(k.up(2000), Act::Finish);
        assert_eq!(k.down(3000), Act::Listen);
        // Let go before the moment came that would have shown it.
        assert_eq!(k.up(3500), Act::Finish);
    }

    #[test]
    fn a_single_tap_is_thrown_away() {
        let mut k = Keys::new(Trigger::Hold);
        assert_eq!(k.down(0), Act::Listen);
        assert_eq!(k.up(100), Act::Nothing);
        // Never shown.
        assert_eq!(k.tick(280), Act::Nothing);
        assert_eq!(k.tick(300), Act::Nothing);
        assert_eq!(k.tick(500), Act::Drop);
        assert_eq!(k.down(900), Act::Listen);
    }

    #[test]
    fn two_quick_presses_keep_listening() {
        let mut k = Keys::new(Trigger::Hold);
        assert_eq!(k.down(0), Act::Listen);
        assert_eq!(k.up(100), Act::Nothing);
        assert_eq!(k.down(250), Act::Show);
        assert_eq!(k.up(350), Act::Nothing);
        assert_eq!(k.tick(5000), Act::Nothing);
        assert_eq!(k.down(9000), Act::Finish);
        // The release of the press that ended it starts nothing.
        assert_eq!(k.up(9100), Act::Nothing);
        assert_eq!(k.down(9500), Act::Listen);
    }

    #[test]
    fn press_once_to_start_and_once_to_stop() {
        let mut k = Keys::new(Trigger::Press);
        assert_eq!(k.down(0), Act::Start);
        assert_eq!(k.up(80), Act::Nothing);
        assert_eq!(k.down(4000), Act::Finish);
        assert_eq!(k.up(4080), Act::Nothing);
    }

    /// Command-C with Command as the shortcut: the app throws the dictation away (`reset`) on the
    /// interruption, and the release that still follows must do nothing.
    #[test]
    fn another_shortcut_is_never_shown() {
        let mut k = Keys::new(Trigger::Hold);
        assert_eq!(k.down(0), Act::Listen);
        k.0.reset();
        assert_eq!(k.tick(280), Act::Nothing);
        assert_eq!(k.up(900), Act::Nothing);
        assert_eq!(k.tick(2000), Act::Nothing);
        assert_eq!(k.down(3000), Act::Listen);
    }

    #[test]
    fn started_from_the_menu_the_key_still_ends_it() {
        let mut k = Keys::new(Trigger::Hold);
        k.0.started_elsewhere();
        assert_eq!(k.down(1000), Act::Finish);
    }
}
