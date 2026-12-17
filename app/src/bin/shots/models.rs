//! The Models page in every state. Positions are for the default window, 900 x 640: the grid's cards
//! are 311 wide from x 233 and 556, and 175 high from y 244 and 432.

use crate::Studio;
use gpui::{AnyWindowHandle, Pixels, Point, point, px};
use speakup::{
    state::{Engine, Permission, State},
    theme::{Theme, WINDOW_MIN},
    window::Section,
    window_state::DEFAULT_SIZE,
};
use speakup_core::ModelState;

/// The middle of a card of the grid, 0 to 3 from the top left.
fn card(ix: usize) -> Point<Pixels> {
    point(px(if ix % 2 == 0 { 388. } else { 711. }), px(if ix < 2 { 331. } else { 519. }))
}

/// The bin of a card, left of its Use button.
fn bin(ix: usize) -> Point<Pixels> {
    let middle = card(ix);
    point(middle.x + px(61.), middle.y + px(56.))
}

/// One in use, one more downloaded, the rest not here.
fn rest(state: &mut State) {
    for (ix, model) in state.models.iter_mut().enumerate() {
        model.state = if ix == 0 || ix == 3 { ModelState::Ready } else { ModelState::Absent };
    }
    state.settings.model = Some(state.models[0].info.id.into());
    state.engine = Engine::Ready;
}

/// Nothing here yet and nothing chosen: the first launch.
fn empty(state: &mut State) {
    for model in &mut state.models {
        model.state = ModelState::Absent;
    }
    state.settings.model = None;
    state.engine = Engine::Empty;
    state.allowed.microphone = Permission::Unasked;
    state.allowed.accessibility = Permission::Unasked;
}

fn set(state: &mut State, ix: usize, to: ModelState) {
    state.models[ix].state = to;
}

fn part(state: &State, ix: usize, percent: u64) -> u64 {
    state.models[ix].info.bytes * percent / 100
}

pub fn draw(studio: &mut Studio) {
    if !studio.filter.is_empty() && !studio.filter.contains("models") {
        return;
    }
    let away = point(px(100.), px(400.));
    for (theme, look) in [(Theme::dark(), "dark"), (Theme::light(), "light")] {
        let window = studio.window(theme, DEFAULT_SIZE);
        let any: AnyWindowHandle = window.into();
        let shot = |studio: &mut Studio, state: &str| studio.shot(any, &format!("models-{look}-{state}"));
        studio.go(window, Section::Models);
        studio.pointer(any, away);

        studio.set(empty);
        shot(studio, "first-launch");

        studio.set(|state| {
            empty(state);
            let done = part(state, 0, 43);
            set(state, 0, ModelState::Downloading { done, speed: 18_000_000 });
        });
        shot(studio, "first-download");

        studio.set(rest);
        shot(studio, "rest");

        // Downloading, with the pointer on the card.
        studio.set(|state| {
            rest(state);
            let done = part(state, 1, 43);
            set(state, 1, ModelState::Downloading { done, speed: 18_000_000 });
            set(state, 2, ModelState::Downloading { done: 0, speed: 0 });
        });
        studio.pointer(any, card(0));
        shot(studio, "downloading");
        studio.pointer(any, away);

        studio.set(|state| {
            rest(state);
            let done = part(state, 1, 43);
            set(state, 1, ModelState::Paused { done });
            let done = part(state, 2, 61);
            set(state, 2, ModelState::Waiting { done });
        });
        shot(studio, "paused");

        studio.set(|state| {
            rest(state);
            set(state, 1, ModelState::Failed { done: 300_000_000, why: "No connection. Try again when online".into() });
            set(state, 4, ModelState::Failed { done: 0, why: "The file was damaged on the way. Download it again to fix it".into() });
        });
        shot(studio, "failed");

        studio.set(|state| {
            rest(state);
            set(state, 1, ModelState::Checking);
            set(state, 4, ModelState::Checking);
        });
        shot(studio, "checking");

        studio.set(|state| {
            rest(state);
            state.free_bytes = 900_000_000;
        });
        shot(studio, "no-space");

        // The model in use while the engine reads it, and when it cannot.
        studio.set(|state| {
            rest(state);
            state.engine = Engine::Loading;
        });
        shot(studio, "loading");
        studio.set(|state| {
            rest(state);
            state.engine = Engine::Failed("The file could not be read, try again".into());
        });
        shot(studio, "broken");

        // The pointer on a model that is here shows the bin; a click on it asks in place.
        studio.set(rest);
        studio.pointer(any, card(2));
        shot(studio, "bin");
        studio.click(any, bin(2));
        shot(studio, "delete");
        studio.keys(any, &["escape"]);
        shot(studio, "delete-escaped");
        // The model in use can go too, from the large card.
        studio.pointer(any, point(px(550.), px(190.)));
        shot(studio, "hero-bin");
        studio.pointer(any, away);

        // Another model taken into use moves into the large card.
        studio.set(|state| {
            rest(state);
            state.settings.model = Some(state.models[3].info.id.into());
        });
        shot(studio, "swapped");

        let small = studio.window(theme, WINDOW_MIN);
        studio.go(small, Section::Models);
        studio.set(|state| {
            rest(state);
            let done = part(state, 1, 43);
            set(state, 1, ModelState::Downloading { done, speed: 18_000_000 });
        });
        studio.shot(small.into(), &format!("models-{look}-small"));
    }
}
