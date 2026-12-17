//! What macOS must allow, and the one click that fixes it.

use super::mark;
use crate::{
    assets::Icon,
    state::{self, Command, Permission},
    theme::{ActiveTheme, u},
    widgets::Button,
};
use gpui::{App, Div, div, prelude::*};

pub fn list(cx: &App) -> Div {
    let theme = *cx.theme();
    let allowed = state::state(cx).read(cx).allowed;
    let good = |name: &'static str| {
        div().flex().items_center().gap(u(7.)).child(mark(Icon::Check, theme.accent_text)).child(name)
    };
    if allowed.everything() {
        return div().flex().items_center().gap(u(24.)).h(u(super::LINE)).ml(u(-3.)).child(good("Microphone")).child(good("Typing"));
    }
    let missing = |id: &'static str, name: &'static str, why: &'static str, button: &'static str, command: Command| {
        div()
            .flex()
            .items_center()
            .gap(u(7.))
            .child(mark(Icon::Close, theme.red))
            .child(name)
            .child(div().flex_1().min_w_0().ml(u(7.)).truncate().text_color(theme.text_3).child(why))
            .child(Button::new(id).label(button).on_click(move |_, _, cx| state::act(command.clone(), cx)))
    };
    let microphone = match allowed.microphone {
        Permission::Granted => good("Microphone"),
        Permission::Unasked => missing("allow-mic", "Microphone", "So it can hear you", "Allow", Command::AllowMicrophone),
        Permission::Denied | Permission::Partial => {
            missing("allow-mic", "Microphone", "So it can hear you", "Open System Settings", Command::AllowMicrophone)
        }
    };
    let typing = match allowed.accessibility {
        Permission::Granted => good("Typing"),
        _ => missing("allow-typing", "Typing", "So it can type for you", "Open System Settings", Command::AllowAccessibility),
    };
    div()
        .flex()
        .flex_col()
        .ml(u(-3.))
        .child(microphone.h(u(super::LINE)))
        .child(typing.h(u(super::LINE)))
        .children(steps(allowed.accessibility).map(|steps| div().pl(u(23.)).pb(u(8.)).text_color(theme.text_3).child(steps)))
}

/// Where to click. macOS hides this one well, and "Choose Apps" in it looks right but is not.
fn steps(typing: Permission) -> Option<&'static str> {
    match typing {
        Permission::Granted => None,
        Permission::Partial => Some(
            "Almost. SpeakUp may only use the apps you picked, so the shortcut stays silent. Click the i next to SpeakUp and turn on Control Your Entire Mac and All Apps.",
        ),
        Permission::Unasked | Permission::Denied => Some(
            "In Privacy & Security, open System & App Protection Override, add SpeakUp, and choose Override System Protections.",
        ),
    }
}
