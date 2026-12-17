//! The box at the bottom of the sidebar: the key to talk with, and the microphone. It is also the first
//! run: whatever is still missing takes the place of what it blocks, with a blue dot on its icon.

use super::{MainWindow, Section};
use crate::{
    assets::{Icon, icon},
    pages::settings::mics::watched,
    state::{self, Command, Permission, Phase, State},
    theme::{ActiveTheme, MEDIUM, RADIUS, Theme, u},
    widgets::{Choice, Opens, Popup, focus_ring, surface, tip},
};
use gpui::{AnyElement, App, BoxShadow, Div, IntoElement, SharedString, Stateful, Window, div, point, prelude::*, px};
use speakup_core::{Mic, MicChoice, Trigger};
use std::time::Duration;

/// How long "Deleted. Undo" stays at the bottom of the panel.
pub const UNDO: Duration = Duration::from_secs(6);

pub fn talk_box(window: &mut Window, cx: &mut App) -> impl IntoElement {
    let theme = *cx.theme();
    let state = state::state(cx).read(cx);
    let verb = match state.settings.trigger {
        Trigger::Hold => "Hold to talk",
        Trigger::Press => "Press to talk",
    };
    let shortcut: SharedString = state.settings.shortcut.label().into();
    let key = if state.in_use().is_none() {
        line("talk", cap(state, &theme), "Get a model", "to start talking", true, &theme)
            .on_click(|_, window, cx| go(Section::Models, window, cx))
    } else {
        match state.allowed.accessibility {
            Permission::Granted => line("talk", cap(state, &theme), shortcut.clone(), verb, false, &theme)
                .tooltip(tip(shortcut, None))
                .on_click(|_, window, cx| go(Section::Settings, window, cx)),
            Permission::Partial => line("talk", cap(state, &theme), "Finish allowing typing", verb, true, &theme)
                .tooltip(tip("Click ⓘ next to SpeakUp and choose All Apps", None))
                .on_click(|_, _, cx| state::act(Command::AllowAccessibility, cx)),
            // Since macOS 27.3 asking adds nothing to the list it opens, so the one step to take goes along.
            Permission::Unasked | Permission::Denied => line("talk", cap(state, &theme), "Allow typing", verb, true, &theme)
                .tooltip(tip("Under System & App Protection Override, click + and add SpeakUp", None))
                .on_click(|_, _, cx| state::act(Command::AllowAccessibility, cx)),
        }
    };
    let microphone = match state.allowed.microphone {
        Permission::Granted => microphone(state, window, cx),
        _ => line("allow-microphone", well(Icon::MicOff, &theme), "Allow the microphone", "Microphone", true, &theme)
            .on_click(|_, _, cx| state::act(Command::AllowMicrophone, cx))
            .into_any_element(),
    };
    surface(cx)
        .flex()
        .flex_col()
        .px(u(6.))
        .py(u(7.))
        .text_size(u(13.))
        .line_height(u(18.))
        .child(key)
        .child(microphone)
}

/// One line of the box: an icon square, a name over a quiet second line. When `todo`, the name is the step
/// to take, in blue, and the icon carries a blue dot. The whole line is the button.
fn line(
    id: &'static str,
    square: impl IntoElement,
    name: impl Into<SharedString>,
    second: impl Into<SharedString>,
    todo: bool,
    theme: &Theme,
) -> Stateful<Div> {
    let theme = *theme;
    let (name, second) = (name.into(), second.into());
    div()
        .id(id)
        .role(gpui::Role::Button)
        // What the two lines say, so a screen reader names the button as the eye reads it.
        .aria_label(SharedString::from(format!("{name}, {second}")))
        .tab_index(0)
        .flex()
        .items_center()
        .gap(u(10.))
        .px(u(6.))
        .py(u(5.))
        .rounded(u(RADIUS))
        .cursor_pointer()
        .hover(move |style| style.bg(theme.fill_2))
        .active(move |style| style.bg(theme.well))
        .focus_visible(focus_ring(&theme))
        .child(
            div()
                .relative()
                .flex_none()
                .child(square)
                .when(todo, |el| {
                    el.child(
                        div()
                            .absolute()
                            .top(u(-3.))
                            .right(u(-3.))
                            .size(u(10.))
                            .rounded_full()
                            .border_2()
                            .border_color(theme.surface)
                            .bg(theme.accent_fill),
                    )
                }),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                // A step to take is never cut short: it is the only way on, so it wraps to a second line
                // and the box grows. A name (of a key or an input) is cut, as in the design.
                .child(
                    div()
                        .when(!todo, |el| el.truncate())
                        .font_weight(MEDIUM)
                        .text_color(if todo { theme.accent_text } else { theme.text })
                        .child(name),
                )
                .child(div().truncate().text_color(theme.text_2).child(second)),
        )
}

/// The key cap, 28 square. It goes down and turns blue while the real key is down.
fn cap(state: &State, theme: &Theme) -> Div {
    let down = matches!(state.phase, Phase::Opening | Phase::Listening { .. });
    let (top, bottom, edge, under): (gpui::Hsla, gpui::Hsla, gpui::Hsla, gpui::Hsla) = if theme.dark {
        (gpui::rgb(0x34343a).into(), gpui::rgb(0x2a2a2f).into(), gpui::white().opacity(0.11), gpui::rgb(0x0a0a0b).into())
    } else {
        (gpui::white(), gpui::rgb(0xf4f4f6).into(), gpui::black().opacity(0.12), gpui::black().opacity(0.14))
    };
    let base = div()
        .flex()
        .items_center()
        .justify_center()
        .size(u(28.))
        .rounded(u(8.))
        .border_1()
        .text_size(u(14.))
        .line_height(u(18.));
    if down {
        base.mt(u(2.)).bg(theme.accent_fill).border_color(gpui::white().opacity(0.14)).text_color(theme.on_accent)
    } else {
        base.mb(u(2.))
            .bg(gpui::linear_gradient(180., gpui::linear_color_stop(top, 0.), gpui::linear_color_stop(bottom, 1.)))
            .border_color(edge)
            .text_color(theme.text)
            .shadow(vec![BoxShadow { color: under, offset: point(px(0.), px(2.)), blur_radius: px(0.), spread_radius: px(0.), inset: false }])
    }
    .child(state.settings.shortcut.symbol())
}

/// An icon in a quiet 28 square.
fn well(name: Icon, theme: &Theme) -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .size(u(28.))
        .rounded(u(8.))
        .bg(theme.well)
        .child(icon(name, 16.).text_color(theme.text))
}

/// Goes to a page of the main window.
fn go(section: Section, window: &mut Window, cx: &mut App) {
    if let Some(main) = window.root::<MainWindow>().flatten() {
        main.update(cx, |main, cx| main.go(section, window, cx));
    }
}

/// The input that will be used. A click opens the list of inputs upwards.
fn microphone(state: &State, _: &mut Window, cx: &App) -> AnyElement {
    let theme = *cx.theme();
    let chosen = &state.settings.mic;
    let mac_default = state.mics.iter().find(|mic| mic.is_default);
    // When the chosen one is unplugged the Mac's records instead, so that is the name to show.
    let name: SharedString = match chosen.resolve(&state.mics) {
        Some(mic) => mic.name.clone().into(),
        None => "No microphone".into(),
    };
    // A level only where looking may open the input: not a Bluetooth headset or an iPhone that is not in use.
    let level = |mic: &Mic| state.mic_levels.get(&mic.uid).filter(|_| watched(mic, chosen, &state.mics)).cloned();
    let with_level = |choice: Choice, mic: Option<&Mic>| match mic.and_then(level) {
        Some(level) => choice.level(level),
        None => choice,
    };
    let mut choices = vec![with_level(
        Choice::new("Same as the Mac", mac_default.map(|mic| mic.name.clone()).unwrap_or_default()),
        mac_default,
    )];
    // The chosen one is away. It stays chosen and checked, so that "Same as the Mac" is a real change.
    let away = match chosen {
        MicChoice::Device { name, .. } if chosen.is_away(&state.mics) => {
            choices.push(Choice::new(name.clone(), "Not connected"));
            Some(chosen.clone())
        }
        _ => None,
    };
    let first = choices.len();
    choices.extend(state.mics.iter().map(|mic| with_level(Choice::new(mic.name.clone(), ""), Some(mic))));
    let selected = match chosen {
        MicChoice::SameAsMac => 0,
        MicChoice::Device { .. } if away.is_some() => 1,
        MicChoice::Device { uid, .. } => state.mics.iter().position(|mic| &mic.uid == uid).map_or(0, |ix| ix + first),
    };
    let mics = state.mics.clone();
    let content = div()
        .flex()
        .items_center()
        .gap(u(10.))
        .w_full()
        .px(u(6.))
        .py(u(5.))
        .rounded(u(RADIUS))
        .hover(move |style| style.bg(theme.fill_2))
        .child(well(Icon::Mic, &theme).flex_none())
        .child(
            div()
                .flex()
                .flex_col()
                .min_w_0()
                .child(div().truncate().font_weight(MEDIUM).text_color(theme.text).child(name))
                .child(div().truncate().text_color(theme.text_2).child("Microphone")),
        );
    Popup::new("side-mic", "Microphone", choices, selected)
        .opens(Opens::Up)
        .trigger(content)
        .on_open(|open, _, cx| state::act(Command::WatchMics(open), cx))
        .on_change(move |ix, _, cx| {
            let mic = match ix.checked_sub(first).and_then(|ix| mics.get(ix)) {
                Some(mic) => MicChoice::Device { uid: mic.uid.clone(), name: mic.name.clone() },
                None if ix == 0 => MicChoice::SameAsMac,
                None => match &away {
                    Some(away) => away.clone(),
                    None => return,
                },
            };
            state::change(cx, |settings| settings.mic = mic);
        })
        .into_any_element()
}
