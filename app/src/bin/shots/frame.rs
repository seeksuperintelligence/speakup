//! The frame around the pages: sidebar, panel, the first run states in the sidebar's box, the menu of inputs.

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
            state.deleted = Some(speakup::state::Deleted { entries, at: std::time::Instant::now(), keep: None });
        });
        studio.shot(any, &name("undo"));

        studio.set(|state| state.deleted = None);
        // The microphone chip at the right of the top bar.
        studio.click(any, point(px(DEFAULT_SIZE.0 - 70.), px(28.)));
        studio.shot(any, &name("microphones"));
        studio.keys(any, &["escape"]);

        let small = studio.window(theme, speakup::theme::WINDOW_MIN);
        studio.go(small, Section::History);
        studio.shot(small.into(), &name("small"));
        let wide = studio.window(theme, (1200., 800.));
        studio.go(wide, Section::Home);
        studio.shot(wide.into(), &name("wide"));
    }
}

/// The helpers the pages are built from, on one page, to check them against the design.
struct Gallery;

impl gpui::Render for Gallery {
    fn render(&mut self, _: &mut gpui::Window, cx: &mut gpui::Context<Self>) -> impl gpui::IntoElement {
        use gpui::{IntoElement as _, ParentElement as _, Styled as _, div};
        use speakup::{
            assets::Icon,
            pages::{group, icon_button, page, setting},
            theme::{ActiveTheme as _, FONT, u},
            widgets::{Button, ButtonKind, Choice, Popup, Toggle, progress_ring},
        };
        let theme = *cx.theme();
        let keep = ["Last 10", "Last 50", "Last 200", "Everything"].map(|name| Choice::new(name, "")).to_vec();
        let keep = keep.into_iter().chain([Choice::new("Delete everything", "").apart()]).collect();
        div().size_full().bg(theme.bg).flex().flex_col().font_family(FONT).text_color(theme.text).text_size(u(15.)).line_height(u(20.)).child(
            page(
                "gallery",
                "Gallery",
                div()
                    .flex()
                    .flex_col()
                    .child(group(
                        "Dictation",
                        [
                            setting("Type while I speak", Toggle::new("live", "Type while I speak", true)).into_any_element(),
                            setting("Keep history", Popup::new("keep", "Keep history", keep, 3).quiet().align_right()).into_any_element(),
                            setting("Shortcut", Button::new("shortcut").label("⌥  Right Option")).into_any_element(),
                        ],
                        cx,
                    ))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(u(12.))
                            .child(icon_button("open", Icon::ArrowOut, 14., "Open on Hugging Face", cx))
                            .child(progress_ring(0.43, 30., theme.accent, theme.fill_hover).child(speakup::assets::icon(Icon::Pause, 14.).text_color(theme.text)))
                            .child(progress_ring(1., 30., theme.text_3, theme.fill_hover))
                            .child(Button::new("download").icon(Icon::ArrowDown).label("Download"))
                            .child(Button::new("get").kind(ButtonKind::Primary).icon(Icon::ArrowDown).label("Download")),
                    ),
                cx,
            ),
        )
    }
}

pub fn gallery(studio: &mut Studio) {
    if !studio.filter.is_empty() && !studio.filter.contains("gallery") {
        return;
    }
    for (theme, look) in [(Theme::dark(), "dark"), (Theme::light(), "light")] {
        let window = studio
            .cx
            .open_window(gpui::size(px(DEFAULT_SIZE.0 - 208.), px(400.)), |_, cx| gpui::AppContext::new(cx, |_| Gallery))
            .expect("could not open a headless window");
        let any: AnyWindowHandle = window.into();
        studio.cx.simulate_window_scale_factor_change(any, studio.scale);
        studio.cx.update(|cx| {
            cx.set_global(theme);
            cx.refresh_windows();
        });
        studio.settle();
        studio.shot(any, &format!("gallery-{look}"));
        studio.click(any, point(px(560.), px(22. + 26. + 18. + 26. + 48. + 24.)));
        studio.shot(any, &format!("gallery-{look}-keep"));
    }
}
