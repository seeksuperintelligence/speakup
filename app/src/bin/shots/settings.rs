//! The Settings page in every state, in the default, smallest and a large window. Positions are for the
//! demo's settings: from the top of the window for the first group, from its bottom once scrolled down.

use crate::Studio;
use gpui::{AnyWindowHandle, Modifiers, PlatformInput, ScrollDelta, ScrollEvent, point, px};
use speakup::{
    state::{self, Permission, State},
    theme::{Theme, WINDOW, WINDOW_MIN},
    window::Section,
};
use speakup_core::{MicChoice, ModelState, Replacement, catalog::CATALOG};
use std::time::Duration;

/// Where the controls of the rows end, 24 inside the panel and 14 inside the box.
const RIGHT: f32 = 851.;
/// A window that shows the whole page.
const LARGE: (f32, f32) = (1180., 1240.);

fn content(state: &mut State) {
    state.settings.words = ["Ghostty", "GPUI", "Siddharth"].map(String::from).to_vec();
    state.settings.replacements = vec![Replacement { said: "my email".into(), write: "me@example.com".into() }];
    state.settings.mic = MicChoice::SameAsMac;
    state.deleted = None;
    // 38 saved, so that the smaller choices ask how many they delete.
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

/// Scrolls the page to its end, with the pointer in the middle of the panel.
fn to_end(studio: &mut Studio, any: AnyWindowHandle) {
    let event = ScrollEvent {
        position: point(px(560.), px(300.)),
        delta: ScrollDelta::Pixels(point(px(0.), px(-4000.))),
        modifiers: Modifiers::default(),
        ..Default::default()
    };
    studio.event(any, PlatformInput::Scroll(event));
    studio.settle();
}

/// A row near the bottom of a page that was scrolled to its end, by its distance from the window's bottom.
fn from_bottom(height: f32, y: f32) -> f32 {
    height - y
}

pub fn draw(studio: &mut Studio) {
    if !studio.filter.is_empty() && !studio.filter.contains("settings") {
        return;
    }
    for (theme, look) in [(Theme::dark(), "dark"), (Theme::light(), "light")] {
        let name = |what: &str| format!("{look}-settings-{what}");
        let bottom = |y| from_bottom(WINDOW.1, y);

        // The default window, at the top and at the end.
        let any = open(studio, theme, WINDOW);
        studio.shot(any, &name("rest"));
        to_end(studio, any);
        studio.shot(any, &name("end"));

        // A pointer over an input.
        let any = open(studio, theme, WINDOW);
        studio.pointer(any, point(px(600.), px(467.)));
        studio.shot(any, &name("mic-hover"));
        // Over the title, where nothing reacts.
        studio.pointer(any, point(px(700.), px(40.)));

        // The shortcut listens, and is refused.
        studio.set(|state| {
            content(state);
            state.recorder = state::Recorder::Waiting { held: String::new() };
        });
        studio.shot(any, &name("recording"));
        studio.set(|state| {
            content(state);
            state.recorder = state::Recorder::Waiting { held: "⌃⌥".into() };
        });
        studio.shot(any, &name("recording-held"));
        studio.set(|state| {
            content(state);
            state.recorder = state::Recorder::Refused { tried: "⌘Space".into(), why: "Your Mac uses that one" };
        });
        studio.shot(any, &name("refused"));
        studio.set(|state| {
            content(state);
            state.recorder = state::Recorder::Off;
            state.settings.trigger = speakup_core::Trigger::Press;
            state.settings.cleanup = speakup_core::Cleanup::Off;
        });
        studio.shot(any, &name("press"));
        // Without typing while speaking there is nothing to light up.
        studio.set(|state| {
            content(state);
            state.settings.live = false;
        });
        studio.shot(any, &name("not-live"));

        // Inputs that are away, missing, or not allowed.
        studio.set(|state| {
            content(state);
            state.settings.mic = MicChoice::Device { uid: "Yeti".into(), name: "Yeti Nano".into() };
        });
        listen(studio);
        studio.shot(any, &name("mic-away"));
        studio.set(|state| {
            content(state);
            state.mics.clear();
        });
        studio.shot(any, &name("mic-none"));
        studio.set(|state| {
            content(state);
            state.allowed.microphone = Permission::Denied;
        });
        studio.shot(any, &name("mic-denied"));

        // Keep fewer: it asks with the number, Delete does it, and Undo floats.
        let any = open(studio, theme, WINDOW);
        to_end(studio, any);
        studio.click(any, point(px(RIGHT - 210.), px(bottom(KEEP))));
        studio.shot(any, &name("keep-ask"));
        studio.click(any, point(px(RIGHT - 40.), px(bottom(KEEP))));
        studio.shot(any, &name("kept"));

        // Delete everything asks too.
        let any = open(studio, theme, WINDOW);
        to_end(studio, any);
        studio.click(any, point(px(RIGHT - 30.), px(bottom(KEEP - 49.))));
        studio.shot(any, &name("all-ask"));

        // Nothing saved and no words yet.
        studio.set(|state| {
            content(state);
            state.history.clear();
            state.settings.words.clear();
            state.settings.replacements.clear();
        });
        to_end(studio, any);
        studio.shot(any, &name("empty"));

        // A word being typed: the field has the keys and Add shows.
        let any = open(studio, theme, WINDOW);
        to_end(studio, any);
        studio.click(any, point(px(RIGHT - 100.), px(bottom(WORD_FIELD))));
        studio.keys(any, &["s", "p", "e", "a", "k", "u", "p"]);
        studio.shot(any, &name("word-typing"));

        // A model in use that knows many languages adds a row.
        let any = open(studio, theme, WINDOW);
        studio.set(|state| {
            content(state);
            let many = CATALOG.iter().position(|model| model.languages.len() > 1).expect("a model with many languages");
            state.settings.model = Some(CATALOG[many].id.into());
            state.models[many].state = ModelState::Ready;
            state.settings.language = Some("de".into());
        });
        studio.shot(any, &name("language"));
        studio.click(any, point(px(RIGHT - 30.), px(126. + 5. * 49.)));
        studio.shot(any, &name("languages"));

        // The smallest window, and one that shows everything.
        let any = open(studio, theme, WINDOW_MIN);
        studio.shot(any, &name("small"));
        to_end(studio, any);
        studio.shot(any, &name("small-end"));
        let any = open(studio, theme, LARGE);
        listen(studio);
        studio.shot(any, &name("large"));
    }
}

/// The Keep row and the field for a new word, from the window's bottom once scrolled to the end.
const KEEP: f32 = 252.;
const WORD_FIELD: f32 = 444.;

/// A new window on the Settings page, in front, with the usual content.
fn open(studio: &mut Studio, theme: Theme, size: (f32, f32)) -> AnyWindowHandle {
    let window = studio.window(theme, size);
    let any: AnyWindowHandle = window.into();
    studio.go(window, Section::Settings);
    // The meters only run in the window that is in front.
    studio.cx.update_window(any, |_, window, _| window.activate_window()).ok();
    studio.set(content);
    listen(studio);
    any
}
