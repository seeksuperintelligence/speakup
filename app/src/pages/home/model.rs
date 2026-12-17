//! The model box on Home: one model at a time, picked with a slider from small to large.
//!
//! Moving the slider only looks at another model; it never switches. The bottom of the box says how
//! accurate and how large the model is, and offers the one thing to do with it: Use, Download, pause,
//! Try again. Its states swap in place, so the box never changes its size.

use crate::{
    assets::{Icon, icon},
    pages::{icon_button, size},
    state::{self, Command, Engine, State},
    theme::{ActiveTheme, MEDIUM, u},
    widgets::{Button, ButtonKind, Progress, SNAPPY, focus_ring, surface, tip},
};
use gpui::{
    AnimationExt as _, AnyElement, App, ClickEvent, Context, FocusHandle, FontFeatures, FontWeight, IntoElement, KeyDownEvent,
    Render, Role, SpringAnimation, Subscription, Window, div, prelude::*, relative,
};
use speakup_core::{ModelInfo, ModelState, catalog::CATALOG};
use std::sync::Arc;

/// The box's width at every window size.
pub const WIDTH: f32 = 340.;
/// The slider: its thumb, and the room for a stop to hit.
const THUMB: f32 = 24.;
const STOP: f32 = 28.;

pub struct ModelBox {
    /// The model the slider stands on.
    at: usize,
    /// The slider was moved by hand; until then it follows the model in use.
    moved: bool,
    /// "Delete it?" stands in the bottom part.
    asking: bool,
    focus: FocusHandle,
    _subs: [Subscription; 1],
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

impl ModelBox {
    pub fn new(_: &mut Window, cx: &mut Context<Self>) -> Self {
        Self { at: 0, moved: false, asking: false, focus: cx.focus_handle(), _subs: [cx.observe(&state::state(cx), |_, _, cx| cx.notify())] }
    }

    /// Looks at another model. Nothing switches.
    fn look(&mut self, at: usize, cx: &mut Context<Self>) {
        let at = at.min(CATALOG.len() - 1);
        if self.at != at {
            self.at = at;
            self.asking = false;
        }
        self.moved = true;
        cx.notify();
    }

    /// The track with five stops and the white thumb, "Small" and "Large" under it.
    fn slider(&self, stops: Vec<(&'static str, bool, bool)>, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = *cx.theme();
        let last = (CATALOG.len() - 1) as f32;
        let stops = stops.into_iter().enumerate().map(|(ix, (name, here, in_use))| {
            let dot = if in_use {
                theme.accent
            } else if here {
                theme.text
            } else {
                theme.text_3.opacity(0.6)
            };
            div()
                .id(("stop", ix))
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(u(STOP))
                .mx(u(-(STOP - 6.) / 2.))
                .cursor_pointer()
                .child(div().size(u(6.)).rounded_full().bg(dot))
                .tooltip(tip(name, None))
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    this.look(ix, cx);
                }))
        });
        let thumb = div()
            .absolute()
            .top(u((STOP - THUMB) / 2.))
            .size(u(THUMB))
            .rounded_full()
            .bg(gpui::linear_gradient(180., gpui::linear_color_stop(gpui::white(), 0.), gpui::linear_color_stop(gpui::rgb(0xdcdce0), 1.)))
            .shadow(vec![gpui::BoxShadow {
                color: gpui::black().opacity(0.55),
                offset: gpui::point(gpui::px(0.), gpui::px(2.)),
                blur_radius: gpui::px(6.),
                spread_radius: gpui::px(0.),
                inset: false,
            }])
            .with_spring("thumb", SpringAnimation::new(SNAPPY).to(self.at as f32 / last), |el, t| {
                // The thumb's centre goes from the first stop's centre, 14 in, to the last one's.
                el.left(relative(t)).ml(u(14. - THUMB / 2. - 28. * t))
            });
        div()
            .flex()
            .flex_col()
            .child(
                div()
                    .id("slider")
                    .role(Role::Slider)
                    .aria_label("Model")
                    .aria_numeric_value(self.at as f64)
                    .track_focus(&self.focus)
                    .tab_index(0)
                    .relative()
                    .h(u(STOP))
                    .mt(u(14.))
                    .mb(u(4.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(u(11.))
                    .rounded(u(14.))
                    .focus_visible(focus_ring(&theme))
                    .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| match event.keystroke.key.as_str() {
                        "left" | "down" => this.look(this.at.saturating_sub(1), cx),
                        "right" | "up" => this.look(this.at + 1, cx),
                        "escape" if this.asking => {
                            this.asking = false;
                            cx.notify();
                        }
                        _ => return,
                    }))
                    .child(div().absolute().left_0().right_0().h(u(6.)).rounded_full().bg(theme.window_bg).border_1().border_color(theme.surface_border))
                    .children(stops)
                    .child(thumb),
            )
            .child(
                div()
                    .flex()
                    .justify_between()
                    .text_size(u(13.))
                    .line_height(u(18.))
                    .text_color(theme.text_2)
                    .child("Small")
                    .child("Large"),
            )
    }

    /// Accuracy and size, or what happens to the file, left; the one thing to do, right. A download draws
    /// its bar along the bottom.
    /// `line` is what `second_line` says; `first` is true while no model is in use, so Download is blue.
    fn bottom(&self, info: &'static ModelInfo, model: &ModelState, doing: Doing, line: String, first: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = *cx.theme();
        let id = info.id;
        let send = |command: Command| once(move |_, _, cx| state::act(command.clone(), cx));
        let quiet = |text: String| div().text_size(u(13.)).line_height(u(18.)).text_color(theme.text_2).font_features(even_digits()).child(text);
        let facts = div()
            .text_size(u(13.))
            .line_height(u(18.))
            .text_color(theme.text_2)
            .font_features(even_digits())
            .child(div().child(div().flex().gap(u(4.)).child(div().font_weight(MEDIUM).text_color(theme.text).child(format!("{:.1}%", info.right))).child("accurate")))
            .child(size(info.bytes));
        let fraction = match model {
            ModelState::Downloading { done, .. } | ModelState::Paused { done } | ModelState::Waiting { done } => *done as f32 / info.bytes.max(1) as f32,
            _ => 0.,
        };
        let cancel = || Button::new("cancel").icon(Icon::Close).tip("Cancel download", None).on_click(send(Command::CancelDownload(id)));
        let (left, right): (AnyElement, AnyElement) = match doing {
            Doing::Get => (facts.into_any_element(), Button::new("act").kind(if first { ButtonKind::Primary } else { ButtonKind::Plain }).icon(Icon::ArrowDown).label("Download").on_click(send(Command::Download(id))).into_any_element()),
            Doing::NoRoom => (quiet(line).into_any_element(), div().into_any_element()),
            Doing::Loading => (
                quiet(line).into_any_element(),
                div().flex().gap(u(6.)).child(Button::new("act").icon(Icon::Pause).tip("Pause", None).on_click(send(Command::Pause(id)))).child(cancel()).into_any_element(),
            ),
            Doing::Paused => (
                quiet(line).into_any_element(),
                div().flex().gap(u(6.)).child(Button::new("act").icon(Icon::Resume).tip("Resume", None).on_click(send(Command::Download(id)))).child(cancel()).into_any_element(),
            ),
            Doing::Checking | Doing::Starting => (quiet(line).into_any_element(), quiet(if doing == Doing::Starting { "Loading".into() } else { String::new() }).into_any_element()),
            Doing::Retry => (quiet(line.clone()).id("why").tooltip(tip(line.clone(), None)).truncate().into_any_element(), Button::new("act").label("Try again").on_click(send(Command::Download(id))).into_any_element()),
            Doing::Broken => (quiet(line.clone()).id("why").tooltip(tip(line.clone(), None)).truncate().into_any_element(), Button::new("act").label("Try again").on_click(send(Command::Use(id))).into_any_element()),
            Doing::Here => (
                facts.into_any_element(),
                div()
                    .flex()
                    .items_center()
                    .gap(u(4.))
                    .child(icon_button("bin", Icon::Trash, 16., "Delete", cx).on_click(once(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.asking = true;
                        window.focus(&this.focus, cx);
                        cx.notify();
                    }))))
                    .child(Button::new("act").label("Use").on_click(send(Command::Use(id))))
                    .into_any_element(),
            ),
            Doing::InUse => (
                facts.into_any_element(),
                div()
                    .flex()
                    .items_center()
                    .gap(u(6.))
                    .h(u(26.))
                    .px(u(10.))
                    .rounded(u(8.))
                    .bg(theme.accent_fill.opacity(0.15))
                    .text_size(u(13.))
                    .font_weight(MEDIUM)
                    .text_color(theme.accent_text)
                    .child(icon(Icon::Check, 13.).text_color(theme.accent_text))
                    .child("In use")
                    .into_any_element(),
            ),
            Doing::Asking => (
                quiet(line).into_any_element(),
                div()
                    .flex()
                    .gap(u(6.))
                    .child(Button::new("keep").label("Keep").on_click(once(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.asking = false;
                        cx.notify();
                    }))))
                    .child(Button::new("act").label("Delete").on_click(once(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.asking = false;
                        state::act(Command::Remove(id), cx);
                    }))))
                    .into_any_element(),
            ),
        };
        div()
            .flex()
            .flex_col()
            .gap(u(8.))
            .child(div().flex().items_end().justify_between().gap(u(12.)).h(u(36.)).child(div().min_w_0().child(left)).child(div().flex_none().child(right)))
            .when(matches!(doing, Doing::Loading | Doing::Paused), |el| el.child(Progress::new("bar", fraction)))
    }
}

impl Render for ModelBox {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = *cx.theme();
        let state = state::state(cx).read(cx);
        // Until the slider is moved by hand it opens at the model in use.
        if !self.moved {
            if let Some(ix) = state.settings.model.as_deref().and_then(|id| CATALOG.iter().position(|info| info.id == id)) {
                self.at = ix;
            }
        }
        let Some(model) = state.models.get(self.at) else { return div() };
        let (info, model_state) = (model.info, model.state.clone());
        // A model that went away while the box asked has nothing left to delete.
        if self.asking && model_state != ModelState::Ready {
            self.asking = false;
        }
        let doing = Doing::of(info, &model_state, state, self.asking);
        let line = second_line(info, &model_state, doing, state);
        let first = state.in_use().is_none();
        let stops = state
            .models
            .iter()
            .map(|model| (model.info.name, model.state == ModelState::Ready, state.settings.model.as_deref() == Some(model.info.id)))
            .collect();
        let slider = self.slider(stops, cx);
        let bottom = self.bottom(info, &model_state, doing, line, first, cx);
        let id = info.id;
        surface(cx)
            .size_full()
            .flex()
            .flex_col()
            .px(u(20.))
            .py(u(18.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().text_size(u(18.)).line_height(u(24.)).font_weight(FontWeight::SEMIBOLD).truncate().child(info.name))
                    .child(icon_button("page", Icon::ArrowOut, 14., "Open on Hugging Face", cx).mr(u(-6.)).on_click(once(move |_, _, cx| state::act(Command::OpenPage(id), cx)))),
            )
            .child(div().text_size(u(13.)).line_height(u(18.)).text_color(theme.text_2).truncate().child(info.about))
            .child(slider)
            .child(div().flex_1().min_h(u(12.)))
            .child(bottom)
    }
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
