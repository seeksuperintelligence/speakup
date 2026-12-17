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
    AllowMicrophone,
    AllowTyping,
}

impl Button {
    pub fn label(self) -> &'static str {
        match self {
            Button::ChooseMicrophone => "Choose one",
            Button::GetModel => "Get a model",
            Button::AllowMicrophone | Button::AllowTyping => "Allow",
        }
    }

    pub fn press(self, cx: &mut App) {
        match self {
            Button::ChooseMicrophone => open(Section::Settings, cx),
            Button::GetModel => open(Section::Models, cx),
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

/// The message for a phase that has one.
pub fn message(phase: &Phase) -> Option<Message> {
    let (icon, bad, text, button) = match phase {
        Phase::Done(outcome) => {
            let (icon, text) = match outcome {
                Outcome::Typed { words, app } => (Icon::Check, typed(*words, app.as_deref())),
                Outcome::Copied { .. } => (Icon::Copy, "Copied. Press ⌘V".into()),
                Outcome::Nothing => (Icon::Ear, "Nothing heard".into()),
                Outcome::Cancelled => (Icon::Close, "Cancelled".into()),
            };
            (icon, false, text, None)
        }
        Phase::Problem(problem) => match problem {
            Problem::NoModel => (Icon::Models, false, "No model yet".into(), Some(Button::GetModel)),
            Problem::NoMicrophone => (Icon::MicOff, true, "No microphone".into(), Some(Button::ChooseMicrophone)),
            Problem::MicrophoneNotAllowed => {
                (Icon::MicOff, true, "The microphone is not allowed".into(), Some(Button::AllowMicrophone))
            }
            Problem::AccessibilityNotAllowed => {
                (Icon::Type, true, "Typing is not allowed".into(), Some(Button::AllowTyping))
            }
            Problem::Password => (Icon::Type, false, "Password field, nothing was typed".into(), None),
            Problem::Other(text) => (Icon::Close, true, one_line(text), None),
        },
        _ => return None,
    };
    Some(Message { icon, bad, text: text.into(), button })
}

fn typed(words: usize, app: Option<&str>) -> String {
    let words = if words == 1 { "1 word".into() } else { format!("{words} words") };
    match app {
        Some(app) => format!("{words} in {}", shorten(app, 28)),
        None => format!("{words} typed"),
    }
}

/// GPUI shapes one line at a time and does not accept line breaks in it.
fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn shorten(text: &str, most: usize) -> String {
    let text = one_line(text);
    if text.chars().count() <= most {
        return text;
    }
    let start: String = text.chars().take(most - 1).collect();
    format!("{}…", start.trim_end())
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
    fn says_what_happened() {
        let text = |phase: Phase| message(&phase).map(|message| message.text.to_string());
        assert_eq!(text(Phase::Done(Outcome::Typed { words: 1, app: Some("Messages".into()) })).unwrap(), "1 word in Messages");
        assert_eq!(text(Phase::Done(Outcome::Typed { words: 12, app: None })).unwrap(), "12 words typed");
        assert_eq!(text(Phase::Problem(Problem::Other("a\nb\r\n c".into()))).unwrap(), "a b c");
        assert_eq!(text(Phase::Finishing), None);
    }

    #[test]
    fn long_names_are_cut_between_letters() {
        assert_eq!(shorten("Übergrößenträger Übergrößenträger", 10), "Übergröße…");
        assert_eq!(shorten("Notes", 10), "Notes");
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
