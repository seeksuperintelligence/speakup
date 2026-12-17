//! The Settings page: groups with a grey label over a box of rows, name left and control right.
//! Everything takes effect at once, except what deletes dictations: that asks in place first.

mod keep;
mod languages;
pub mod mics;
mod recorder;
#[cfg(all(test, feature = "shots"))]
mod tests;
mod words;

use crate::{
    pages::{fades, group, scroller, setting, titled},
    state,
    theme::ActiveTheme,
    widgets::{Choice, Popup, Scrollbar, Segments, Toggle},
};
use gpui::{AnyElement, App, Context, Entity, IntoElement, Render, ScrollHandle, Subscription, Window, div, prelude::*};
use keep::Ask;
use mics::MicList;
use speakup_core::{Cleanup, Look, Trigger};
use words::WordsEditor;

pub struct SettingsPage {
    scroll: ScrollHandle,
    mics: Entity<MicList>,
    words: Entity<WordsEditor>,
    /// A question in the History group, before something is deleted.
    ask: Option<Ask>,
    _subs: [Subscription; 2],
}

impl SettingsPage {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            mics: cx.new(|cx| MicList::new(window, cx)),
            words: cx.new(|cx| WordsEditor::new(window, cx)),
            scroll: ScrollHandle::new(),
            ask: None,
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
    fn dictation(&self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let settings = &state::state(cx).read(cx).settings;
        let (trigger, live, glow, cleanup) = (settings.trigger, settings.live, settings.glow, settings.cleanup);
        let mut rows = vec![
            setting("Shortcut", recorder::field(window, cx)).into_any_element(),
            setting(
                "To talk",
                Segments::new("trigger", &[("Hold", 58.), ("Press", 64.)], trigger as usize)
                    .label("To talk")
                    .on_change(|ix, _, cx| state::change(cx, |s| s.trigger = [Trigger::Hold, Trigger::Press][*ix])),
            )
            .into_any_element(),
            setting(
                "Type while I speak",
                Toggle::new("live", "Type while I speak", live).on_change(|on, _, cx| state::change(cx, |s| s.live = *on)),
            )
            .into_any_element(),
            // The light only shines on words typed while speaking.
            setting(
                "Light up new words",
                Toggle::new("glow", "Light up new words", glow)
                    .enabled(live)
                    .on_change(|on, _, cx| state::change(cx, |s| s.glow = *on)),
            )
            .when(!live, |row| row.text_color(cx.theme().text_3))
            .into_any_element(),
            setting(
                "Remove ums and repeats",
                Toggle::new("cleanup", "Remove ums and repeats", cleanup != Cleanup::Off).on_change(|on, _, cx| {
                    state::change(cx, |s| s.cleanup = if *on { Cleanup::Light } else { Cleanup::Off })
                }),
            )
            .into_any_element(),
        ];
        rows.extend(language(cx).map(|menu| setting("Language", menu).into_any_element()));
        rows
    }

    /// The small things.
    fn general(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let settings = &state::state(cx).read(cx).settings;
        let (look, sounds, login) = (settings.look, settings.sounds, settings.start_at_login);
        vec![
            setting(
                "Look",
                Segments::new("look", &[("Auto", 58.), ("Light", 60.), ("Dark", 58.)], look as usize)
                    .label("Look")
                    .on_change(|ix, _, cx| state::change(cx, |s| s.look = [Look::Auto, Look::Light, Look::Dark][*ix])),
            )
            .into_any_element(),
            setting("Sounds", Toggle::new("sounds", "Sounds", sounds).on_change(|on, _, cx| state::change(cx, |s| s.sounds = *on)))
                .into_any_element(),
            setting(
                "Start at login",
                Toggle::new("login", "Start at login", login).on_change(|on, _, cx| state::change(cx, |s| s.start_at_login = *on)),
            )
            .into_any_element(),
        ]
    }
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
    Some(
        Popup::new("language", "Language", choices, selected)
            .align_right()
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
            .child(group("Dictation", self.dictation(window, cx), cx))
            .child(self.mics.clone())
            .child(self.words.clone())
            .child(group("History", keep::rows(self.ask, cx), cx))
            // The last box ends the page: the scroller has its own room below.
            .child(group("General", self.general(cx), cx).pb_0());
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
