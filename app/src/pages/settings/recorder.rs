//! The shortcut field. It listens in place: click it, press a key, done.

use super::{control, hint_text};
use crate::{
    state::{self, Command, Permission, Recorder},
    theme::{ActiveTheme, RADIUS, u},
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

pub fn field<V: 'static>(
    show_permissions: impl Fn(&(), &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut Context<V>,
) -> impl IntoElement {
    window.use_keyed_state("recorder", cx, |_, cx| OnScreen { _gone: cx.on_release(|_, cx| stop(cx)) });
    let theme = *cx.theme();
    let state = state::state(cx).read(cx);
    let shortcut = &state.settings.shortcut;
    let allowed = state.allowed.accessibility == Permission::Granted;
    let recording = state.recorder != Recorder::Off;

    // What the cap shows, the text next to it, the hint, and the color of the edge.
    let (cap, name, hint, edge): (Option<SharedString>, SharedString, SharedString, _) = match &state.recorder {
        Recorder::Off if !allowed => (
            Some(shortcut.symbol().into()),
            shortcut.label().into(),
            "Works after you allow it below".into(),
            theme.line,
        ),
        Recorder::Off => (Some(shortcut.symbol().into()), shortcut.label().into(), "Click, then press a key".into(), theme.line),
        Recorder::Waiting { held } if held.is_empty() => {
            (None, "Press a key".into(), format!("Esc keeps {}", shortcut.label()).into(), theme.accent)
        }
        Recorder::Waiting { held } => (None, format!("{} …", held.trim_end()).into(), "Let go, or add a key".into(), theme.accent),
        Recorder::Refused { tried, why } => (None, tried.clone().into(), (*why).into(), theme.red),
    };
    // "⌃⌥Space" already says everything, so it is not written twice.
    let cap = cap.filter(|cap| *cap != name);

    control()
        .child(
            div()
                .id("shortcut")
                .role(Role::Button)
                .aria_label(SharedString::from(format!("Shortcut, {name}")))
                .tab_index(0)
                .flex()
                .flex_none()
                .items_center()
                .gap(u(8.))
                .h(u(30.))
                .when(cap.is_some(), |el| el.pl(u(3.)))
                .when(cap.is_none(), |el| el.pl(u(10.)))
                .pr(u(10.))
                .rounded(u(RADIUS))
                .border_1()
                .border_color(edge)
                .bg(theme.fill_2)
                .cursor_pointer()
                .hover(move |style| style.bg(theme.fill))
                .focus_visible(focus_ring(&theme))
                .children(cap.map(|cap| {
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .min_w(u(24.))
                        .h(u(22.))
                        .px(u(4.))
                        .rounded(u(6.))
                        .bg(theme.fill)
                        .child(cap)
                }))
                .child(name)
                .on_click(move |_, window, cx| {
                    if allowed {
                        let off = state::state(cx).read(cx).recorder == Recorder::Off;
                        state::act(if off { Command::RecordShortcut } else { Command::StopRecordingShortcut }, cx);
                    } else {
                        show_permissions(&(), window, cx);
                    }
                })
                .when(recording, |el| {
                    el.on_mouse_down_out(|_, _, cx| stop(cx)).capture_key_down(|event, _, cx| {
                        // The real key listener sees Esc first. This one is for when it cannot.
                        if event.keystroke.key == "escape" {
                            stop(cx);
                        }
                        cx.stop_propagation();
                    })
                }),
        )
        .child(hint_text(hint, cx))
}
