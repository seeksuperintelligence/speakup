//! The shortcut: a button with its key and name. A click listens for a new one in place, Esc keeps the old one.

use crate::{
    state::{self, Command, Recorder},
    theme::{ActiveTheme, BUTTON, MEDIUM, RADIUS, u},
    widgets::{focus_ring, raised},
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

    // The key, the words next to it, and their colour.
    let (cap, name, color): (Option<String>, SharedString, _) = match &state.recorder {
        Recorder::Off => (Some(shortcut.symbol()), shortcut.label().into(), theme.text),
        Recorder::Waiting { held } if held.trim().is_empty() => (None, "Press a key".into(), theme.accent_text),
        Recorder::Waiting { held } => (Some(held.trim().to_string()), "Press a key".into(), theme.accent_text),
        Recorder::Refused { tried, why } => (Some(tried.clone()), (*why).into(), theme.red),
    };
    // "⌃⌥Space" already says everything, so it is not written twice.
    let cap = cap.filter(|cap| *cap != name.as_ref());

    // A button like `widgets::Button`, with the key's symbol where its icon would be. While it listens,
    // its edge is blue, like a field that has the keys.
    div()
        .id("shortcut")
        .role(Role::Button)
        .aria_label(SharedString::from(format!("Shortcut, {name}")))
        .tab_index(0)
        .flex()
        .items_center()
        .gap(u(8.))
        .h(u(BUTTON))
        .px(u(14.))
        .min_w_0()
        .rounded(u(RADIUS))
        .bg(theme.fill)
        .border_1()
        .border_color(if recording { theme.accent } else { theme.surface_border })
        .shadow(raised(&theme))
        .text_size(u(14.))
        .line_height(u(20.))
        .font_weight(MEDIUM)
        .text_color(color)
        .cursor_pointer()
        .when(!recording, |el| el.hover(move |style| style.bg(theme.fill_hover)).active(move |style| style.bg(theme.fill_active)))
        .focus_visible(focus_ring(&theme))
        .children(cap.map(|cap| div().flex_none().text_color(theme.text).child(cap)))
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
