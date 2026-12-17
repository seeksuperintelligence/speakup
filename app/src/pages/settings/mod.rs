//! The Settings page: one line per setting, in groups, and everything takes effect at once.

mod cleanup;
mod languages;
pub mod menu;
pub mod mics;
mod permissions;
mod recorder;
#[cfg(all(test, feature = "shots"))]
mod tests;
mod words;

use crate::{
    assets::{Icon, icon},
    pages::{header, label, row},
    state::{self, Command, State},
    theme::{ActiveTheme, PAGE_LEFT, PAGE_RIGHT, u},
    widgets::{Button, Scrollbar, Segments, Toggle},
    window::{MainWindow, Section},
};
use gpui::{
    AnyElement, App, Context, Div, Entity, IntoElement, Render, ScrollHandle, SharedString, Subscription, Window, div,
    prelude::*, px,
};
use menu::{Choice, Popup};
use mics::MicList;
use speakup_core::{Cleanup, Trigger};
use words::WordsEditor;

/// The height of a line with one control in it.
const LINE: f32 = 42.;

pub struct SettingsPage {
    scroll: ScrollHandle,
    mics: Entity<MicList>,
    words: Entity<WordsEditor>,
    _subs: [Subscription; 2],
}

/// Goes to the list of microphones from anywhere in the window.
pub fn show_microphones(main: &mut MainWindow, window: &mut Window, cx: &mut Context<MainWindow>) {
    main.go(Section::Settings, window, cx);
    main.settings.update(cx, |page, cx| page.show(Part::Microphone, cx));
}

/// The groups of the page, in the order they are shown. Each one is one child of the scrolling element.
#[derive(Clone, Copy)]
enum Part {
    Microphone = 2,
    Permissions = 4,
}

impl SettingsPage {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            scroll: ScrollHandle::new(),
            mics: cx.new(|cx| MicList::new(window, cx)),
            words: cx.new(|cx| WordsEditor::new(window, cx)),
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

    fn show(&mut self, part: Part, cx: &mut Context<Self>) {
        self.scroll.scroll_to_top_of_item(part as usize);
        cx.notify();
    }

    fn talking(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let state = state::state(cx);
        let (trigger, live) = (state.read(cx).settings.trigger, state.read(cx).settings.live);
        let hint = live_hint(state.read(cx));
        let show_permissions = cx.listener(|this, _: &(), _, cx| this.show(Part::Permissions, cx));
        group()
            .child(line("Shortcut", recorder::field(show_permissions, window, cx)))
            .child(line(
                "To talk",
                control().child(
                    Segments::new("trigger", &[("Hold the key", 107.), ("Press once", 96.)], trigger as usize)
                        .on_change(|ix, _, cx| state::change(cx, |s| s.trigger = [Trigger::Hold, Trigger::Press][*ix])),
                ),
            ))
            .child(
                row(
                    div(),
                    hint_text(
                        match trigger {
                            Trigger::Hold => "Press it twice to keep listening",
                            Trigger::Press => "Press it again to stop",
                        },
                        cx,
                    ),
                )
                .pb(u(9.)),
            )
            .child(line(
                "Type while I speak",
                control()
                    .child(
                        Toggle::new("live", "Type while I speak", live)
                            .on_change(|on, _, cx| state::change(cx, |s| s.live = *on)),
                    )
                    .child(hint_text(hint, cx)),
            ))
    }

    fn writing(&self, cx: &mut Context<Self>) -> Div {
        let cleanup = state::state(cx).read(cx).settings.cleanup;
        group()
            .child(line(
                "Cleanup",
                control()
                    .child(
                        Segments::new("cleanup", &[("Off", 46.), ("Light", 58.), ("Full", 48.)], cleanup as usize)
                            .on_change(|ix, _, cx| {
                                state::change(cx, |s| s.cleanup = [Cleanup::Off, Cleanup::Light, Cleanup::Full][*ix])
                            }),
                    )
                    .child(hint_text("Never changes your words", cx)),
            ))
            .child(row(div(), cleanup::sample(cleanup, cx)).pt(u(3.)).pb(u(11.)))
            .child(tall("My words", self.words.clone()))
            .child(line("Language", language(cx)))
    }

    fn small(&self, cx: &mut Context<Self>) -> Div {
        let state = state::state(cx);
        let (sounds, login) = (state.read(cx).settings.sounds, state.read(cx).settings.start_at_login);
        group()
            .child(line(
                "Sounds",
                control()
                    .child(Toggle::new("sounds", "Sounds", sounds).on_change(|on, _, cx| state::change(cx, |s| s.sounds = *on)))
                    .child(hint_text("A soft tick at the start and the end", cx)),
            ))
            .child(line(
                "Start at login",
                control()
                    .child(
                        Toggle::new("login", "Start at login", login)
                            .on_change(|on, _, cx| state::change(cx, |s| s.start_at_login = *on)),
                    )
                    .child(hint_text("Ready when your Mac is", cx)),
            ))
    }

    fn about(&self, cx: &mut Context<Self>) -> Div {
        let theme = *cx.theme();
        group().child(tall(
            "About",
            div()
                .flex()
                .flex_col()
                .items_start()
                .gap(u(10.))
                .pt(u(11.))
                .child(
                    div()
                        .child(concat!("SpeakUp ", env!("CARGO_PKG_VERSION")))
                        .child(
                            div()
                                .text_color(theme.text_3)
                                .child("Nothing you say leaves this Mac. SpeakUp goes online only to download models."),
                        ),
                )
                .child(
                    Button::new("folder")
                        .label("Show models in Finder")
                        .on_click(|_, _, cx| state::act(Command::ShowModelsInFinder, cx)),
                ),
        ))
    }
}

/// Why the words appear when they do.
fn live_hint(state: &State) -> SharedString {
    match state.in_use() {
        Some(model) if state.settings.live && !model.info.live => format!("{} types in short steps", model.info.name).into(),
        _ if state.settings.live => "Words appear as you say them".into(),
        _ => "Words appear when you stop".into(),
    }
}

fn language(cx: &App) -> AnyElement {
    let state = state::state(cx).read(cx);
    let codes = match state.in_use() {
        Some(model) => model.info.languages,
        None => return control().child(hint_text("Depends on the model. Get one first", cx)).into_any_element(),
    };
    match codes {
        [] => control().child("Automatic").into_any_element(),
        [only] => control()
            .child(languages::name(only))
            .child(hint_text("More with another model", cx))
            .into_any_element(),
        codes => {
            let codes = languages::sorted(codes);
            let selected = state.settings.language.as_deref().and_then(|code| codes.iter().position(|c| *c == code));
            let choices = std::iter::once(Choice::new("Automatic", ""))
                .chain(codes.iter().map(|code| Choice::new(languages::name(code), languages::english(code))))
                .collect();
            let hint = if selected.is_none() { "Finds out by itself" } else { "Listens for this one only" };
            control()
                .child(Popup::new("language", "Language", choices, selected.map_or(0, |ix| ix + 1)).on_change(
                    move |ix, _, cx| {
                        let code = ix.checked_sub(1).map(|ix| codes[ix].to_string());
                        state::change(cx, |s| s.language = code);
                    },
                ))
                .child(hint_text(hint, cx))
                .into_any_element()
        }
    }
}

/// A group of lines.
fn group() -> Div {
    div().flex().flex_col().flex_none()
}

/// The content of a line: the control, then a few quiet words.
fn control() -> Div {
    div().flex().items_center().gap(u(12.)).min_w_0()
}

fn hint_text(text: impl Into<SharedString>, cx: &App) -> Div {
    div().min_w_0().text_color(cx.theme().text_3).child(text.into())
}

fn line(name: &'static str, content: impl IntoElement) -> Div {
    row(label(name), content).min_h(u(LINE)).items_center()
}

/// For content that is more than one line high: the name stays next to the first one.
fn tall(name: &'static str, content: impl IntoElement) -> Div {
    row(label(name).pt(u(11.)), content)
}

/// Between two groups. It lies on the axis, like everything else.
fn hairline(cx: &App) -> Div {
    div().flex_none().h(px(1.)).my(u(9.)).ml(u(PAGE_LEFT)).mr(u(PAGE_RIGHT)).bg(cx.theme().line)
}

/// A small icon in front of a word.
fn mark(name: Icon, color: gpui::Hsla) -> gpui::Svg {
    icon(name, 16.).text_color(color)
}

impl Render for SettingsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let groups = [
            self.talking(window, cx),
            self.writing(cx),
            group().child(tall("Microphone", self.mics.clone())),
            self.small(cx),
            group().child(tall("Permissions", permissions::list(cx))),
            self.about(cx),
        ];
        let last = groups.len() - 1;
        div().size_full().flex().flex_col().child(header("Settings", div())).child(
            div()
                .relative()
                .group("scroll")
                .flex_1()
                .min_h_0()
                .child(
                    div()
                        .id("settings")
                        .size_full()
                        .flex()
                        .flex_col()
                        .overflow_y_scroll()
                        .track_scroll(&self.scroll)
                        .children(groups.into_iter().enumerate().map(|(ix, group)| {
                            // The hairline belongs to the group above it, so a group that is scrolled to starts clean.
                            if ix == last { group.pb(u(20.)) } else { group.child(hairline(cx)) }
                        })),
                )
                .child(Scrollbar::new("settings-scrollbar", &self.scroll)),
        )
    }
}
