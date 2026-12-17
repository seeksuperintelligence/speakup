//! The line at the bottom of every page: the microphone on the left, the key on the right. It is also the
//! first run: whatever is still missing takes the place of what it blocks.

use super::{MainWindow, Section};
use crate::{
    pages::settings::mics::watched,
    assets::{Icon, icon},
    state::{self, Command, Permission, Phase, State},
    theme::{ActiveTheme, FOOTER, FOOTER_SIDE, MEDIUM, Theme, u},
    widgets::{Choice, Opens, Popup, focus_ring, tip},
};
use gpui::{App, IntoElement, SharedString, Stateful, Div, Window, div, prelude::*};
use speakup_core::{Mic, MicChoice, Trigger};
use std::time::Duration;

pub fn footer(window: &mut Window, cx: &mut App) -> impl IntoElement {
    let theme = *cx.theme();
    let state = state::state(cx).read(cx);
    let microphone = match state.allowed.microphone {
        Permission::Granted => microphone(state, window, cx).into_any_element(),
        _ => link("allow-microphone", "Allow the microphone", None, &theme)
            .on_click(|_, _, cx| state::act(Command::AllowMicrophone, cx))
            .into_any_element(),
    };
    let key = if state.in_use().is_none() {
        link("get-model", "Get a model to start", None, &theme)
            .on_click(|_, window, cx| go(Section::Models, window, cx))
            .into_any_element()
    } else {
        match state.allowed.accessibility {
            Permission::Granted => talk(state, &theme).into_any_element(),
            Permission::Partial => {
                link("allow-typing", "Finish allowing typing", Some("Click ⓘ next to SpeakUp and choose All Apps"), &theme)
                    .on_click(|_, _, cx| state::act(Command::AllowAccessibility, cx))
                    .into_any_element()
            }
            // Since macOS 27.3 asking adds nothing to the list it opens, so the one step to take goes along.
            Permission::Unasked | Permission::Denied => {
                link("allow-typing", "Allow typing", Some("Under System & App Protection Override, click + and add SpeakUp"), &theme)
                    .on_click(|_, _, cx| state::act(Command::AllowAccessibility, cx))
                    .into_any_element()
            }
        }
    };
    let undo = state.deleted.as_ref().is_some_and(|deleted| deleted.at.elapsed() < UNDO);
    div()
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .justify_between()
        .gap(u(16.))
        .h(u(FOOTER))
        .px(u(FOOTER_SIDE))
        .text_size(u(13.))
        .line_height(u(18.))
        .text_color(theme.text_quiet)
        .child(div().flex().min_w_0().child(microphone))
        .child(div().flex().flex_none().child(key))
        .when(undo, |el| {
            el.child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(u(6.))
                    .child("Deleted.")
                    .child(
                        link("undo", "Undo", None, &theme).on_click(|_, _, cx| state::act(Command::UndoDelete, cx)),
                    ),
            )
        })
}

/// How long "Deleted. Undo" stays in the middle of the footer.
pub const UNDO: Duration = Duration::from_secs(6);

/// Goes to a page of the main window from the footer.
fn go(section: Section, window: &mut Window, cx: &mut App) {
    if let Some(main) = window.root::<MainWindow>().flatten() {
        main.update(cx, |main, cx| main.go(section, window, cx));
    }
}

/// The input that will be used. A click opens the list of inputs upwards.
fn microphone(state: &State, _: &mut Window, cx: &App) -> impl IntoElement + use<> {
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
    Popup::new("footer-mic", "Microphone", choices, selected)
        .opens(Opens::Up)
        .trigger(
            div()
                .flex()
                .items_center()
                // 8 in the design; the microphone's drawing has a pixel of air on its right.
                .gap(u(7.))
                .h(u(28.))
                .min_w_0()
                .text_color(theme.text_quiet)
                .hover(move |style| style.text_color(theme.text))
                .child(icon(Icon::Mic, 16.).text_color(theme.text_quiet))
                .child(div().truncate().child(name)),
        )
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
}

/// "Hold [key] to talk". The cap goes down while the real key is. A click shows where to change it.
fn talk(state: &State, theme: &Theme) -> Stateful<Div> {
    let theme = *theme;
    let listening = matches!(state.phase, Phase::Opening | Phase::Listening { .. });
    let verb = match state.settings.trigger {
        Trigger::Hold => "Hold",
        Trigger::Press => "Press",
    };
    div()
        .id("talk")
        .flex()
        .items_center()
        .gap(u(8.))
        .h(u(28.))
        .rounded(u(6.))
        .cursor_pointer()
        .hover(move |style| style.text_color(theme.text))
        .focus_visible(focus_ring(&theme))
        .tooltip(tip(SharedString::from(state.settings.shortcut.label()), None))
        .child(verb)
        .child(small_cap(state.settings.shortcut.symbol(), listening, &theme))
        .child("to talk")
        .on_click(|_, window, cx| go(Section::Settings, window, cx))
}

/// The key cap at the size of the footer's text. It turns blue while the real key is down.
fn small_cap(symbol: String, down: bool, theme: &Theme) -> impl IntoElement + use<> {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .min_w(u(22.))
        .h(u(22.))
        .px(u(4.))
        .rounded(u(6.))
        .bg(if down { theme.accent_fill } else { theme.fill })
        .text_color(if down { theme.on_accent } else { theme.text })
        .child(symbol)
}

/// A step that is still missing, as a quiet button in the accent colour.
fn link(id: &'static str, text: &'static str, tooltip: Option<&'static str>, theme: &Theme) -> Stateful<Div> {
    let theme = *theme;
    div()
        .id(id)
        .role(gpui::Role::Button)
        .tab_index(0)
        .flex()
        .items_center()
        .h(u(28.))
        .px(u(8.))
        .mx(u(-8.))
        .rounded(u(6.))
        .font_weight(MEDIUM)
        .text_color(theme.accent_text)
        .cursor_pointer()
        .hover(move |style| style.bg(theme.fill_2))
        .active(move |style| style.bg(theme.fill))
        .focus_visible(focus_ring(&theme))
        .when_some(tooltip, |el, text| el.tooltip(tip(text, None)))
        .child(text)
}
