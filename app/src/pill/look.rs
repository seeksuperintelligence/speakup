//! What the pill shows in every phase: the words, the sign and the button.

use crate::{
    app,
    assets::Icon,
    state::{self, Command, Outcome, Phase, Problem},
    window::Section,
};
use gpui::{App, SharedString};
use std::time::Duration;

#[derive(Clone, Debug, PartialEq)]
pub enum Look {
    /// The microphone is opening.
    Ready,
    /// The sound, or the words when they are not typed at the cursor.
    Listening { words: bool },
    /// The last words are being worked out.
    Working,
    Message(Message),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    pub icon: Icon,
    pub bad: bool,
    pub text: SharedString,
    pub button: Option<Button>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    ChooseMicrophone,
    GetModel,
    ChooseModel,
    AllowMicrophone,
    AllowTyping,
}

impl Button {
    pub fn label(self) -> &'static str {
        match self {
            Button::ChooseMicrophone => "Choose one",
            Button::GetModel => "Get a model",
            Button::ChooseModel => "Choose another",
            Button::AllowMicrophone | Button::AllowTyping => "Allow",
        }
    }

    pub fn press(self, cx: &mut App) {
        match self {
            Button::ChooseMicrophone => open(Section::Settings, cx),
            Button::GetModel | Button::ChooseModel => open(Section::Models, cx),
            Button::AllowMicrophone => state::act(Command::AllowMicrophone, cx),
            Button::AllowTyping => state::act(Command::AllowAccessibility, cx),
        }
    }
}

/// Opens the window on a page. The window may have to be made first, which takes a few frames.
fn open(section: Section, cx: &mut App) {
    let shell = app::shell(cx);
    shell.update(cx, |shell, cx| shell.open_main(true, cx));
    cx.spawn(async move |cx| {
        for _ in 0..100 {
            let there = cx.update(|cx| {
                let main = shell.read(cx).main?;
                main.update(cx, |view, window, cx| view.go(section, window, cx)).ok()
            });
            if there.is_some() {
                break;
            }
            cx.background_executor().timer(Duration::from_millis(20)).await;
        }
    })
    .detach();
}

/// Whether the pill is on screen in this phase. Typed or cancelled words need no word from it: it just leaves.
pub fn shows(phase: &Phase) -> bool {
    !matches!(phase, Phase::Idle | Phase::Done(Outcome::Typed { .. } | Outcome::Cancelled))
}

/// The message for a phase that has one. Each says the cause in at most 40 characters, and offers the
/// one button that fixes it.
pub fn message(phase: &Phase) -> Option<Message> {
    let (icon, bad, text, button) = match phase {
        Phase::Done(Outcome::Copied { .. }) => (Icon::Copy, false, "Copied. Press ⌘V", None),
        Phase::Done(Outcome::Nothing) => (Icon::Ear, false, "Nothing heard", None),
        Phase::Problem(problem) => match problem {
            Problem::NoModel => (Icon::Models, false, "No model yet", Some(Button::GetModel)),
            Problem::NoMicrophone => (Icon::MicOff, true, "No microphone", Some(Button::ChooseMicrophone)),
            Problem::MicrophoneNotAllowed => {
                (Icon::MicOff, true, "The microphone is not allowed", Some(Button::AllowMicrophone))
            }
            Problem::AccessibilityNotAllowed => (Icon::Type, true, "Typing is not allowed", Some(Button::AllowTyping)),
            Problem::Password => (Icon::Type, false, "Password field, nothing was typed", None),
            Problem::Stopped => (Icon::Models, true, "The model stopped. Try again", None),
            // Only the speech engine reports these. The long reason is in the log.
            Problem::Other(_) => (Icon::Models, true, "The model did not load", Some(Button::ChooseModel)),
        },
        _ => return None,
    };
    Some(Message { icon, bad, text: text.into(), button })
}

pub fn clock(seconds: u64) -> String {
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// The end of a long text. The cut moves in big steps, so the part that can be seen never shifts.
pub fn tail(text: &str) -> (usize, &str) {
    const STEP: usize = 120;
    let Some(at) = text.len().checked_sub(2 * STEP).map(|over| over / STEP * STEP).filter(|at| *at > 0) else {
        return (0, text);
    };
    let at = (at..=text.len()).find(|at| text.is_char_boundary(*at)).unwrap_or(0);
    let at = text[at..].find(' ').map_or(at, |space| at + space + 1);
    (at, &text[at..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_and_cancelled_leave_without_a_word() {
        for outcome in [Outcome::Typed { words: 8, app: Some("Messages".into()) }, Outcome::Cancelled] {
            let phase = Phase::Done(outcome);
            assert!(!shows(&phase) && message(&phase).is_none());
        }
        assert!(!shows(&Phase::Idle) && shows(&Phase::Opening) && shows(&Phase::Done(Outcome::Nothing)));
        assert_eq!(message(&Phase::Finishing), None);
    }

    #[test]
    fn problems_are_short_with_at_most_one_button() {
        let long = "The speech model could not be loaded. Choose another one under Models.".to_string();
        for problem in [
            Problem::NoModel,
            Problem::NoMicrophone,
            Problem::MicrophoneNotAllowed,
            Problem::AccessibilityNotAllowed,
            Problem::Password,
            Problem::Stopped,
            Problem::Other(long),
        ] {
            let message = message(&Phase::Problem(problem)).unwrap();
            assert!(message.text.chars().count() <= 40, "{}", message.text);
        }
    }

    #[test]
    fn the_tail_keeps_the_end_and_whole_words() {
        assert_eq!(tail("short"), (0, "short"));
        let long = "größe straße ".repeat(100);
        for end in (0..long.len()).filter(|end| long.is_char_boundary(*end)) {
            let (at, shown) = tail(&long[..end]);
            assert!(long[..end].ends_with(shown) && shown.len() <= 380);
            assert!(at == 0 || long.as_bytes()[at - 1] == b' ' || !shown.contains(' '));
        }
    }

    #[test]
    fn the_clock_counts_minutes() {
        assert_eq!((clock(2), clock(75), clock(3600)), ("0:02".into(), "1:15".into(), "60:00".into()));
    }
}
