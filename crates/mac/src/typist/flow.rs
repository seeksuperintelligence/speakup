//! When to type what. No system calls, so all of it can be tested with a pretend field.

use super::place::Wait;
use crate::text::{Typable, pieces};
use std::time::{Duration, Instant};

/// After the user's own last key, so that our words do not mix with theirs.
const USER_PAUSE: Duration = Duration::from_secs(1);

/// The field, real or pretend.
pub trait Desk {
    /// Asked before every piece, so it must be quick.
    fn in_front(&mut self) -> Result<(), Wait>;
    /// Asked once before each run of pieces. `field` asks for the closer look at the field itself.
    fn ready(&mut self, field: bool) -> Result<(), Wait>;
    fn put(&mut self, text: &str);
}

#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    /// Everything stands there.
    Done,
    /// The user is typing. Ask again then.
    Until(Instant),
    /// Another app or field has the keyboard.
    Away { app: Option<String> },
}

#[derive(Default)]
pub struct Flow {
    want: String,
    /// Bytes of `want` that were typed.
    done: usize,
    typable: Typable,
    user_typed: Option<Instant>,
    look_closer: bool,
}

impl Flow {
    /// Text only ever grows. Anything that would change what was typed is ignored.
    pub fn set(&mut self, text: &str) {
        if text.starts_with(&self.want[..self.done]) {
            self.want = text.to_string();
        }
    }

    pub fn user_typed(&mut self, now: Instant) {
        self.user_typed = Some(now);
        self.look_closer = true;
    }

    pub fn user_clicked(&mut self) {
        self.look_closer = true;
    }

    pub fn typed(&self) -> &str {
        &self.want[..self.done]
    }

    /// What `text` has beyond the words that were typed.
    pub fn missing<'a>(&self, text: &'a str) -> &'a str {
        let same: usize = self.typed().chars().zip(text.chars()).take_while(|(a, b)| a == b).map(|(a, _)| a.len_utf8()).sum();
        &text[same..]
    }

    /// Types as much as may be typed now.
    pub fn step(&mut self, now: Instant, desk: &mut impl Desk) -> Step {
        if self.done == self.want.len() {
            return Step::Done;
        }
        if let Some(until) = self.user_typed.map(|at| at + USER_PAUSE).filter(|until| *until > now) {
            return Step::Until(until);
        }
        if let Err(Wait::Elsewhere { app }) = desk.in_front().and_then(|()| desk.ready(self.look_closer)) {
            // Somebody else had the keyboard, so the field must be looked at again when it is back.
            self.look_closer = true;
            return Step::Away { app };
        }
        self.look_closer = false;
        for piece in pieces(&self.want[self.done..], 20) {
            if let Err(Wait::Elsewhere { app }) = desk.in_front() {
                self.look_closer = true;
                return Step::Away { app };
            }
            let text = self.typable.push(piece);
            if !text.is_empty() {
                desk.put(&text);
            }
            self.done += piece.len();
        }
        Step::Done
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Pretend {
        field: String,
        away: Option<&'static str>,
        wrong_field: bool,
        /// Another app comes to the front after this many pieces.
        leave_after: Option<usize>,
    }

    impl Desk for Pretend {
        fn in_front(&mut self) -> Result<(), Wait> {
            match self.away {
                Some(app) => Err(Wait::Elsewhere { app: Some(app.into()) }),
                None => Ok(()),
            }
        }
        fn ready(&mut self, field: bool) -> Result<(), Wait> {
            if field && self.wrong_field { Err(Wait::Elsewhere { app: None }) } else { Ok(()) }
        }
        fn put(&mut self, text: &str) {
            assert!(self.away.is_none(), "typed into another app");
            self.field += text;
            if let Some(left) = &mut self.leave_after {
                *left -= 1;
                if *left == 0 {
                    (self.away, self.leave_after) = (Some("Safari"), None);
                }
            }
        }
    }

    #[test]
    fn types_only_the_new_part() {
        let (mut flow, mut desk, now) = (Flow::default(), Pretend::default(), Instant::now());
        for text in ["Hello", "Hello", "Hello world,", "Hello world,\nthis is é 😀 fine"] {
            flow.set(text);
            assert_eq!(flow.step(now, &mut desk), Step::Done);
        }
        assert_eq!(desk.field, "Hello world, this is é 😀 fine");
        assert_eq!(flow.typed(), "Hello world,\nthis is é 😀 fine");
    }

    #[test]
    fn never_takes_anything_back() {
        let (mut flow, mut desk, now) = (Flow::default(), Pretend::default(), Instant::now());
        flow.set("I went to the see");
        flow.step(now, &mut desk);
        flow.set("I went to the sea today");
        assert_eq!(flow.step(now, &mut desk), Step::Done);
        assert_eq!(desk.field, "I went to the see");
        assert_eq!(flow.missing("I went to the sea today"), "a today");
        assert_eq!(flow.missing("I went to the see, yes"), ", yes");
    }

    #[test]
    fn waits_while_another_app_is_in_front() {
        let (mut flow, now) = (Flow::default(), Instant::now());
        let mut desk = Pretend { leave_after: Some(2), ..Default::default() };
        let text = "one two three four five six seven eight nine ten eleven twelve";
        flow.set(text);
        assert_eq!(flow.step(now, &mut desk), Step::Away { app: Some("Safari".into()) });
        assert!(desk.field.len() <= 40 && !desk.field.is_empty());
        assert_eq!(format!("{}{}", flow.typed(), flow.missing(text)), text);
        desk.away = None;
        assert_eq!(flow.step(now, &mut desk), Step::Done);
        assert_eq!(desk.field, text);
    }

    #[test]
    fn looks_at_the_field_after_a_click_and_after_coming_back() {
        let (mut flow, mut desk, now) = (Flow::default(), Pretend { wrong_field: true, ..Default::default() }, Instant::now());
        flow.set("a");
        assert_eq!(flow.step(now, &mut desk), Step::Done);
        flow.user_clicked();
        flow.set("ab");
        assert_eq!(flow.step(now, &mut desk), Step::Away { app: None });
        assert_eq!(flow.step(now, &mut desk), Step::Away { app: None });
        desk.wrong_field = false;
        assert_eq!(flow.step(now, &mut desk), Step::Done);
        (desk.away, desk.wrong_field) = (Some("Mail"), true);
        flow.set("abc");
        flow.step(now, &mut desk);
        desk.away = None;
        assert_eq!(flow.step(now, &mut desk), Step::Away { app: None });
        assert_eq!(desk.field, "ab");
    }

    #[test]
    fn the_users_own_keys_come_first() {
        let (mut flow, mut desk, now) = (Flow::default(), Pretend::default(), Instant::now());
        flow.set("words");
        flow.user_typed(now);
        assert_eq!(flow.step(now, &mut desk), Step::Until(now + USER_PAUSE));
        let later = now + Duration::from_millis(900);
        flow.user_typed(later);
        assert_eq!(flow.step(now + USER_PAUSE, &mut desk), Step::Until(later + USER_PAUSE));
        assert_eq!(flow.step(later + USER_PAUSE, &mut desk), Step::Done);
        assert_eq!(desk.field, "words");
    }
}
