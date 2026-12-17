//! The Settings page: one row per setting, label left and control right, in two groups. Everything takes
//! effect at once. The microphone list and the words open in place, below their row.

mod keep;
mod languages;
pub mod mics;
mod recorder;
#[cfg(all(test, feature = "shots"))]
mod tests;
mod words;

use crate::{
    assets::{Icon, icon},
    pages::{FADE, fades, heading, scroller, setting, titled},
    state::{self},
    theme::{ActiveTheme, ROW, u},
    widgets::{self, Choice, Popup, Scrollbar, Segments, Toggle},
};
use gpui::{
    AnyElement, App, Bounds, Context, Div, Entity, IntoElement, Pixels, Render, ScrollHandle, SharedString, Subscription,
    Window, canvas, div, point, prelude::*, px,
};
use mics::MicList;
use speakup_core::{Cleanup, Trigger};
use words::WordsEditor;

/// Extra room between the two groups.
const GROUP_GAP: f32 = 20.;

pub struct SettingsPage {
    scroll: ScrollHandle,
    mics: Entity<MicList>,
    words: Entity<WordsEditor>,
    _subs: [Subscription; 2],
}

impl SettingsPage {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let scroll = ScrollHandle::new();
        Self {
            mics: cx.new(|cx| MicList::new(scroll.clone(), window, cx)),
            words: cx.new(|cx| WordsEditor::new(scroll.clone(), window, cx)),
            scroll,
            _subs: [
                cx.observe(&state::state(cx), |_, _, cx| cx.notify()),
                // Another app is in front now, and it wants its keys back.
                cx.observe_window_activation(window, |_, window, cx| {
                    if !window.is_window_active() {
                        recorder::stop(cx);
                    }
                }),
            ],
        }
    }

    /// Shortcut, how to talk, and what happens to the words.
    fn talking(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let settings = &state::state(cx).read(cx).settings;
        let (trigger, live, cleanup) = (settings.trigger, settings.live, settings.cleanup);
        div()
            .flex()
            .flex_col()
            .child(setting("Shortcut", recorder::field(window, cx)))
            .child(setting(
                "To talk",
                Segments::new("trigger", &[("Hold", 53.), ("Press", 60.)], trigger as usize)
                    .on_change(|ix, _, cx| state::change(cx, |s| s.trigger = [Trigger::Hold, Trigger::Press][*ix])),
            ))
            .child(setting(
                "Type while I speak",
                Toggle::new("live", "Type while I speak", live).on_change(|on, _, cx| state::change(cx, |s| s.live = *on)),
            ))
            .child(setting(
                "Remove ums and repeats",
                Toggle::new("cleanup", "Remove ums and repeats", cleanup != Cleanup::Off).on_change(|on, _, cx| {
                    state::change(cx, |s| s.cleanup = if *on { Cleanup::Light } else { Cleanup::Off })
                }),
            ))
            .children(language(cx).map(|menu| setting("Language", menu)))
    }

    /// Where the sound comes from, what is kept, and the small things.
    fn around(&self, cx: &mut Context<Self>) -> Div {
        let settings = &state::state(cx).read(cx).settings;
        let (sounds, login) = (settings.sounds, settings.start_at_login);
        div()
            .flex()
            .flex_col()
            .child(self.mics.clone())
            .child(self.words.clone())
            .child(setting("Keep history", keep::menu(cx)))
            .child(setting(
                "Sounds",
                Toggle::new("sounds", "Sounds", sounds).on_change(|on, _, cx| state::change(cx, |s| s.sounds = *on)),
            ))
            .child(setting(
                "Start at login",
                Toggle::new("login", "Start at login", login)
                    .on_change(|on, _, cx| state::change(cx, |s| s.start_at_login = *on)),
            ))
    }
}

/// The value of a row that opens something: its name in grey and a small chevron, ending on the column's
/// right edge like the switches.
fn value(text: impl Into<SharedString>, chevron: Icon, cx: &App) -> Div {
    let theme = *cx.theme();
    div()
        .flex()
        .items_center()
        // The chevron's drawing has 5.5 of air on its right, the design 3.
        .gap(u(5.5))
        .mr(u(-2.5))
        .h(u(30.))
        .min_w_0()
        .text_color(theme.text_2)
        .child(div().min_w_0().truncate().child(text.into()))
        .child(icon(chevron, 16.).flex_none().text_color(theme.text_quiet))
}

/// Scrolls the page just enough to show what was opened below a row, without moving that row out of
/// sight. Put it into the opened part for one frame.
fn reveal(scroll: ScrollHandle) -> impl IntoElement {
    canvas(
        move |bounds: Bounds<Pixels>, window, _| {
            let view = scroll.bounds();
            // The row above stays clear of the title line.
            let room = bounds.top() - view.top() - u(FADE + ROW).to_pixels(window.rem_size());
            let shift = (bounds.bottom() - view.bottom()).min(room);
            if shift > px(0.) {
                let offset = scroll.offset();
                let y = (offset.y - shift).max(-scroll.max_offset().y);
                scroll.set_offset(point(offset.x, y));
                window.refresh();
            }
        },
        |_, _, _, _| (),
    )
    .absolute()
    .size_full()
}

/// The languages of the model in use, when it knows more than one.
fn language(cx: &App) -> Option<AnyElement> {
    let state = state::state(cx).read(cx);
    let codes = state.in_use()?.info.languages;
    if codes.len() < 2 {
        return None;
    }
    let codes = languages::sorted(codes);
    let selected = state.settings.language.as_deref().and_then(|code| codes.iter().position(|c| *c == code)).map_or(0, |ix| ix + 1);
    let choices: Vec<Choice> = std::iter::once(Choice::new("Automatic", ""))
        .chain(codes.iter().map(|code| Choice::new(languages::name(code), languages::english(code))))
        .collect();
    let name = selected.checked_sub(1).map_or("Automatic", |ix| languages::name(codes[ix]));
    Some(
        Popup::new("language", "Language", choices, selected)
            .align_right()
            .trigger(value(name, Icon::ChevronDown, cx))
            .on_change(move |ix, _, cx| {
                let code = ix.checked_sub(1).map(|ix| codes[ix].to_string());
                state::change(cx, |s| s.language = code);
            })
            .into_any_element(),
    )
}

impl Render for SettingsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = div()
            .flex()
            .flex_col()
            .child(heading("Dictation", cx).pb(u(8.)))
            .child(widgets::surface(cx).child(self.talking(window, cx)))
            .child(heading("More", cx).pt(u(GROUP_GAP)).pb(u(8.)))
            .child(widgets::surface(cx).child(self.around(cx)));
        titled(
            "Settings",
            None,
            div()
                .group("scroll")
                .size_full()
                .child(scroller("settings", content).track_scroll(&self.scroll))
                .children(fades(cx))
                .child(Scrollbar::new("settings-scrollbar", &self.scroll)),
            cx,
        )
    }
}
