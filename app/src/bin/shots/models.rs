//! The Models page in every state. Positions are for the default window: rows start 104 from the top
//! and are 68 high, the action is centred 15 left of the column's right edge (632), the gutter button 18 right of it.

use crate::Studio;
use gpui::{AnyWindowHandle, Pixels, Point, point, px};
use speakup::{
    state::{Engine, Permission, State},
    theme::Theme,
    window::Section,
    window_state::DEFAULT_SIZE,
};
use speakup_core::ModelState;

fn row(ix: usize) -> f32 {
    138. + 68. * ix as f32
}
fn gutter(ix: usize) -> Point<Pixels> {
    point(px(650.), px(row(ix)))
}
fn name(ix: usize) -> Point<Pixels> {
    point(px(120.), px(row(ix)))
}

/// One in use, one more downloaded, the rest not here.
fn rest(state: &mut State) {
    for (ix, model) in state.models.iter_mut().enumerate() {
        model.state = if ix == 0 || ix == 3 { ModelState::Ready } else { ModelState::Absent };
    }
    state.settings.model = Some(state.models[0].info.id.into());
}

fn set(state: &mut State, ix: usize, to: ModelState) {
    state.models[ix].state = to;
}

pub fn draw(studio: &mut Studio) {
    if !studio.filter.is_empty() && !studio.filter.contains("models") {
        return;
    }
    let away = point(px(360.), px(DEFAULT_SIZE.1 - 70.));
    for (theme, look) in [(Theme::dark(), "dark"), (Theme::light(), "light")] {
        let window = studio.window(theme, DEFAULT_SIZE);
        let any: AnyWindowHandle = window.into();
        let shot = |studio: &mut Studio, state: &str| studio.shot(any, &format!("models-{look}-{state}"));
        studio.go(window, Section::Models);
        studio.pointer(any, away);

        studio.set(rest);
        shot(studio, "rest");

        // Downloading, with the pointer on the row: the cancel cross shows in the gutter.
        studio.set(|state| {
            rest(state);
            let bytes = state.models[1].info.bytes;
            set(state, 1, ModelState::Downloading { done: bytes * 43 / 100, speed: 18_000_000 });
        });
        studio.pointer(any, name(1));
        shot(studio, "downloading");
        studio.pointer(any, away);

        studio.set(|state| {
            rest(state);
            let bytes = state.models[1].info.bytes;
            set(state, 1, ModelState::Paused { done: bytes * 43 / 100 });
            set(state, 2, ModelState::Downloading { done: 0, speed: 0 });
            set(state, 4, ModelState::Checking);
        });
        shot(studio, "paused");

        studio.set(|state| {
            rest(state);
            let bytes = state.models[1].info.bytes;
            set(state, 1, ModelState::Waiting { done: bytes * 43 / 100 });
            set(state, 2, ModelState::Failed { done: 300_000_000, why: "No connection. Try again when online".into() });
            state.engine = Engine::Failed("The file could not be read, try again".into());
        });
        shot(studio, "failed");

        studio.set(|state| {
            rest(state);
            state.free_bytes = 900_000_000;
        });
        shot(studio, "no-space");

        // The pointer on a model that is here shows the bin; a click on it asks in place.
        studio.set(rest);
        studio.pointer(any, name(3));
        shot(studio, "bin");
        studio.click(any, gutter(3));
        shot(studio, "delete");
        studio.keys(any, &["escape"]);
        shot(studio, "delete-escaped");
        studio.pointer(any, away);

        studio.set(|state| {
            for model in &mut state.models {
                model.state = ModelState::Absent;
            }
            state.settings.model = None;
            state.engine = Engine::Empty;
            state.allowed.microphone = Permission::Unasked;
            state.allowed.accessibility = Permission::Unasked;
        });
        shot(studio, "first-launch");

        let small = studio.window(theme, (640., 480.));
        studio.go(small, Section::Models);
        studio.set(|state| {
            rest(state);
            let bytes = state.models[1].info.bytes;
            set(state, 1, ModelState::Downloading { done: bytes * 43 / 100, speed: 18_000_000 });
        });
        studio.shot(small.into(), &format!("models-{look}-small"));
    }
}
