//! The Models page in every state.

use crate::Studio;
use gpui::{AnyWindowHandle, point, px};
use speakup::{
    state::{self, Allowed, Permission, Phase, State},
    theme::Theme,
    window_state::DEFAULT_SIZE,
};
use speakup_core::{ModelInfo, ModelState};

/// A dozen models, so that the list has to scroll, whatever the catalog has today.
fn a_dozen(state: &mut State) {
    let names = [
        ("Parakeet Unified", "Types as you talk. The best place to start.", 477, 1, true),
        ("Nemotron 3.5 Live", "Live typing in many languages.", 751, 32, true),
        ("Nemotron Unified", "Live typing across Europe.", 740, 25, true),
        ("Parakeet Ultra", "Very fast and accurate across Europe.", 486, 25, false),
        ("Cohere Transcribe Nano", "Small, and good with accents.", 528, 14, false),
        ("Whisper Large v3 Turbo", "The well known all-rounder.", 874, 99, false),
        ("Qwen3 ASR 0.6B", "Strong on accents and noisy rooms.", 850, 30, false),
        ("Qwen3 ASR 1.7B", "Strong on accents and noisy rooms.", 1440, 30, false),
        ("Whisper Large v3", "Slower, and knows the most languages.", 1669, 99, false),
        ("Cohere Transcribe 2.0", "The most accurate, if you have the space.", 1900, 14, false),
    ];
    let first = *state.models[0].info;
    state.models = names
        .into_iter()
        .enumerate()
        .map(|(ix, (name, about, mb, languages, live))| {
            let id: &'static str = if ix == 0 { first.id } else { name };
            let languages: &[&str] = if languages == 1 { &["en"] } else { &["xx"; 99][..languages] };
            let info = ModelInfo { id, name, about, bytes: mb * 1_000_000, languages, live, wait: 0.2 + ix as f32 * 0.1, ..first };
            state::Model { info: Box::leak(Box::new(info)), state: ModelState::Absent }
        })
        .collect();
    let mut put = |ix: usize, to: ModelState| state.models[ix].state = to;
    put(0, ModelState::Ready);
    put(1, ModelState::Downloading { done: 323_000_000, speed: 18_000_000 });
    put(2, ModelState::Paused { done: 323_000_000 });
    put(3, ModelState::Failed { done: 212_000_000, why: "The connection dropped. Check your internet.".into() });
    put(4, ModelState::Checking);
    put(5, ModelState::Ready);
}

pub fn draw(studio: &mut Studio) {
    if studio.filter.is_empty() || studio.filter.contains("welcome") {
        welcome(studio);
    }
    if !studio.filter.is_empty() && !studio.filter.contains("models") {
        return;
    }
    for (theme, look) in [(Theme::dark(), "dark"), (Theme::light(), "light")] {
        let window = studio.window(theme, DEFAULT_SIZE);
        let any: AnyWindowHandle = window.into();
        studio.set(a_dozen);
        studio.shot(any, &format!("{look}-models-dozen"));
        studio.pointer(any, point(px(500.), px(400.)));
        studio.set(|state| {
            a_dozen(state);
            state.free_bytes = 600_000_000;
            state.engine = state::Engine::Failed("This model could not be read. Delete it and download it again.".into());
        });
        window.read_with(&studio.cx, |view, cx| view.models.read(cx).scroll.scroll_to_bottom()).ok();
        studio.settle();
        studio.shot(any, &format!("{look}-models-end"));
        window.read_with(&studio.cx, |view, cx| view.models.read(cx).scroll.scroll_to_item(0)).ok();
        studio.settle();
        studio.shot(any, &format!("{look}-models-trouble"));

        let small = studio.window(theme, (720., 480.));
        studio.set(a_dozen);
        studio.shot(small.into(), &format!("{look}-models-small"));
        // Deleting the one in use, with the keyboard only.
        studio.keys(small.into(), &["tab"; 7]);
        studio.keys(small.into(), &["enter"]);
        studio.shot(small.into(), &format!("{look}-models-delete"));
        studio.keys(small.into(), &["tab"; 14]);
        studio.shot(small.into(), &format!("{look}-models-tabbed"));

        // The largest text in the smallest window.
        for zoom in [1.3, 1.6] {
            small.update(&mut studio.cx, |_, window, cx| {
                window.set_rem_size(px(16. * zoom));
                cx.notify();
            }).ok();
            studio.set(a_dozen);
            studio.shot(small.into(), &format!("{look}-models-zoom-{zoom}"));
            studio.set(|state| state.settings.welcomed = false);
            studio.shot(small.into(), &format!("{look}-models-zoom-{zoom}-welcome"));
        }
    }
}

/// The first run, step by step.
fn welcome(studio: &mut Studio) {
    let first = |state: &mut State| {
        a_dozen(state);
        state.settings.welcomed = false;
        state.settings.model = None;
        state.engine = state::Engine::Empty;
        state.allowed = Allowed::default();
        state.models.iter_mut().for_each(|m| m.state = ModelState::Absent);
    };
    let ready = move |state: &mut State| {
        first(state);
        state.settings.model = Some(state.models[0].info.id.into());
        state.models[0].state = ModelState::Ready;
        state.engine = state::Engine::Ready;
        state.allowed.microphone = Permission::Granted;
    };
    for (theme, look) in [(Theme::dark(), "dark"), (Theme::light(), "light")] {
        for (size, name) in [(DEFAULT_SIZE, "welcome"), ((720., 480.), "welcome-small")] {
            let window: AnyWindowHandle = studio.window(theme, size).into();
            studio.set(first);
            studio.shot(window, &format!("{look}-{name}-1-pick"));
            studio.set(|state| {
                first(state);
                state.models[0].state = ModelState::Downloading { done: 205_000_000, speed: 18_000_000 };
                state.allowed.microphone = Permission::Denied;
            });
            studio.shot(window, &format!("{look}-{name}-2-loading"));
            studio.set(ready);
            studio.shot(window, &format!("{look}-{name}-3-ready"));
            studio.set(|state| {
                ready(state);
                state.allowed.accessibility = Permission::Partial;
                state.phase = Phase::Listening { since: std::time::Instant::now() };
                state.level.set(0.7);
                state.settled = "Hello, what are you doing? Are you ".into();
                state.guess = "fine".into();
            });
            studio.shot(window, &format!("{look}-{name}-4-talking"));
            studio.set(|state| {
                state.settings.welcomed = false;
                state.allowed.accessibility = Permission::Granted;
            });
            studio.shot(window, &format!("{look}-{name}-5-done"));
            // With the keyboard only: the last of the list, then down to the permissions.
            studio.set(first);
            studio.keys(window, &["tab", "tab", "tab", "tab", "tab", "tab", "enter", "tab", "tab", "tab", "enter"]);
            studio.shot(window, &format!("{look}-{name}-6-keyboard"));
        }
    }
}
