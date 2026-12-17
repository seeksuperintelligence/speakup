//! The shortcut: its key cap and name. A click listens for a new one in place, Esc keeps the old one.

use crate::{
    state::{self, Command, Recorder},
    theme::{ActiveTheme, Theme, u},
    widgets::focus_ring,
};
use gpui::{App, Context, IntoElement, Role, SharedString, Subscription, Window, div, prelude::*};

/// Lives as long as the field is on screen. Leaving the page must give the keys back.
struct OnScreen {
    _gone: Subscription,
}

/// Keeps the shortcut as it was.
pub fn stop(cx: &mut App) {
    if state::state(cx).read(cx).recorder != Recorder::Off {
        state::act(Command::StopRecordingShortcut, cx);
    }
}

pub fn field<V: 'static>(window: &mut Window, cx: &mut Context<V>) -> impl IntoElement {
    window.use_keyed_state("recorder", cx, |_, cx| OnScreen { _gone: cx.on_release(|_, cx| stop(cx)) });
    let theme = *cx.theme();
    let state = state::state(cx).read(cx);
    let shortcut = &state.settings.shortcut;
    let recording = state.recorder != Recorder::Off;

    // The cap, the words next to it, and their colour.
    let (cap, name, color): (Option<String>, SharedString, _) = match &state.recorder {
        Recorder::Off => (Some(shortcut.symbol()), shortcut.label().into(), theme.text_2),
        Recorder::Waiting { held } if held.trim().is_empty() => (None, "Press a key".into(), theme.accent_text),
        Recorder::Waiting { held } => (Some(held.trim().to_string()), "Press a key".into(), theme.accent_text),
        Recorder::Refused { tried, why } => (Some(tried.clone()), (*why).into(), theme.red),
    };
    // "⌃⌥Space" already says everything, so it is not written twice.
    let cap = cap.filter(|cap| *cap != name.as_ref());

    div()
        .id("shortcut")
        .role(Role::Button)
        .aria_label(SharedString::from(format!("Shortcut, {name}")))
        .tab_index(0)
        .flex()
        .items_center()
        .gap(u(8.))
        .h(u(30.))
        .min_w_0()
        .rounded(u(6.))
        .text_color(color)
        .cursor_pointer()
        .when(!recording, |el| el.hover(move |style| style.text_color(theme.text)))
        .focus_visible(focus_ring(&theme))
        .children(cap.map(|cap| key_cap(cap, &theme)))
        .child(div().min_w_0().truncate().child(name))
        .on_click(|_, _, cx| {
            let off = state::state(cx).read(cx).recorder == Recorder::Off;
            state::act(if off { Command::RecordShortcut } else { Command::StopRecordingShortcut }, cx);
        })
        .when(recording, |el| {
            el.on_mouse_down_out(|_, _, cx| stop(cx)).capture_key_down(|event, _, cx| {
                // The real key listener sees Esc first. This one is for when it cannot.
                if event.keystroke.key == "escape" {
                    stop(cx);
                }
                cx.stop_propagation();
            })
        })
}

/// The key as a small cap, like in the footer.
fn key_cap(symbol: String, theme: &Theme) -> impl IntoElement + use<> {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .min_w(u(22.))
        .h(u(22.))
        .px(u(4.))
        .rounded(u(6.))
        .bg(theme.fill)
        .text_color(theme.text)
        .child(symbol)
}
