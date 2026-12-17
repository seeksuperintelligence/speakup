//! The top bar: the three tabs in the window's centre and, at the right, the chip with the input in use.
//! The chip opens the list of inputs downwards, with a check at the chosen one and a live level for each.

use crate::{
    assets::{Icon, icon},
    pages::settings::mics::watched,
    state::{self, Command, State},
    theme::{ActiveTheme, RADIUS, u},
    widgets::{Choice, Opens, Popup},
};
use gpui::{AnyElement, App, IntoElement, SharedString, div, prelude::*};
use speakup_core::{Mic, MicChoice};

/// The input that will be used, in a quiet chip. A click opens the list of inputs below it.
pub fn microphone(state: &State, cx: &App) -> AnyElement {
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
        .gap(u(8.))
        .h(u(32.))
        .px(u(12.))
        .rounded(u(RADIUS))
        .text_size(u(14.))
        .text_color(theme.text_2)
        .group("mic-chip")
        .hover(move |style| style.bg(theme.fill_2).text_color(theme.text))
        // An icon takes no colour from its parent, so it follows the hover by itself.
        .child(icon(Icon::Mic, 16.).text_color(theme.text_2).group_hover("mic-chip", move |style| style.text_color(theme.text)))
        .child(div().max_w(u(200.)).truncate().child(name));
    Popup::new("mic-chip", "Microphone", choices, selected)
        .opens(Opens::Down)
        .align_right()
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
