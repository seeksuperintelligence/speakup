//! The frame around the pages: tabs, footer, the first run states in the footer, the menu of inputs.

use crate::Studio;
use gpui::{AnyWindowHandle, point, px};
use speakup::{
    state::{Permission, Phase},
    theme::Theme,
    window::Section,
    window_state::DEFAULT_SIZE,
};

pub fn draw(studio: &mut Studio) {
    if !studio.filter.is_empty() && !studio.filter.contains("frame") {
        return;
    }
    for (theme, look) in [(Theme::dark(), "dark"), (Theme::light(), "light")] {
        let window = studio.window(theme, DEFAULT_SIZE);
        let any: AnyWindowHandle = window.into();
        let name = |state: &str| format!("frame-{look}-{state}");
        studio.go(window, Section::Settings);
        studio.set(|_| {});
        studio.shot(any, &name("normal"));

        studio.set(|state| state.phase = Phase::Listening { since: std::time::Instant::now() });
        studio.shot(any, &name("key-down"));

        studio.set(|state| {
            state.settings.model = None;
            state.allowed.microphone = Permission::Unasked;
        });
        studio.shot(any, &name("first-run"));
        studio.set(|state| state.allowed.accessibility = Permission::Denied);
        studio.shot(any, &name("no-typing"));
        studio.set(|state| state.allowed.accessibility = Permission::Partial);
        studio.shot(any, &name("partial-typing"));

        studio.set(|state| {
            let entries = vec![state.history[0].clone()];
            state.deleted = Some(speakup::state::Deleted { entries, at: std::time::Instant::now() });
        });
        studio.shot(any, &name("undo"));

        studio.set(|state| state.deleted = None);
        studio.click(any, point(px(60.), px(DEFAULT_SIZE.1 - 24.)));
        studio.shot(any, &name("microphones"));
        studio.keys(any, &["escape"]);

        let small = studio.window(theme, (640., 480.));
        studio.go(small, Section::History);
        studio.shot(small.into(), &name("small"));
        let wide = studio.window(theme, (1100., 700.));
        studio.go(wide, Section::Models);
        studio.shot(wide.into(), &name("wide"));
    }
}
