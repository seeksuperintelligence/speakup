//! The Settings page in every state. Positions are for the default window size and the demo's settings.

use crate::Studio;
use gpui::{AnyWindowHandle, point, px};
use speakup::{
    state::{self, State},
    theme::{ROW, Theme},
    window::Section,
    window_state::DEFAULT_SIZE,
};
use speakup_core::{MicChoice, ModelState, Replacement, catalog::CATALOG};
use std::time::Duration;

/// The right edge of the column at 720 wide, where the values end.
const RIGHT: f32 = 620.;
/// The middle of a row of the second group, counted from 0 at "Microphone".
fn second(row: f32) -> f32 {
    76. + 4. * ROW + 20. + ROW / 2. + row * ROW
}

fn content(state: &mut State) {
    state.settings.words = ["Ghostty", "GPUI", "Siddharth"].map(String::from).to_vec();
    state.settings.replacements = vec![Replacement { said: "my email".into(), write: "me@example.com".into() }];
    state.settings.mic = MicChoice::SameAsMac;
    state.deleted = None;
    // 38 saved, so that the smaller choices say how many they delete.
    let seed = state.history.clone();
    state.history = (0..38).map(|ix| speakup_core::Entry { id: 1000 - ix, ..seed[ix as usize % seed.len()].clone() }).collect();
}

/// Lets the live meters move for a moment.
fn listen(studio: &mut Studio) {
    for _ in 0..10 {
        std::thread::sleep(Duration::from_millis(25));
        studio.cx.advance_clock(Duration::from_millis(50));
        studio.cx.run_until_parked();
    }
}

pub fn draw(studio: &mut Studio) {
    if !studio.filter.is_empty() && !studio.filter.contains("settings") {
        return;
    }
    for (theme, look) in [(Theme::dark(), "dark"), (Theme::light(), "light")] {
        let any = open(studio, theme);
        studio.shot(any, &format!("{look}-settings-rest"));

        studio.set(|state| {
            content(state);
            state.recorder = state::Recorder::Waiting { held: String::new() };
        });
        studio.shot(any, &format!("{look}-settings-recording"));
        studio.set(|state| {
            content(state);
            state.recorder = state::Recorder::Refused { tried: "⌘Space".into(), why: "Your Mac uses that one" };
        });
        studio.shot(any, &format!("{look}-settings-refused"));
        studio.set(|state| {
            content(state);
            state.recorder = state::Recorder::Off;
        });

        studio.click(any, point(px(RIGHT - 30.), px(second(2.))));
        studio.shot(any, &format!("{look}-settings-keep"));
        // "Last 10, deletes 28": the click is the confirmation, and Undo follows in the footer.
        studio.click(any, point(px(530.), px(249.)));
        studio.shot(any, &format!("{look}-settings-kept"));

        // Each opened part in a window of its own, because opening one scrolls the page.
        let any = open(studio, theme);
        studio.click(any, point(px(RIGHT - 20.), px(second(0.))));
        listen(studio);
        studio.shot(any, &format!("{look}-settings-microphones"));

        let any = open(studio, theme);
        studio.click(any, point(px(RIGHT - 10.), px(second(1.))));
        studio.shot(any, &format!("{look}-settings-words"));

        // A model in use that knows many languages adds a row.
        let any = open(studio, theme);
        studio.set(|state| {
            content(state);
            let many = CATALOG.iter().position(|model| model.languages.len() > 1).expect("a model with many languages");
            state.settings.model = Some(CATALOG[many].id.into());
            state.models[many].state = ModelState::Ready;
            state.settings.language = Some("de".into());
        });
        studio.shot(any, &format!("{look}-settings-language"));
        studio.click(any, point(px(RIGHT - 20.), px(76. + 4. * ROW + ROW / 2.)));
        studio.shot(any, &format!("{look}-settings-languages"));

        // The smallest window: the last rows fade out above the footer.
        let small = studio.window(theme, speakup::theme::WINDOW_MIN);
        studio.go(small, Section::Settings);
        studio.set(content);
        studio.shot(small.into(), &format!("{look}-settings-small"));
    }
}

/// A new window on the Settings page, in front, with the usual content.
fn open(studio: &mut Studio, theme: Theme) -> AnyWindowHandle {
    let window = studio.window(theme, DEFAULT_SIZE);
    let any: AnyWindowHandle = window.into();
    studio.go(window, Section::Settings);
    // The meters only run in the window that is in front.
    studio.cx.update_window(any, |_, window, _| window.activate_window()).ok();
    studio.set(content);
    any
}
