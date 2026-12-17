//! The Models page, the first screen: the five speech models, how accurate and how large each one is,
//! and one round action at the right of each.
//!
//! Nothing moves when something changes. The second line and the action swap in place, and the cross or
//! the bin appear in the free gutter right of the column, never inside it.

use crate::{
    assets::{Icon, icon},
    pages::{heading, icon_button, page, size},
    state::{self, Command, Engine, State},
    theme::{ActiveTheme, Theme, u},
    widgets::{Button, focus_ring, progress_ring, tip},
};
use gpui::{
    AnyElement, App, ClickEvent, Context, FocusHandle, FontFeatures, FontWeight, IntoElement, KeyDownEvent, Render, Role, Stateful,
    Subscription, Window, div, prelude::*,
};
use speakup_core::{ModelInfo, ModelState};
use std::sync::Arc;

/// Widths of the columns right of the name, and the height of a row.
const ACCURACY: f32 = 84.;
const SIZE: f32 = 84.;
const ACTION: f32 = 64.;
const HEIGHT: f32 = 68.;
/// Room right of the column for the cross and the bin. The column has at least 32 beside it.
const GUTTER: f32 = 32.;

pub struct ModelsPage {
    /// The row under the pointer.
    hovered: Option<&'static str>,
    /// The row that asks "Delete it?" right now.
    asking: Option<&'static str>,
    /// One per row, so Esc reaches the row that asks.
    focus: Vec<FocusHandle>,
    _subs: [Subscription; 1],
}

/// Everything one row shows, taken from the state before drawing.
struct Line {
    info: &'static ModelInfo,
    model: ModelState,
    doing: Doing,
    second: String,
}

/// What a row offers, from the file, the engine and the disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Doing {
    Get,
    /// Absent, and the disk has too little room for it.
    NoRoom,
    Loading,
    Paused,
    Checking,
    Retry,
    Here,
    /// In use, and the engine is still reading the file.
    Starting,
    InUse,
    /// In use, but the engine cannot run it.
    Broken,
    /// "Delete it?"
    Asking,
}

impl Doing {
    pub fn of(info: &ModelInfo, model: &ModelState, state: &State, asking: bool) -> Self {
        let in_use = state.settings.model.as_deref() == Some(info.id);
        match model {
            // 0 means that nobody has looked at the disk yet.
            ModelState::Absent if state.free_bytes > 0 && state.free_bytes < info.bytes => Doing::NoRoom,
            ModelState::Absent => Doing::Get,
            ModelState::Downloading { .. } | ModelState::Waiting { .. } => Doing::Loading,
            ModelState::Paused { .. } => Doing::Paused,
            ModelState::Checking => Doing::Checking,
            ModelState::Failed { .. } => Doing::Retry,
            ModelState::Ready if asking => Doing::Asking,
            ModelState::Ready if in_use => match state.engine {
                Engine::Failed(_) => Doing::Broken,
                Engine::Loading => Doing::Starting,
                Engine::Ready | Engine::Empty => Doing::InUse,
            },
            ModelState::Ready => Doing::Here,
        }
    }
}

impl ModelsPage {
    pub fn new(_: &mut Window, cx: &mut Context<Self>) -> Self {
        Self { hovered: None, asking: None, focus: Vec::new(), _subs: [cx.observe(&state::state(cx), |_, _, cx| cx.notify())] }
    }

    fn ask(&mut self, id: Option<&'static str>, cx: &mut Context<Self>) {
        if self.asking != id {
            self.asking = id;
            cx.notify();
        }
    }

    fn row(&mut self, ix: usize, line: Line, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = *cx.theme();
        let Line { info, model, doing, second } = line;
        let id = info.id;
        while self.focus.len() <= ix {
            self.focus.push(cx.focus_handle());
        }
        let focus = self.focus[ix].clone();
        // The gutter shows for the pointer, and for the keyboard while the focus is in the row.
        let near = self.hovered == Some(id) || (window.last_input_was_keyboard() && focus.contains_focused(window, cx));

        let name = div()
            .flex()
            .items_center()
            .min_w_0()
            .child(div().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).child(info.name))
            .child(
                // Its arrow's ink stands 6 after the name; the 28 square around it may reach over the line.
                icon_button("page", Icon::ArrowOut, 14., "Open on Hugging Face", cx)
                    .ml(u(-5.))
                    .my(u(-4.))
                    .on_click(once(move |_, _, cx| state::act(Command::OpenPage(id), cx))),
            );
        // A reason can be longer than the line, so all of it is in a tooltip too.
        let failed = matches!(doing, Doing::Retry | Doing::Broken);
        let second = div()
            .id("second")
            .when(failed, |el| el.tooltip(tip(second.clone(), None)))
            .text_size(u(14.))
            .line_height(u(20.))
            .text_color(theme.text_quiet)
            .font_features(even_digits())
            .truncate()
            .child(second);
        let value = |text: String| {
            div().flex().flex_none().justify_end().text_size(u(14.)).text_color(theme.text_2).font_features(even_digits()).child(text)
        };
        let accuracy = if info.right > 0. { format!("{:.1}%", info.right) } else { String::new() };

        div()
            .id(id)
            .role(Role::Group)
            .aria_label(info.name)
            .track_focus(&focus)
            .relative()
            .flex()
            .items_center()
            .h(u(HEIGHT))
            // The row reaches into the gutter, so the pointer can get to the cross without leaving it.
            .mr(u(-GUTTER))
            .pr(u(GUTTER))
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if *hovered {
                    this.hovered = Some(id);
                } else if this.hovered == Some(id) {
                    this.hovered = None;
                    // Leaving the row is an answer too.
                    if this.asking == Some(id) {
                        this.asking = None;
                    }
                }
                cx.notify();
            }))
            .when(doing == Doing::Asking, |el| {
                el.on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                    if event.keystroke.key == "escape" {
                        this.ask(None, cx);
                        cx.stop_propagation();
                    }
                }))
            })
            .when(doing == Doing::Here, |el| el.cursor_pointer().on_click(once(move |_, _, cx| state::act(Command::Use(id), cx))))
            .child(div().flex_1().min_w_0().child(name).child(second))
            .child(value(accuracy).w(u(ACCURACY)))
            .child(value(size(info.bytes)).w(u(SIZE)))
            .child(div().flex().flex_none().justify_end().w(u(ACTION)).child(self.action(info, &model, doing, &focus, &theme, cx)))
            .child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .right_0()
                    .w(u(GUTTER))
                    .flex()
                    .items_center()
                    .justify_end()
                    .children(self.gutter(id, doing, near, &focus, cx)),
            )
            .into_any_element()
    }

    /// The round button at the right of a row, or what stands there instead.
    fn action(&self, info: &'static ModelInfo, model: &ModelState, doing: Doing, row: &FocusHandle, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let id = info.id;
        let send = |command: Command| once(move |_, _, cx| state::act(command.clone(), cx));
        let fraction = match model {
            ModelState::Downloading { done, .. } | ModelState::Paused { done } | ModelState::Waiting { done } => *done as f32 / info.bytes.max(1) as f32,
            _ => 0.,
        };
        let ring = |color| progress_ring(fraction, 30., color, theme.line);
        let quiet = progress_ring(1., 30., theme.line, theme.line);
        match doing {
            Doing::Get => round("Download", theme).bg(theme.fill).child(icon(Icon::ArrowDown, 16.).text_color(theme.text)).on_click(send(Command::Download(id))).into_any_element(),
            Doing::NoRoom => div()
                .id("action")
                .role(Role::Button)
                .aria_label("Download, not enough space")
                .flex()
                .items_center()
                .justify_center()
                .size(u(30.))
                .rounded_full()
                .bg(theme.fill_2)
                .child(icon(Icon::ArrowDown, 16.).text_color(theme.text_3))
                .tooltip(tip("Not enough space", None))
                .into_any_element(),
            // While the connection is gone nothing arrives, so the ring is grey until it does again.
            Doing::Loading => round("Pause", theme)
                .child(ring(if matches!(model, ModelState::Waiting { .. }) { theme.rest } else { theme.accent }).child(icon(Icon::Pause, 14.).text_color(theme.text)))
                .on_click(send(Command::Pause(id)))
                .into_any_element(),
            Doing::Paused => round("Resume", theme)
                .child(ring(theme.rest).child(icon(Icon::ArrowDown, 14.).text_color(theme.text)))
                .on_click(send(Command::Download(id)))
                .into_any_element(),
            Doing::Retry => round("Try again", theme).bg(theme.fill).child(icon(Icon::Retry, 16.).text_color(theme.text)).on_click(send(Command::Download(id))).into_any_element(),
            Doing::Broken => round("Try again", theme).bg(theme.fill).child(icon(Icon::Retry, 16.).text_color(theme.text)).on_click(send(Command::Use(id))).into_any_element(),
            Doing::Checking | Doing::Starting => quiet.into_any_element(),
            Doing::Here => Button::new("action").label("Use").on_click(send(Command::Use(id))).into_any_element(),
            Doing::InUse => div()
                .id("action")
                .flex()
                .items_center()
                .justify_center()
                .size(u(30.))
                .role(Role::Image)
                .aria_label("In use")
                .child(icon(Icon::Check, 16.).text_color(theme.accent_text))
                .into_any_element(),
            Doing::Asking => {
                let row = row.clone();
                Button::new("action")
                    .label("Delete")
                    .width(56.)
                    .on_click(once(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.ask(None, cx);
                        // The row goes back to Download, so the focus stays in it rather than getting lost.
                        window.focus(&row, cx);
                        state::act(Command::Remove(id), cx);
                    })))
                    .into_any_element()
            }
        }
    }

    /// The cross or the bin right of the column. Only near the pointer or the keyboard, or while asking.
    fn gutter(&self, id: &'static str, doing: Doing, near: bool, row: &FocusHandle, cx: &mut Context<Self>) -> Option<Stateful<gpui::Div>> {
        let button = match doing {
            // Its own id, so the bin's tooltip does not stay on it.
            Doing::Asking => icon_button("keep", Icon::Close, 16., "Keep it", cx).on_click(once(cx.listener(|this, _: &ClickEvent, _, cx| this.ask(None, cx)))),
            _ if !near => return None,
            Doing::Loading | Doing::Paused => icon_button("gutter", Icon::Close, 16., "Cancel download", cx)
                .on_click(once(move |_, _, cx| state::act(Command::CancelDownload(id), cx))),
            Doing::Here | Doing::InUse | Doing::Broken | Doing::Starting => icon_button("gutter", Icon::Trash, 16., "Delete", cx)
                .on_click(once(cx.listener({
                    let row = row.clone();
                    move |this, _: &ClickEvent, window, cx| {
                        this.ask(Some(id), cx);
                        // So that Esc reaches the row, also after a click.
                        window.focus(&row, cx);
                    }
                }))),
            _ => return None,
        };
        Some(button)
    }
}

impl Render for ModelsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = state::state(cx).read(cx);
        // A model that went away while its row asked has nothing left to delete.
        if self.asking.is_some_and(|id| state.model(id).is_none_or(|m| m.state != ModelState::Ready)) {
            self.asking = None;
        }
        let lines: Vec<Line> = state
            .models
            .iter()
            .map(|m| {
                let doing = Doing::of(m.info, &m.state, state, self.asking == Some(m.info.id));
                Line { info: m.info, model: m.state.clone(), doing, second: second_line(m.info, &m.state, doing, state) }
            })
            .collect();
        let rows: Vec<AnyElement> = lines.into_iter().enumerate().map(|(ix, line)| self.row(ix, line, window, cx)).collect();

        let heading = |text: &'static str, width: f32| heading(text, cx).flex().flex_none().justify_end().w(u(width));
        let headings = div()
            .flex()
            .pb(u(10.))
            .child(crate::pages::heading("Speech model", cx).flex_1().min_w_0())
            .child(
                div()
                    .id("accuracy")
                    .child(heading("Accuracy", ACCURACY))
                    .tooltip(tip("Words right in clear English speech, from the LibriSpeech test", None)),
            )
            .child(heading("Size", SIZE))
            .child(div().flex_none().w(u(ACTION)));
        page("models", "Models", div().flex().flex_col().child(headings).children(rows), cx)
    }
}

/// A round button 30 across, for the action of a row. Its id stays the same in every state, so the
/// keyboard focus stays on it while it changes.
fn round(name: &'static str, theme: &Theme) -> Stateful<gpui::Div> {
    let (fill_hover, text) = (theme.fill_hover, theme.text);
    div()
        .id("action")
        .role(Role::Button)
        .aria_label(name)
        .tab_index(0)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(u(30.))
        .rounded_full()
        .text_color(text)
        .cursor_pointer()
        .hover(move |style| style.bg(fill_hover))
        .active(|style| style.opacity(0.7))
        .focus_visible(focus_ring(theme))
        .tooltip(tip(name, None))
}

/// The second line of a row: what the model knows, how far its download is, or what is in the way.
fn second_line(info: &ModelInfo, model: &ModelState, doing: Doing, state: &State) -> String {
    match (doing, model, &state.engine) {
        (Doing::Asking, ..) => format!("Delete it? Frees {}", size(info.bytes)),
        (Doing::NoRoom, ..) => format!("Needs {}, {} free", size(info.bytes), space(state.free_bytes)),
        (_, ModelState::Downloading { done, speed }, _) => progress(*done, info.bytes, *speed),
        (_, ModelState::Paused { done }, _) => format!("Paused at {}%", percent(*done, info.bytes)),
        (_, ModelState::Waiting { .. }, _) => "The connection dropped".into(),
        (_, ModelState::Checking, _) => "Checking".into(),
        (_, ModelState::Failed { why, .. }, _) => why.clone(),
        (Doing::Broken, _, Engine::Failed(why)) => why.clone(),
        _ => described(info),
    }
}

/// "English, live", "14 languages".
pub fn described(info: &ModelInfo) -> String {
    let languages = match info.languages {
        ["en"] => "English".to_string(),
        [_] => "1 language".into(),
        many => format!("{} languages", many.len()),
    };
    if info.live { format!("{languages}, live") } else { languages }
}

/// Whole percent, rounded down, so 100% never shows before the last byte.
fn percent(done: u64, total: u64) -> u64 {
    (done.saturating_mul(100) / total.max(1)).min(100)
}

/// "43%, 15 seconds left", or "43%" while the speed is not known.
fn progress(done: u64, total: u64, speed: u64) -> String {
    let percent = percent(done, total);
    if speed == 0 { format!("{percent}%") } else { format!("{percent}%, {}", time_left(total.saturating_sub(done), speed)) }
}

/// "15 seconds left", "3 minutes left", "2 hours left".
fn time_left(bytes: u64, speed: u64) -> String {
    let seconds = (bytes as f64 / speed.max(1) as f64).max(1.);
    let (count, unit) = if seconds < 59.5 {
        (seconds.round(), "second")
    } else if seconds < 3570. {
        ((seconds / 60.).round(), "minute")
    } else {
        ((seconds / 3600.).round(), "hour")
    };
    format!("{count:.0} {unit}{} left", if count == 1. { "" } else { "s" })
}

/// Like `size`, but nobody needs the tenths of "214 GB".
fn space(bytes: u64) -> String {
    if bytes < 99_500_000_000 { size(bytes) } else { format!("{:.0} GB", bytes as f64 / 1e9) }
}

/// A click handler that ignores the second click of a double click. The actions swap in place, so that
/// click would land on whatever came instead, for example Pause where Download was. The click also ends
/// here: a button inside a row must not count as a click on the row (which means Use).
pub fn once(f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    move |event, window, cx| {
        cx.stop_propagation();
        if event.click_count() < 2 {
            f(event, window, cx);
        }
    }
}

/// Digits of equal width, so that numbers do not shake while they change.
pub fn even_digits() -> FontFeatures {
    static TNUM: std::sync::LazyLock<Arc<Vec<(String, u32)>>> = std::sync::LazyLock::new(|| Arc::new(vec![("tnum".into(), 1)]));
    FontFeatures(TNUM.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use speakup_core::catalog::CATALOG;

    #[test]
    fn a_download_is_told_in_plain_words() {
        assert_eq!(progress(205_000_000, 477_000_000, 18_000_000), "42%, 15 seconds left");
        assert_eq!(progress(205_000_000, 477_000_000, 0), "42%");
        assert_eq!(progress(476_999_999, 477_000_000, 0), "99%");
        assert_eq!(time_left(1, 18_000_000), "1 second left");
        assert_eq!(time_left(1_900_000_000, 10_000_000), "3 minutes left");
        assert_eq!(time_left(70_000_000, 1_000_000), "1 minute left");
        assert_eq!(time_left(1_900_000_000, 100_000), "5 hours left");
        assert_eq!(space(214_000_000_000), "214 GB");
        assert_eq!(space(900_000_000), "900 MB");
    }

    #[test]
    fn every_model_says_what_it_knows() {
        let lines: Vec<String> = CATALOG.iter().map(described).collect();
        assert_eq!(lines, ["English, live", "14 languages", "25 languages, live", "100 languages", "14 languages"]);
        assert!(CATALOG.iter().all(|info| info.right > 90.), "every model has a measured accuracy");
    }
}
