//! The first run: pick a model, allow two things, talk.
//!
//! The upper part on the right keeps its height through all of this: the list, the download that starts
//! under it, and the field to try it once the model listens. So nothing jumps.

use crate::{
    assets::{Icon, icon},
    pages::{
        label,
        models::{Doing, KeyboardFollow, bottom_fade, checked, even_digits, languages, once, page_link, progress_line, sentence, slot, switched_off},
        size,
    },
    state::{self, Command, Engine, Model, Outcome, Permission, Phase, Problem, State},
    theme::{ActiveTheme, BASE_REM, PAGE_LEFT, PAGE_RIGHT, RADIUS, SERIF, Theme, u},
    widgets::{Button, ButtonKind, Scrollbar, focus_ring},
    window::shortcut_line,
};
use gpui::{
    App, Context, Div, FontWeight, IntoElement, Render, Role, ScrollHandle, SharedString, Subscription,
    Task, Toggled, Window, div, prelude::*, px,
};
use speakup_core::{ModelInfo, ModelState, Trigger, catalog::Kind};
use std::time::Duration;

/// Rows of the list at first. With more models than this the last row opens the rest.
const ROWS: usize = 5;
const ROW: f32 = 32.;

pub struct WelcomePage {
    scroll: ScrollHandle,
    words_scroll: ScrollHandle,
    keyboard: KeyboardFollow,
    picked: Option<&'static str>,
    all: bool,
    /// Back to the list although a model is ready.
    choosing: bool,
    /// Allow was pressed for typing, so the steps in System Settings are shown.
    asked_typing: bool,
    /// The words of the last try. The state forgets them when the dictation is over.
    settled: SharedString,
    guess: SharedString,
    /// Counts up slowly for the breathing line.
    breath: u32,
    breathing: Option<Task<()>>,
    _subs: [Subscription; 2],
}

impl WelcomePage {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            scroll: ScrollHandle::new(),
            words_scroll: ScrollHandle::new(),
            keyboard: KeyboardFollow::default(),
            picked: None,
            all: false,
            choosing: false,
            asked_typing: false,
            settled: SharedString::default(),
            guess: SharedString::default(),
            breath: 0,
            breathing: None,
            _subs: [
                cx.observe(&state::state(cx), |this, state, cx| {
                    let state = state.read(cx);
                    if state.phase.is_busy() || !state.settled.is_empty() {
                        if this.settled != state.settled || this.guess != state.guess {
                            this.words_scroll.scroll_to_bottom();
                        }
                        this.settled = state.settled.clone();
                        this.guess = state.guess.clone();
                    }
                    cx.notify();
                }),
                // The line rests while the window is in the background.
                cx.observe_window_activation(window, |_, _, cx| cx.notify()),
            ],
        }
    }

    /// Asks for the next picture of the breathing line: 30 a second, and only while somebody can see it.
    fn breathe(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.breathing.is_some() || cx.reduce_motion() || !window.is_window_active() {
            return;
        }
        self.breathing = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(33)).await;
            this.update(cx, |this, cx| {
                this.breathing = None;
                this.breath = this.breath.wrapping_add(1);
                cx.notify();
            })
            .ok();
        }));
    }

    fn hello(&self, cx: &App) -> impl IntoElement {
        let theme = *cx.theme();
        let state = state::state(cx).read(cx);
        let level = matches!(state.phase, Phase::Listening { .. }).then(|| state.level.get());
        div()
            .flex()
            .flex_col()
            .flex_none()
            .w(u(300.))
            .h_full()
            .bg(theme.welcome)
            .border_r_1()
            .border_color(theme.sidebar_line)
            .pt(px(56.))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .justify_center()
                    .pl(u(28.))
                    .pr(u(20.))
                    .pb(u(14.))
                    .child(voice(self.breath, level, &theme))
                    .child(
                        div()
                            .mt(u(28.))
                            .mb(u(10.))
                            .text_size(u(30.))
                            .line_height(u(36.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .whitespace_nowrap()
                            .child("Talk, and it types."),
                    )
                    .child(
                        div()
                            .text_size(u(15.))
                            .line_height(u(22.))
                            .text_color(theme.text_2)
                            .child("Hold a key, say it, let go.")
                            .child(div().child("Nothing you say leaves this Mac.")),
                    ),
            )
            .child(div().flex_none().px(u(8.)).child(shortcut_line(cx)))
    }

    // --------------------------------------------------------------------------- pick a model

    fn picker(&self, models: &[Seen], narrow: bool, cx: &mut Context<Self>) -> Vec<Div> {
        let theme = *cx.theme();
        let Some(picked) = models.iter().find(|m| Some(m.info.id) == self.picked).or(models.first()) else {
            return Vec::new();
        };
        let fold = !self.all && models.len() > ROWS;
        let shown = if fold { ROWS - 1 } else { models.len() };
        // One filled button on the page: the next thing to do.
        let kind = if models.iter().any(|m| m.state != ModelState::Absent) { ButtonKind::Plain } else { ButtonKind::Primary };
        let link = div().mr(u(-4.)).child(page_link(picked.info, true, &theme));
        let mut steps = vec![title("Pick a speech model", link).mb(u(10.))];
        for model in &models[..shown] {
            steps.push(div().mx(u(-10.)).child(self.option(model, model.info.id == picked.info.id, narrow, cx)));
        }
        if fold {
            let name = format!("All {} models", models.len());
            let all = line_button("all", name.clone(), &theme)
                .text_color(theme.text_2)
                .child(div().w(u(28.)).flex_none().child(icon(Icon::UpDown, 16.).text_color(theme.text_3)))
                .child(name)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.all = true;
                    cx.notify();
                }));
            steps.push(div().mx(u(-10.)).child(all));
        }
        let said = sentence(picked.info, &picked.state, picked.wrong.as_ref(), &theme);
        steps.push(
            div()
                .child(
                    div()
                        .mt(u(7.))
                        .min_h(u(40.))
                        .flex()
                        .items_center()
                        .gap(u(8.))
                        .pl(u(28.))
                        .child(div().flex_1().min_w_0().child(said))
                        .child(slot(picked.info, picked.doing, kind, cx)),
                )
                .child(div().mt(u(16.)).h(px(2.)).child(progress_line(picked.info, &picked.state, picked.doing, true, &theme))),
        );
        steps
    }

    fn option(&self, model: &Seen, on: bool, narrow: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = *cx.theme();
        let info = model.info;
        let about = match (languages(info), info.live) {
            (Some(languages), true) => format!("{languages}, live"),
            (Some(languages), false) => languages,
            (None, true) => "Live".into(),
            (None, false) => String::new(),
        };
        // The size, until there is something more useful to say.
        let end = div().flex_none().ml(u(8.)).font_features(even_digits());
        let end = match &model.state {
            ModelState::Downloading { done, .. } => end.child(format!("{}%", done * 100 / info.bytes.max(1))),
            ModelState::Ready => end.child(icon(Icon::Check, 16.).text_color(theme.accent_text)),
            _ => end.child(size(info.bytes)),
        };
        line_button(info.id, format!("{}, {about}, {}", info.name, size(info.bytes)), &theme)
            .role(Role::RadioButton)
            .aria_toggled(if on { Toggled::True } else { Toggled::False })
            .text_color(if on { theme.text } else { theme.text_2 })
            .when(on, |el| el.bg(theme.fill_2))
            .child(div().w(u(28.)).flex_none().child(radio(on, &theme)))
            .child(label(info.name).w(u(if narrow { 160. } else { 170. })).mr(u(8.)).flex_none().truncate())
            .child(div().flex_1().min_w_0().truncate().text_color(if on { theme.text_2 } else { theme.text_3 }).child(about))
            .child(end.text_color(if on { theme.text_2 } else { theme.text_3 }))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.picked = Some(info.id);
                cx.notify();
            }))
    }

    // --------------------------------------------------------------------------------- try it

    fn try_it(&self, cx: &mut Context<Self>) -> Div {
        let theme = *cx.theme();
        let entity = state::state(cx);
        let state = entity.read(cx);
        let busy = state.phase.is_busy();
        let empty = self.settled.is_empty() && self.guess.is_empty();
        let hint = self.hint(state);
        let button = match (&state.engine, state.settings.model.clone()) {
            (Engine::Loading, _) if !busy => switched_off("Talk", &theme).into_any_element(),
            (Engine::Failed(_), Some(_)) => {
                let id = state.in_use().map(|m| m.info.id);
                Button::new("talk")
                    .label("Try again")
                    .width(88.)
                    .on_click(once(move |_, _, cx| {
                        if let Some(id) = id {
                            state::act(Command::Use(id), cx);
                        }
                    }))
                    .into_any_element()
            }
            _ => Button::new("talk")
                .label(if busy { "Stop" } else { "Talk" })
                .icon(Icon::Mic)
                .width(88.)
                .on_click(|_, _, cx| crate::app::toggle(cx))
                .into_any_element(),
        };
        let words = div()
            .id("words")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.words_scroll)
            .px(u(14.))
            .py(u(12.))
            .map(|el| match empty {
                true => el.text_color(theme.text_3).child(if busy { "" } else { "Your words appear here." }),
                false => el.font_family(SERIF).text_size(u(17.)).line_height(u(26.)).child(words(&self.settled, &self.guess, &theme)),
            });
        div()
            .child(title(
                "Try it",
                div().mr(u(-11.)).child(Button::new("other-models").kind(ButtonKind::Quiet).label("Other models").on_click(
                    cx.listener(|this, _, _, cx| {
                        this.choosing = true;
                        cx.notify();
                    }),
                )),
            ))
            .child(
                div()
                    .mt(u(10.))
                    .h(u(ROW * ROWS as f32))
                    .rounded(u(RADIUS))
                    .border_1()
                    .border_color(if busy { theme.accent } else { theme.line })
                    .bg(theme.fill_2)
                    .overflow_hidden()
                    .child(words),
            )
            .child(
                div()
                    .mt(u(7.))
                    .min_h(u(40.))
                    .flex()
                    .items_center()
                    .gap(u(8.))
                    .child(div().flex_1().min_w_0().text_color(theme.text_2).child(hint))
                    .child(button),
            )
            .child(div().mt(u(17.)).h(px(1.)).bg(theme.line))
    }

    /// What to do now, or how it went.
    fn hint(&self, state: &State) -> SharedString {
        let tried = !self.settled.is_empty();
        let typing = state.allowed.accessibility == Permission::Granted;
        match &state.phase {
            Phase::Opening | Phase::Listening { .. } => "Listening".into(),
            Phase::Finishing => "Writing the last words".into(),
            Phase::Done(Outcome::Nothing) => "Nothing was heard. Try it again, a little louder.".into(),
            Phase::Problem(problem) => match problem {
                Problem::NoMicrophone => "No microphone is connected.".into(),
                Problem::MicrophoneNotAllowed => "The microphone is not allowed yet.".into(),
                Problem::NoModel => "The model is not ready yet.".into(),
                Problem::Password => "A password field has the keyboard, so nothing is written.".into(),
                Problem::AccessibilityNotAllowed => "Press Talk to try it here.".into(),
                Problem::Other(why) => why.clone().into(),
            },
            Phase::Idle | Phase::Done(_) => match &state.engine {
                Engine::Loading => "Getting the model ready. This takes a few seconds.".into(),
                Engine::Failed(why) => why.clone().into(),
                _ if tried && typing => "It works, and in every other app too.".into(),
                _ if tried => "It works. Allow typing, and it works in every app.".into(),
                // Without that permission macOS does not tell us about the shortcut.
                _ if !typing => "Press Talk and say something.".into(),
                _ => {
                    let verb = if state.settings.trigger == Trigger::Hold { "Hold" } else { "Press" };
                    format!("{verb} {} and say something.", state.settings.shortcut.label()).into()
                }
            },
        }
    }

    // ---------------------------------------------------------------------------- permissions

    fn permissions(&self, cx: &mut Context<Self>) -> [Div; 2] {
        let theme = *cx.theme();
        let allowed = state::state(cx).read(cx).allowed;
        let microphone = permission(
            Icon::Mic,
            "Microphone",
            if allowed.microphone == Permission::Denied { "It is turned off" } else { "To hear you" },
            allowed.microphone,
            None,
            Button::new("allow-microphone")
                .label(if allowed.microphone == Permission::Denied { "Open Settings" } else { "Allow" })
                .on_click(once(|_, _, cx| state::act(Command::AllowMicrophone, cx))),
            &theme,
        );
        let typing = permission(
            Icon::Type,
            "Typing",
            "To write for you",
            allowed.accessibility,
            match allowed.accessibility {
                Permission::Granted => Some("Your words land wherever the cursor is."),
                Permission::Partial => {
                    Some("Almost. SpeakUp may only use some apps. Click the i next to it and allow the entire Mac and all apps.")
                }
                _ if self.asked_typing => {
                    Some("Under System & App Protection Override, add SpeakUp and choose Override System Protections.")
                }
                _ => Some("macOS warns that SpeakUp can control your Mac. It says this about every app that types for you."),
            },
            Button::new("allow-typing")
                .label(if self.asked_typing || allowed.accessibility == Permission::Partial { "Open Settings" } else { "Allow" })
                .on_click(once(cx.listener(|this, _, _, cx| {
                    this.asked_typing = true;
                    state::act(Command::AllowAccessibility, cx);
                    cx.notify();
                }))),
            &theme,
        );
        [microphone.mt(u(8.)), typing]
    }

    fn footer(&self, models: &[Seen], cx: &App) -> impl IntoElement {
        let theme = *cx.theme();
        let state = state::state(cx).read(cx);
        let started = models.iter().any(|m| m.state != ModelState::Absent);
        let loading = models.iter().any(|m| matches!(m.state, ModelState::Downloading { .. } | ModelState::Checking));
        let note = match (started, loading) {
            (false, _) => "",
            (true, true) => "The download goes on.",
            (true, false) if !state.allowed.everything() => "You can allow the rest later.",
            _ => "",
        };
        let kind = if state.can_talk() { ButtonKind::Primary } else { ButtonKind::Plain };
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_end()
            .gap(u(14.))
            .h(u(56.))
            .pl(u(PAGE_LEFT))
            .pr(u(PAGE_RIGHT))
            .child(div().min_w_0().truncate().text_color(theme.text_3).child(note))
            .child(match started {
                true => Button::new("continue")
                    .label("Continue")
                    .kind(kind)
                    .width(88.)
                    .on_click(|_, _, cx| state::change(cx, |settings| settings.welcomed = true))
                    .into_any_element(),
                false => switched_off("Continue", &theme).into_any_element(),
            })
    }
}

/// What this page shows of a model.
struct Seen {
    info: &'static ModelInfo,
    state: ModelState,
    doing: Doing,
    wrong: Option<SharedString>,
}

impl Seen {
    fn new(model: &Model, state: &State) -> Self {
        let doing = Doing::of(model.info, &model.state, state, false);
        Self { info: model.info, state: model.state.clone(), doing, wrong: doing.wrong(model.info, &model.state, state) }
    }
}

impl Render for WelcomePage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.breathe(window, cx);
        let theme = *cx.theme();
        let entity = state::state(cx);
        let state = entity.read(cx);
        let models: Vec<Seen> =
            state.models.iter().filter(|m| m.info.kind == Kind::Speech).map(|m| Seen::new(m, state)).collect();
        // A download from an earlier start is what people want to go on with.
        let picked = self.picked.or_else(|| models.iter().find(|m| m.state != ModelState::Absent).map(|m| m.info.id));
        self.picked = picked.or_else(|| models.first().map(|m| m.info.id));
        let ready = state.in_use().is_some() && state.allowed.microphone == Permission::Granted;
        let width = window.viewport_size().width / window.rem_size() * BASE_REM;
        // With a large zoom the welcome leaves, or the steps would have no room.
        let (alone, narrow) = (width < 660., width < 760.);
        let mut steps = if ready && !self.choosing { vec![self.try_it(cx)] } else { self.picker(&models, narrow, cx) };
        steps.extend(self.permissions(cx));
        self.keyboard.follow(steps.len(), &self.scroll, window, cx);
        let last = steps.len() - 1;
        // Free space goes above the first and below the last, so short content stands in the middle.
        let steps: Vec<Div> = steps
            .into_iter()
            .enumerate()
            .map(|(ix, step)| {
                div()
                    .track_focus(&self.keyboard.handle(ix, cx))
                    .flex_none()
                    .pl(u(PAGE_LEFT))
                    .pr(u(PAGE_RIGHT))
                    .when(ix == 0, |el| el.mt_auto().pt(u(18.)))
                    .when(ix == last, |el| el.mb_auto())
                    .child(step)
            })
            .collect();
        div().size_full().flex().when(!alone, |el| el.child(self.hello(cx))).child(
            div()
                .flex_1()
                .min_w_0()
                .h_full()
                .bg(theme.bg)
                .flex()
                .flex_col()
                // Clear of the window buttons.
                .when(alone, |el| el.pt(px(44.)))
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .relative()
                        .group("scroll")
                        .child(
                            div()
                                .id("steps")
                                .size_full()
                                .flex()
                                .flex_col()
                                .overflow_y_scroll()
                                .track_scroll(&self.scroll)
                                .children(steps),
                        )
                        .child(bottom_fade(&self.scroll, theme.bg))
                        .child(Scrollbar::new("steps-scrollbar", &self.scroll)),
                )
                .child(self.footer(&models, cx)),
        )
    }
}

// ----------------------------------------------------------------------------------- small pieces

fn title(text: &'static str, end: impl IntoElement) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .h(u(20.))
        .child(div().text_size(u(15.)).font_weight(FontWeight::SEMIBOLD).child(text))
        .child(end)
}

/// A row of the list that can be pressed.
fn line_button(id: &'static str, name: impl Into<SharedString>, theme: &Theme) -> gpui::Stateful<Div> {
    let hover = theme.fill_2.opacity(0.6);
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(name)
        .tab_index(0)
        .flex()
        .flex_none()
        .items_center()
        .h(u(ROW))
        .px(u(10.))
        .rounded(u(10.))
        .cursor_pointer()
        .hover(move |style| style.bg(hover))
        .focus_visible(focus_ring(theme))
}

fn radio(on: bool, theme: &Theme) -> Div {
    let circle = div().size(u(16.)).rounded_full();
    if on {
        let dot = div().size(u(6.)).rounded_full().bg(theme.on_accent);
        circle.bg(theme.accent_fill).flex().items_center().justify_center().child(dot)
    } else {
        circle.border(px(1.5)).border_color(theme.rest)
    }
}

/// One permission: a button until it is there, then a check mark in the same place.
fn permission(
    sign: Icon,
    name: &'static str,
    why: &'static str,
    has: Permission,
    note: Option<&'static str>,
    allow: Button,
    theme: &Theme,
) -> Div {
    div()
        .child(
            div()
                .h(u(44.))
                .flex()
                .items_center()
                .child(div().w(u(28.)).flex_none().child(icon(sign, 16.).text_color(theme.text_2)))
                .child(label(name).w(u(100.)).flex_none())
                .child(div().flex_1().min_w_0().truncate().text_color(theme.text_3).child(why))
                .child(if has == Permission::Granted { checked("Allowed", theme).into_any_element() } else { allow.into_any_element() }),
        )
        .children(note.map(|note| div().pl(u(28.)).pb(u(6.)).min_h(u(46.)).text_color(theme.text_3).child(note)))
}

/// What was said, with the part that may still change in grey.
fn words(settled: &str, guess: &str, theme: &Theme) -> gpui::StyledText {
    let space = if settled.is_empty() || guess.is_empty() || settled.ends_with(' ') || guess.starts_with(' ') { "" } else { " " };
    let grey = gpui::HighlightStyle { color: Some(theme.text_3), ..Default::default() };
    let text = format!("{settled}{space}{guess}");
    let start = text.len() - guess.len();
    let range = start..text.len();
    gpui::StyledText::new(text).with_highlights((!guess.is_empty()).then_some((range, grey)))
}

/// The word "hello" as small upright strokes: heights in design pixels.
const HELLO: [f32; 35] = [
    4., 4., 4., 4., 4., 4., 4., 4., 4., 4., 6., 10., 18., 22., 16., 10., 14., 24., 30., 28., 24., 20., 16., 10., 6., 4., 4.,
    4., 4., 4., 4., 4., 4., 4., 4.,
];

/// Breathes slowly, and follows the voice while somebody tries it.
fn voice(breath: u32, level: Option<f32>, theme: &Theme) -> Div {
    let seconds = breath as f32 / 30.;
    div().flex().items_center().h(u(30.)).gap(u(4.)).children(HELLO.iter().enumerate().map(|(ix, height)| {
        let from_middle = (ix as f32 - 17.) / 17.;
        let swell = match level {
            Some(level) => (0.25 + level * 0.95 * (0.75 + 0.25 * (seconds * 9. + ix as f32 * 1.7).sin())).min(1.),
            // One breath in five seconds, running from the middle to both ends.
            None => 0.84 + 0.16 * (seconds * 1.26 - from_middle.abs() * 2.4).cos(),
        };
        div()
            .flex_none()
            .w(u(3.))
            .h(u((height * swell).max(4.)))
            .rounded(u(1.5))
            .bg(theme.text_2.opacity(1. - 0.57 * from_middle * from_middle))
    }))
}
