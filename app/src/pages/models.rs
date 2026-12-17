//! The Models page: what can be downloaded, what is here, and which one listens.
//!
//! Nothing moves when something changes. The button swaps inside a slot at the right, the sentence gives
//! way to the numbers, and the hairline under the row becomes the progress line.

use crate::{
    assets::{Icon, icon},
    pages::{group, header, row, size},
    state::{self, Command, Engine, State},
    theme::{ActiveTheme, BASE_REM, MEDIUM, PAGE_LEFT, PAGE_RIGHT, RADIUS, SIDEBAR_WIDTH, Theme, u},
    widgets::{Button, ButtonKind, SMOOTH, Scrollbar, focus_ring, tip},
};
use gpui::{
    AnimationExt as _, AnyElement, App, ClickEvent, Context, Div, FocusHandle, FontFeatures, FontWeight, Hsla, IntoElement,
    KeyDownEvent, Render, Role, ScrollHandle, SharedString, SpringAnimation, Subscription, Window, div, linear_color_stop,
    linear_gradient, prelude::*, px, relative,
};
use speakup_core::{ModelInfo, ModelState, catalog::Kind};
use std::sync::Arc;

pub struct ModelsPage {
    pub scroll: ScrollHandle,
    /// The model whose row asks "really delete?" right now.
    asking: Option<&'static str>,
    keyboard: KeyboardFollow,
    _subs: [Subscription; 1],
}

/// Everything one row shows.
struct Line {
    info: &'static ModelInfo,
    state: ModelState,
    doing: Doing,
    in_use: bool,
    /// The sentence when something is wrong.
    wrong: Option<SharedString>,
    last: bool,
}

/// What the slot at the right offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Doing {
    Get,
    NoRoom,
    Loading,
    Paused,
    Checking,
    Retry,
    Here,
    /// In use, but the engine is still reading the file.
    Starting,
    InUse,
    /// In use, but the engine cannot run it.
    Broken,
    /// "Really delete?"
    Asking,
}

impl Doing {
    pub fn of(info: &ModelInfo, model: &ModelState, state: &State, asking: bool) -> Self {
        let in_use = state.settings.model.as_deref() == Some(info.id);
        match model {
            // 0 means that nobody has looked at the disk yet.
            ModelState::Absent if state.free_bytes > 0 && state.free_bytes < info.bytes => Doing::NoRoom,
            ModelState::Absent => Doing::Get,
            ModelState::Downloading { .. } => Doing::Loading,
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

    /// The sentence when something is in the way.
    pub fn wrong(self, info: &ModelInfo, model: &ModelState, state: &State) -> Option<SharedString> {
        match (self, model, &state.engine) {
            (Doing::Retry, ModelState::Failed { why, .. }, _) | (Doing::Broken, _, Engine::Failed(why)) => Some(why.clone().into()),
            (Doing::NoRoom, ..) => Some(format!("Needs {}, {} free", size(info.bytes), space(state.free_bytes)).into()),
            _ => None,
        }
    }
}

/// How much fits next to each other, from the window width and the zoom.
#[derive(Clone, Copy)]
struct Look {
    narrow: bool,
    /// The content goes under the name instead of beside it.
    stacked: bool,
}

impl Look {
    fn of(window: &Window) -> Self {
        let width = window.viewport_size().width / window.rem_size() * BASE_REM - SIDEBAR_WIDTH;
        Self { narrow: width < 600., stacked: width < 540. }
    }
}

impl ModelsPage {
    pub fn new(_: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            scroll: ScrollHandle::new(),
            asking: None,
            keyboard: KeyboardFollow::default(),
            _subs: [cx.observe(&state::state(cx), |_, _, cx| cx.notify())],
        }
    }

    fn ask(&mut self, id: Option<&'static str>, cx: &mut Context<Self>) {
        self.asking = id;
        cx.notify();
    }

    /// Both groups, each in the order of the catalog.
    fn lines(&self, state: &State) -> [Vec<Line>; 2] {
        [true, false].map(|live| {
            let mut lines: Vec<Line> = state
                .models
                .iter()
                .filter(|m| m.info.kind == Kind::Speech && m.info.live == live)
                .map(|m| {
                    let doing = Doing::of(m.info, &m.state, state, self.asking == Some(m.info.id));
                    let wrong = doing.wrong(m.info, &m.state, state);
                    let in_use = state.settings.model.as_deref() == Some(m.info.id);
                    Line { info: m.info, state: m.state.clone(), doing, in_use, wrong, last: false }
                })
                .collect();
            if let Some(line) = lines.last_mut() {
                line.last = true;
            }
            lines
        })
    }

    fn slot(&self, line: &Line, cx: &mut Context<Self>) -> Div {
        let id = line.info.id;
        let trash = |kind| {
            Button::new("right")
                .icon(Icon::Trash)
                .kind(kind)
                .tip(format!("Delete {}", line.info.name), None)
                .on_click(once(cx.listener(move |this, _, _, cx| this.ask(Some(id), cx))))
        };
        let slot = slot(line.info, line.doing, ButtonKind::Plain, cx);
        match line.doing {
            Doing::Asking => slot
                .child(Button::new("left").label("Delete").on_click(once(cx.listener(move |this, _, _, cx| {
                    this.ask(None, cx);
                    state::act(Command::Remove(id), cx);
                }))))
                .child(Button::new("right").label("Keep").on_click(once(cx.listener(|this, _, _, cx| this.ask(None, cx))))),
            Doing::Here | Doing::Broken => slot.child(trash(ButtonKind::Plain)),
            Doing::InUse => slot.child(trash(ButtonKind::Quiet)),
            _ => slot,
        }
    }

    fn row(&self, line: &Line, focus: FocusHandle, look: Look, cx: &mut Context<Self>) -> AnyElement {
        let theme = *cx.theme();
        let info = line.info;

        let title = div().relative().top(u(-1.)).text_size(u(15.)).font_weight(FontWeight::SEMIBOLD).truncate();
        let name = div().child(title.child(info.name)).child(
            div().text_color(theme.text_3).font_features(even_digits()).truncate().child(match languages(info) {
                Some(languages) => format!("{}, {languages}", size(info.bytes)),
                None => size(info.bytes),
            }),
        );
        let text = div().flex_1().min_w_0().map(|el| match line.doing {
            Doing::Asking => {
                let then = if line.in_use { "Talking then needs another one." } else { "You can download it again." };
                el.child(div().text_color(theme.text).child(format!("Frees {}", size(info.bytes))))
                    .child(div().text_color(theme.text_3).child(then))
            }
            _ => el.child(sentence(info, &line.state, line.wrong.as_ref(), &theme)).child(facts(info, look.narrow, &theme)),
        });
        let content = div().flex().items_center().gap(u(8.)).child(text).child(self.slot(line, cx));

        let columns = row(name, content).min_h(u(64.)).py(u(11.)).items_center();
        // With a large zoom in a small window the two columns do not fit side by side.
        let columns = if look.stacked { columns.flex_col().items_stretch().gap(u(2.)) } else { columns };
        div()
            .id(info.id)
            .role(Role::Group)
            .aria_label(info.name)
            .track_focus(&focus)
            .flex_none()
            .relative()
            .when(line.doing == Doing::Asking, |el| {
                el.on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                    if event.keystroke.key == "escape" {
                        this.ask(None, cx);
                        cx.stop_propagation();
                    }
                }))
            })
            .child(columns)
            .child(
                div()
                    .absolute()
                    .left(u(PAGE_LEFT))
                    .right(u(PAGE_RIGHT))
                    .bottom_0()
                    .h(px(2.))
                    .child(progress_line(info, &line.state, line.doing, !line.last, &theme)),
            )
            .into_any_element()
    }
}

impl Render for ModelsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = *cx.theme();
        let look = Look::of(window);
        let entity = state::state(cx);
        let state = entity.read(cx);
        let disk = match (state.used_bytes(), state.free_bytes) {
            (0, 0) => String::new(),
            (0, free) => format!("{} free", space(free)),
            (used, 0) => format!("{} used", size(used)),
            (used, free) => format!("{} used, {} free", size(used), space(free)),
        };
        let groups = self.lines(state);

        let titles = [
            ("Writes while you speak", "Words appear as you talk."),
            ("Writes when you stop", "Words appear once you are done."),
        ];
        let mut children = Vec::new();
        for (lines, (title, about)) in groups.iter().zip(titles) {
            if lines.is_empty() {
                continue;
            }
            let top = if children.is_empty() { 6. } else { 26. };
            let about = div().text_color(theme.text_3).truncate().child(about);
            children.push(row(group(title, cx).whitespace_nowrap(), about).flex_none().pt(u(top)).pb(u(4.)).into_any_element());
            for line in lines {
                let focus = self.keyboard.handle(children.len(), cx);
                children.push(self.row(line, focus, look, cx));
            }
        }
        self.keyboard.follow(children.len(), &self.scroll, window, cx);

        let top = header(
            "Models",
            div()
                .flex()
                .items_center()
                .justify_between()
                .relative()
                .top(u(2.))
                .child(div().min_w_0().truncate().text_color(theme.text_3).font_features(even_digits()).child(disk))
                .child(
                    // Its text, not its invisible edge, lines up with the buttons below.
                    div().flex_none().mr(u(-11.)).child(
                        Button::new("show-in-finder")
                            .kind(ButtonKind::Quiet)
                            .label("Show in Finder")
                            .on_click(|_, _, cx| state::act(Command::ShowModelsInFinder, cx)),
                    ),
                ),
        );
        let scrolled = self.scroll.offset().y < px(-1.);
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(top.relative().child(
                // Only once something went under the header.
                div().absolute().left_0().right_0().bottom_0().h(px(1.)).when(scrolled, |el| el.bg(theme.line)),
            ))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .group("scroll")
                    .child(
                        div()
                            .id("models-list")
                            .size_full()
                            .flex()
                            .flex_col()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .children(children)
                            // So that the last row can stand clear of the fade.
                            .child(div().flex_none().h(u(24.))),
                    )
                    .child(bottom_fade(&self.scroll, theme.bg))
                    .child(Scrollbar::new("models-scrollbar", &self.scroll)),
            )
    }
}

// ------------------------------------------------------------------ shared with the first run page

/// A click handler that ignores the second click of a double click. The buttons of a row swap in place,
/// so that click would land on whatever came instead, for example Cancel where Download was.
pub fn once(f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    move |event, window, cx| {
        if event.click_count() < 2 {
            f(event, window, cx);
        }
    }
}

/// The buttons that get a model here. `kind` is the look of Download.
/// The first button always has the id "left" and the second "right". The keyboard focus belongs to the id,
/// so it stays in the slot while the buttons change.
pub fn slot(info: &'static ModelInfo, doing: Doing, kind: ButtonKind, cx: &App) -> Div {
    let theme = *cx.theme();
    let id = info.id;
    let send = |command: Command| once(move |_, _, cx| state::act(command.clone(), cx));
    let quiet = |text: &'static str| div().whitespace_nowrap().text_color(theme.text_3).child(text);
    let cancel = || Button::new("right").icon(Icon::Close).tip("Cancel", None).width(40.).on_click(send(Command::CancelDownload(id)));
    let slot = div().flex().flex_none().items_center().justify_end().gap(u(8.)).min_w(u(88.));
    match doing {
        Doing::Get => slot.child(Button::new("left").label("Download").kind(kind).width(88.).on_click(send(Command::Download(id)))),
        Doing::NoRoom => slot.child(switched_off("Download", &theme)),
        Doing::Loading => slot
            .child(Button::new("left").icon(Icon::Pause).tip("Pause", None).width(40.).on_click(send(Command::Pause(id))))
            .child(cancel()),
        Doing::Paused => slot
            .child(Button::new("left").icon(Icon::Resume).tip("Resume", None).width(40.).on_click(send(Command::Download(id))))
            .child(cancel()),
        Doing::Checking => slot.child(quiet("Checking")),
        Doing::Retry => slot.child(Button::new("left").label("Try again").width(88.).on_click(send(Command::Download(id)))),
        Doing::Here => slot.child(Button::new("left").label("Use").width(50.).on_click(send(Command::Use(id)))),
        Doing::Starting => slot.child(quiet("Getting ready")),
        Doing::InUse => slot.child(checked("In use", &theme)),
        Doing::Broken => slot.child(Button::new("left").label("Try again").on_click(send(Command::Use(id)))),
        Doing::Asking => slot,
    }
}

/// A blue check mark and what it stands for.
pub fn checked(text: &'static str, theme: &Theme) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(u(6.))
        .font_weight(MEDIUM)
        .text_color(theme.accent_text)
        .child(icon(Icon::Check, 16.).text_color(theme.accent_text))
        .child(text)
}

/// A button that cannot be pressed now. The sentence next to it says why.
pub fn switched_off(label: &'static str, theme: &Theme) -> impl IntoElement {
    div()
        .id("off")
        .role(Role::Button)
        .aria_label(format!("{label}, not available"))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .w(u(88.))
        .h(u(30.))
        .rounded(u(RADIUS))
        .bg(theme.fill_2)
        .font_weight(MEDIUM)
        .text_color(theme.text_3.opacity(0.6))
        .child(label)
}

/// The line under a row: a hairline, and on top of it the progress. The fill glides after the numbers.
pub fn progress_line(info: &ModelInfo, state: &ModelState, doing: Doing, hairline: bool, theme: &Theme) -> Div {
    let color = match doing {
        Doing::Retry | Doing::Broken => theme.red,
        Doing::Paused => theme.rest,
        _ => theme.accent,
    };
    let fraction = match state {
        ModelState::Absent => 0.,
        ModelState::Checking | ModelState::Ready => 1.,
        // A download that failed before its first byte still gets a red line, or nothing would show it.
        ModelState::Failed { done: 0, .. } => 1.,
        ModelState::Downloading { done, .. } | ModelState::Paused { done } | ModelState::Failed { done, .. } => {
            *done as f32 / info.bytes.max(1) as f32
        }
    };
    let shown = !matches!(state, ModelState::Ready | ModelState::Absent) || doing == Doing::Broken;
    let glide = |to: f32| SpringAnimation::new(SMOOTH).to(to).with_epsilon(0.0005);
    div()
        .relative()
        .size_full()
        .when(hairline, |el| el.child(div().absolute().left_0().right_0().bottom_0().h(px(1.)).bg(theme.line)))
        .child(
            div()
                .absolute()
                .inset_0()
                .child(
                    div()
                        .h(px(2.))
                        .rounded_full()
                        .bg(color)
                        .with_spring("length", glide(fraction), |el, at| el.w(relative(at.clamp(0., 1.)))),
                )
                .with_spring("shown", glide(if shown { 1. } else { 0. }), |el, at| el.opacity(at.clamp(0., 1.))),
        )
}

/// The first line of a row: what the model is like, how far its download is, or what went wrong.
pub fn sentence(info: &ModelInfo, state: &ModelState, wrong: Option<&SharedString>, theme: &Theme) -> Div {
    let percent = |done: u64| {
        let text = format!("{}%", (done as f64 / info.bytes.max(1) as f64 * 100.).min(100.) as u32);
        div().flex_none().mr(u(10.)).font_weight(FontWeight::SEMIBOLD).text_color(theme.text).child(text)
    };
    let line = div().text_color(theme.text_2).font_features(even_digits());
    // The parts that do not fit wrap to a second line, which is cut off: first the time left goes, then the speed.
    let parts = |first: Div, parts: Vec<String>| {
        let parts = parts.into_iter().map(|part| div().flex_none().whitespace_nowrap().child(part));
        first.flex().flex_wrap().h(u(20.)).overflow_hidden().children(parts)
    };
    match (state, wrong) {
        (ModelState::Failed { done, .. }, Some(why)) if *done > 0 => {
            line.flex().child(percent(*done)).child(div().min_w_0().child(why.clone()))
        }
        (_, Some(why)) => line.child(why.clone()),
        (ModelState::Downloading { done: 0, .. }, _) => line.child("Starting"),
        (ModelState::Downloading { done, speed }, _) => {
            let mut texts = vec![loaded(*done, info.bytes)];
            if *speed > 0 {
                texts.push(format!(",\u{a0}{}/s", size(*speed)));
                texts.push(format!(",\u{a0}{}", time_left(info.bytes.saturating_sub(*done), *speed)));
            }
            parts(line.child(percent(*done)), texts)
        }
        (ModelState::Paused { done }, _) => {
            parts(line.child(percent(*done)), vec![format!("Paused,\u{a0}"), loaded(*done, info.bytes)])
        }
        (ModelState::Checking, _) => line.child("Making sure the file is complete"),
        _ => line.child(info.about),
    }
}

/// How it writes, how good it is, and where it comes from.
fn facts(info: &'static ModelInfo, narrow: bool, theme: &Theme) -> Div {
    // Equal columns while there is room, so the facts of all rows line up.
    let cell = |id: &'static str| div().id(id).flex().items_center().flex_basis(u(82.)).flex_shrink(1.).pr(u(8.)).whitespace_nowrap();
    let speed = match info.live {
        true => cell("speed")
            .gap(u(6.))
            .font_weight(MEDIUM)
            .text_color(theme.text)
            .child(strokes(theme))
            .child("Live")
            .tooltip(tip("The words appear while you talk", None)),
        false => cell("speed")
            .child(format!("{:.1} s wait", info.wait))
            .tooltip(tip("From the end of a ten second dictation to the finished text", None)),
    };
    let right = cell("right")
        .child(format!("{:.0}% right", info.right))
        .tooltip(tip(format!("It gets {:.0} of 100 words right in our test", info.right), None));
    div()
        .flex()
        .text_color(theme.text_3)
        .font_features(even_digits())
        .child(speed)
        // Not every model has been measured.
        .child(if info.right > 0. { right } else { cell("right") })
        .child(page_link(info, !narrow, theme))
}

/// Opens the page of the model on Hugging Face.
pub fn page_link(info: &'static ModelInfo, arrow: bool, theme: &Theme) -> impl IntoElement {
    let text = theme.text;
    div()
        .id("page")
        .role(Role::Link)
        .aria_label(format!("{} on Hugging Face", info.name))
        .tab_index(0)
        .group("page")
        .flex()
        .flex_none()
        .items_center()
        .gap(u(2.))
        .rounded(u(4.))
        .whitespace_nowrap()
        .text_color(theme.text_3)
        .cursor_pointer()
        .hover(move |style| style.text_color(text))
        .focus_visible(focus_ring(theme))
        .child("Hugging Face")
        .when(arrow, |el| {
            el.child(icon(Icon::ArrowOut, 16.).text_color(theme.text_3).group_hover("page", move |style| style.text_color(text)))
        })
        .tooltip(tip(format!("huggingface.co/{}", info.repo), None))
        .on_click(once(move |_, _, cx| state::act(Command::OpenPage(info.id), cx)))
}

/// Three small strokes of a voice, the mark of a live model.
fn strokes(theme: &Theme) -> Div {
    let stroke = |top: f32, height: f32| div().flex_none().mt(u(top)).w(u(2.)).h(u(height)).rounded(u(1.)).bg(theme.text);
    div().flex().flex_none().items_start().gap(u(2.)).w(u(10.)).h(u(10.)).child(stroke(3., 4.)).child(stroke(0., 10.)).child(stroke(2., 6.))
}

/// While there is more below, the last line fades out instead of being cut off by the window.
pub fn bottom_fade(scroll: &ScrollHandle, color: Hsla) -> Div {
    let more = scroll.max_offset().y + scroll.offset().y > px(2.);
    let gradient = linear_gradient(180., linear_color_stop(color.opacity(0.), 0.), linear_color_stop(color, 1.));
    div().absolute().left_0().right_0().bottom_0().h(u(28.)).when(more, |el| el.bg(gradient))
}

/// Tab can reach something that is scrolled out of sight. This makes the page follow the keyboard.
/// Every child of the scrolling element gets one handle, by its place.
#[derive(Default)]
pub struct KeyboardFollow {
    handles: Vec<FocusHandle>,
    focused: Option<usize>,
}

impl KeyboardFollow {
    /// Give this to `track_focus` of the child at `ix`.
    pub fn handle(&mut self, ix: usize, cx: &App) -> FocusHandle {
        while self.handles.len() <= ix {
            self.handles.push(cx.focus_handle());
        }
        self.handles[ix].clone()
    }

    pub fn follow(&mut self, count: usize, scroll: &ScrollHandle, window: &Window, cx: &App) {
        let now = self.handles.iter().take(count).position(|handle| handle.contains_focused(window, cx));
        let before = std::mem::replace(&mut self.focused, now);
        if let Some(ix) = now
            && now != before
            && window.last_input_was_keyboard()
        {
            // The next one in the same direction, so that this one is clear of the fade at the edge.
            let up = before.is_some_and(|before| before > ix);
            scroll.scroll_to_item(if up { ix.saturating_sub(1) } else { ix + 1 });
        }
    }
}

/// Digits of equal width, so that numbers do not shake while they change.
pub fn even_digits() -> FontFeatures {
    static TNUM: std::sync::LazyLock<Arc<Vec<(String, u32)>>> = std::sync::LazyLock::new(|| Arc::new(vec![("tnum".into(), 1)]));
    FontFeatures(TNUM.clone())
}

/// "English", "25 languages".
pub fn languages(info: &ModelInfo) -> Option<String> {
    match info.languages {
        [] => None,
        ["en"] => Some("English".into()),
        [_] => Some("1 language".into()),
        many => Some(format!("{} languages", many.len())),
    }
}

/// Like `size`, but nobody needs the tenths of "214 GB".
fn space(bytes: u64) -> String {
    if bytes < 99_500_000_000 { size(bytes) } else { format!("{:.0} GB", bytes as f64 / 1e9) }
}

/// "212 of 486 MB", "0.8 of 1.9 GB".
fn loaded(done: u64, total: u64) -> String {
    if total as f64 / 1e6 < 999.5 {
        format!("{:.0} of {}", done as f64 / 1e6, size(total))
    } else {
        format!("{:.1} of {}", done as f64 / 1e9, size(total))
    }
}

/// "15 s left", "2 min left", "1.5 h left".
fn time_left(bytes: u64, speed: u64) -> String {
    let seconds = bytes as f64 / speed.max(1) as f64;
    if seconds < 59.5 {
        format!("{:.0} s left", seconds.max(1.))
    } else if seconds < 3570. {
        format!("{:.0} min left", seconds / 60.)
    } else {
        format!("{:.1} h left", seconds / 3600.)
    }
}

#[cfg(test)]
mod tests {
    use super::{loaded, time_left};

    #[test]
    fn a_download_is_told_in_plain_numbers() {
        assert_eq!(loaded(212_400_000, 486_300_000), "212 of 486 MB");
        assert_eq!(loaded(800_000_000, 1_900_000_000), "0.8 of 1.9 GB");
        assert_eq!(time_left(270_000_000, 18_000_000), "15 s left");
        assert_eq!(time_left(1, 18_000_000), "1 s left");
        assert_eq!(time_left(1_900_000_000, 10_000_000), "3 min left");
        assert_eq!(time_left(1_900_000_000, 100_000), "5.3 h left");
        // The speed is not known at the start.
        assert!(time_left(10, 0).ends_with("left"));
    }
}
