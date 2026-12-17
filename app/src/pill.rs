//! The pill: a small overlay at the bottom of the screen you work on, with your voice and your words.
//!
//! The window is made once, hidden, when the app starts. Showing it is then only a move and an
//! `orderFrontRegardless`, so it is there on the first frame after the key goes down. While it is
//! hidden macOS stops its display link and it costs nothing.

mod look;
mod wave;

use crate::{
    assets::icon,
    mac,
    state::{self, Phase},
    theme::MEDIUM,
};
use anyhow::{Context as _, Result};
use objc2::rc::Retained;
use objc2_app_kit::NSWindow;
use gpui::{
    AnyElement, App, AppContext as _, Bounds, BoxShadow, Context, Font, FontFeatures, Hsla, IntoElement, Render,
    SharedString, Subscription, Task, TextRun, Window, WindowBackgroundAppearance, WindowBounds, WindowHandle,
    WindowKind, WindowOptions, canvas, div, font, linear_color_stop, linear_gradient, point, prelude::*, px, rgb, rgba,
    size,
};
use look::{Look, Message};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use wave::Wave;

/// Wide enough for the longest pill plus its shadow.
pub const WINDOW: (f32, f32) = (580., 180.);
/// From the bottom of the pill to the Dock or the screen edge.
const GAP: f32 = 22.;
const PILL_HEIGHT: f32 = 52.;
const RADIUS: f32 = 16.;
const WIDEST: f32 = 480.;
/// How long the pill takes to leave.
const FADE: Duration = Duration::from_millis(170);
/// The window goes a little later, so its last picture is an empty one. The next time it is shown,
/// that picture can be there for a moment before the first new one.
const HIDE_AFTER: Duration = Duration::from_millis(260);
/// A microphone that opens faster than this never shows the flat dots.
const PATIENCE: Duration = Duration::from_millis(80);
/// The last sound runs out of the waveform before the pill says that it is still working.
const RUN_OUT: Duration = Duration::from_millis(260);

const SIDE: f32 = 16.;
const BETWEEN: f32 = 14.;
const DOT: f32 = 10.;
const ICON: f32 = 16.;
/// The room for the words. It does not follow them, so nothing jumps while they come in.
const WORDS: f32 = 320.;
const CARET: f32 = 2.;
/// SF Pro at the app's one size, for words and messages alike.
const TEXT: f32 = 15.;
/// The time is a quiet number beside the sound.
const CLOCK: f32 = 13.;
/// Room for the button's own padding, which reaches past the pill's side margin.
const BUTTON_OUT: f32 = 10.;
const BUTTON_HEIGHT: f32 = 28.;

fn white() -> Hsla {
    rgb(0xf9fafb).into()
}

const TOP: u32 = 0x222226;
const BOTTOM: u32 = 0x161619;

/// The colour of the pill at a height, 0 at the top and 1 at the bottom.
fn shade(height: f32) -> Hsla {
    let (top, bottom) = (rgb(TOP), rgb(BOTTOM));
    let mix = |from: f32, to: f32| from + (to - from) * height;
    gpui::Rgba { r: mix(top.r, bottom.r), g: mix(top.g, bottom.g), b: mix(top.b, bottom.b), a: 1. }.into()
}

fn system(weight: gpui::FontWeight) -> Font {
    let mut font = font(".SystemUIFont");
    font.weight = weight;
    // Digits of one width, so the time does not wobble.
    font.features = FontFeatures(Arc::new(vec![("tnum".into(), 1)]));
    font
}

fn text_width(text: &str, font: Font, text_size: f32, window: &Window) -> f32 {
    let run = TextRun {
        len: text.len(),
        font,
        color: white(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = window.text_system().shape_line(text.to_string().into(), px(text_size), &[run], None);
    f32::from(line.width()).ceil()
}

/// The button of a message, with its padding of 12 on both sides.
fn button_width(button: look::Button, window: &Window) -> f32 {
    24. + text_width(button.label(), system(MEDIUM), TEXT, window)
}

/// A value that moves to its goal like a spring without any bounce.
#[derive(Clone, Copy, Default)]
struct Spring {
    at: f32,
    speed: f32,
    goal: f32,
}

impl Spring {
    fn jump(&mut self, goal: f32) {
        *self = Self { at: goal, speed: 0., goal };
    }

    fn advance(&mut self, seconds: f32, response: f32) {
        // The exact answer for critical damping, so a late frame cannot make it shake.
        let pull = std::f32::consts::TAU / response;
        let off = self.at - self.goal;
        let push = self.speed + pull * off;
        let fade = (-pull * seconds).exp();
        self.at = self.goal + (off + push * seconds) * fade;
        self.speed = (self.speed - pull * push * seconds) * fade;
        if (self.at - self.goal).abs() < 0.1 && self.speed.abs() < 2. {
            self.jump(self.goal);
        }
    }

    fn moving(&self) -> bool {
        self.at != self.goal
    }
}

pub struct PillView {
    phase: Phase,
    /// When the phase last changed.
    since: Instant,
    look: Option<Look>,
    /// The look before, while it fades out under the new one.
    old: Option<Look>,
    /// 0 to 1, from the old look to the new one.
    swap: f32,
    /// 0 is hidden.
    shown: f32,
    leaving: bool,
    width: Spring,
    wave: Wave,
    /// How long the dictation took so far, or in the end.
    seconds: u64,
    words_width: f32,
    words_cut: usize,
    /// How far the words still have to slide to the left.
    slide: Spring,
    last_frame: Instant,
    wake: Option<Task<()>>,
    _subs: [Subscription; 1],
}

impl PillView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let now = Instant::now();
        Self {
            phase: Phase::Idle,
            since: now,
            look: None,
            old: None,
            swap: 1.,
            shown: 0.,
            leaving: false,
            width: Spring::default(),
            wave: Wave::default(),
            seconds: 0,
            words_width: 0.,
            words_cut: 0,
            slide: Spring::default(),
            last_frame: now,
            wake: None,
            _subs: [cx.observe(&state::state(cx), |this, state, cx| {
                let phase = state.read(cx).phase.clone();
                this.follow(phase, cx);
            })],
        }
    }

    fn follow(&mut self, phase: Phase, cx: &mut Context<Self>) {
        if phase == self.phase {
            // Other changes of the state matter only while there is something to see.
            if phase != Phase::Idle {
                cx.notify();
            }
            return;
        }
        self.since = Instant::now();
        if phase.is_busy() && !self.phase.is_busy() {
            self.wave = Wave::default();
            self.seconds = 0;
            self.words_width = 0.;
            self.slide.jump(0.);
        }
        self.wake = match phase {
            Phase::Opening => Some(self.wake_after(PATIENCE, cx)),
            Phase::Finishing => Some(self.wake_after(RUN_OUT, cx)),
            _ => None,
        };
        self.leaving = !look::shows(&phase);
        self.phase = phase;
        cx.notify();
    }

    fn wake_after(&self, wait: Duration, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            this.update(cx, |_, cx| cx.notify()).ok();
        })
    }

    fn gone(&mut self) {
        if self.leaving {
            self.look = None;
            self.old = None;
            self.shown = 0.;
            self.width.jump(0.);
        }
    }

    /// What should be seen now.
    fn wanted(&self, cx: &App) -> Option<Look> {
        let passed = self.since.elapsed();
        match &self.phase {
            _ if self.leaving => self.look.clone(), // It fades out as it is.
            Phase::Opening if self.look.is_none() && passed < PATIENCE => None,
            Phase::Opening => Some(Look::Ready),
            Phase::Listening { .. } => {
                // Words that land at the cursor are not repeated here: the sound and the time are enough.
                // Words that wait (no text field, typing off, another app in front) are shown as they come.
                let state = state::state(cx).read(cx);
                let words = !state.typing_live && !(state.settled.is_empty() && state.guess.is_empty());
                Some(Look::Listening { words })
            }
            Phase::Finishing if passed < RUN_OUT && matches!(self.look, Some(Look::Listening { .. })) => self.look.clone(),
            Phase::Finishing => Some(Look::Working),
            phase => look::message(phase).map(Look::Message),
        }
    }

    /// Moves everything to where it is now. Returns whether another frame is needed.
    fn advance(&mut self, window: &Window, cx: &App) -> bool {
        let still = cx.reduce_motion();
        let now = Instant::now();
        // After a pause the first step is one normal frame, not the whole pause.
        let seconds = match now.duration_since(self.last_frame).as_secs_f32() {
            passed if passed > 0.1 => 1. / 60.,
            passed => passed,
        };
        self.last_frame = now;

        let wanted = self.wanted(cx);
        if wanted != self.look {
            let changed_kind = !matches!(
                (&self.look, &wanted),
                (Some(Look::Message(a)), Some(Look::Message(b))) if a.text == b.text
            );
            self.old = self.look.take().filter(|_| changed_kind && self.shown > 0.);
            self.swap = if self.old.is_some() { 0. } else { 1. };
            self.look = wanted;
        }
        let Some(look) = self.look.clone() else { return false };

        self.shown = if self.leaving {
            (self.shown - seconds / (FADE.as_secs_f32() - 0.02)).max(0.)
        } else if self.shown == 0. {
            0.5 // There on the very first frame, and soft all the same.
        } else {
            (self.shown + seconds / 0.16).min(1.)
        };
        if self.leaving && self.shown == 0. {
            self.gone();
            return false;
        }

        if let Phase::Listening { since } = self.phase {
            self.seconds = since.elapsed().as_secs();
        }
        let level = if matches!(self.phase, Phase::Listening { .. }) { state::state(cx).read(cx).level.get() } else { 0. };
        self.wave.advance(seconds, level);

        self.width.goal = self.natural_width(&look, window);
        if self.width.at == 0. || still {
            self.width.jump(self.width.goal);
        }
        self.width.advance(seconds, 0.28);
        self.swap = (self.swap + seconds / 0.16).min(1.);
        if self.swap == 1. {
            self.old = None;
        }
        self.slide.advance(seconds, 0.3);

        let alive = matches!(look, Look::Listening { .. }) || (look == Look::Working && !still);
        self.leaving || self.shown < 1. || self.swap < 1. || self.width.moving() || self.slide.moving() || alive
    }

    /// Left and right edge of the message's button, in points from the middle of the window.
    pub fn button_span(&self, window: &Window) -> Option<(f32, f32)> {
        let Some(Look::Message(Message { button: Some(button), .. })) = &self.look else { return None };
        let right = self.width.at / 2. - SIDE + BUTTON_OUT;
        Some((right - button_width(*button, window), right))
    }

    /// Whether a point, from the middle of the window with y up, is on the button of the message.
    fn button_at(&self, (x, y): (f64, f64), window: &Window) -> bool {
        self.button_span(window).is_some_and(|(left, right)| {
            (left as f64..=right as f64).contains(&x) && y.abs() <= BUTTON_HEIGHT as f64 / 2.
        })
    }

    fn natural_width(&self, look: &Look, window: &Window) -> f32 {
        let inside = match look {
            // The microphone is opening: the same pill as for listening, so nothing moves when sound comes.
            Look::Ready | Look::Listening { .. } => {
                let words = *look == Look::Listening { words: true };
                let time = text_width(&look::clock(self.seconds), system(MEDIUM), CLOCK, window);
                DOT + BETWEEN + if words { WORDS } else { wave::WIDTH } + BETWEEN + time
            }
            Look::Working => {
                wave::dots_width(5) + BETWEEN + text_width("Finishing", system(gpui::FontWeight::NORMAL), TEXT, window)
            }
            Look::Message(message) => {
                let text = text_width(&message.text, system(gpui::FontWeight::NORMAL), TEXT, window);
                let button = message.button.map_or(0., |button| BETWEEN + button_width(button, window) - BUTTON_OUT);
                ICON + BETWEEN + text + button
            }
        };
        (inside + 2. * SIDE).min(WIDEST)
    }

    fn draw(&mut self, look: &Look, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let row = div().h_full().flex().items_center().gap(px(BETWEEN)).px(px(SIDE)).whitespace_nowrap();
        match look {
            Look::Ready | Look::Listening { .. } => {
                // Grey until the first real sound, and again while the last words are worked out.
                let listening = matches!(self.phase, Phase::Listening { .. });
                let dot: Hsla = if listening { rgb(0xff5f57).into() } else { rgba(0xffffff59).into() };
                let time: Hsla = if *look == Look::Ready { rgba(0xffffff73).into() } else { rgb(0xcfd3d6).into() };
                let middle = if *look == (Look::Listening { words: true }) {
                    self.words(window, cx)
                } else {
                    self.wave.draw(white(), cx.reduce_motion()).into_any_element()
                };
                row.child(div().flex_none().size(px(DOT)).rounded_full().bg(dot))
                    .child(middle)
                    .child(
                        div()
                            .flex_none()
                            .font(system(MEDIUM))
                            .text_size(px(CLOCK))
                            .text_color(time)
                            .child(look::clock(self.seconds)),
                    )
                    .into_any_element()
            }
            Look::Working => {
                let wave = (!cx.reduce_motion()).then(|| self.since.elapsed().as_secs_f32());
                row.child(wave::dots(5, wave, white())).child("Finishing").into_any_element()
            }
            Look::Message(message) => row.child(self.message(message)).into_any_element(),
        }
    }

    fn message(&self, message: &Message) -> impl IntoElement + use<> {
        let color: Hsla = if message.bad { rgb(0xff5f57).into() } else { white() };
        let button = message.button.map(|button| {
            div()
                .id("pill-button")
                .flex_none()
                .h(px(BUTTON_HEIGHT))
                .px(px(12.))
                .mr(px(-BUTTON_OUT))
                .flex()
                .items_center()
                .rounded_full()
                .bg(rgba(0xffffff1f))
                .hover(|el| el.bg(rgba(0xffffff33)))
                .active(|el| el.bg(rgba(0xffffff42)))
                .font(system(MEDIUM))
                .child(button.label())
                .on_click(move |_, _, cx| button.press(cx))
        });
        div()
            .flex()
            .items_center()
            .min_w_0()
            .gap(px(BETWEEN))
            .child(icon(message.icon, ICON).text_color(color))
            .child(div().min_w_0().truncate().child(message.text.clone()))
            .children(button)
    }

    /// The words, settled ones white and the guess grey. The end can always be seen: when there is no
    /// more room, the start slides out to the left under a soft edge.
    fn words(&mut self, window: &Window, cx: &App) -> AnyElement {
        let state = state::state(cx).read(cx);
        let (settled, guess) = (one_line(&state.settled), one_line(&state.guess));
        let (cut, settled) = look::tail(&settled);
        let text: SharedString = format!("{settled}{guess}").into();
        let run = |len, color| TextRun {
            len,
            font: system(gpui::FontWeight::NORMAL),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let runs: Vec<_> = [run(settled.len(), white()), run(guess.len(), rgb(0x9ba0a6).into())]
            .into_iter()
            .filter(|run| run.len > 0)
            .collect();
        let line = window.text_system().shape_line(text, px(TEXT), &runs, None);
        let width = f32::from(line.width());

        let room = WORDS - CARET - 3.;
        let hidden = |width: f32| (width - room).max(0.);
        if cut == self.words_cut {
            // New words push the old ones to the left instead of jumping there.
            self.slide.at += hidden(width) - hidden(self.words_width);
            if cx.reduce_motion() {
                self.slide.jump(0.);
            }
        }
        (self.words_width, self.words_cut) = (width, cut);
        let left = -hidden(width) + self.slide.at;
        let soft = ((-left) / 12.).clamp(0., 1.).max(if cut > 0 { 1. } else { 0. });

        div()
            .relative()
            .flex_none()
            .w(px(WORDS))
            .h(px(24.))
            .overflow_hidden()
            .child(
                canvas(|_, _, _| (), move |bounds, _, window, cx| {
                    let at = point(bounds.left() + px(left), bounds.top());
                    line.paint(at, px(24.), gpui::TextAlign::Left, None, window, cx).ok();
                    let caret = Bounds::new(point(at.x + px(width + 2.), bounds.top() + px(3.)), size(px(CARET), px(18.)));
                    window.paint_quad(gpui::fill(caret, rgb(0x7aaaff)).corner_radii(px(1.)));
                })
                .size_full(),
            )
            .children((0..6).map(|ix| {
                // In thin stripes, each in the colour the pill has at that height, so the edge has no box.
                let base = shade(((PILL_HEIGHT - 24.) / 2. + 4. * ix as f32 + 2.) / PILL_HEIGHT);
                div().absolute().left_0().top(px(4. * ix as f32)).h(px(4.)).w(px(36.)).opacity(soft).bg(linear_gradient(
                    90.,
                    linear_color_stop(base, 0.),
                    linear_color_stop(base.opacity(0.), 1.),
                ))
            }))
            .into_any_element()
    }
}

fn one_line(text: &str) -> String {
    text.replace(['\n', '\r'], " ")
}

/// The 1 px of light along the top edge, inside the pill.
fn highlight() -> BoxShadow {
    BoxShadow { inset: true, ..shadow(0xffffff14, 1., 0., 0.) }
}

fn shadow(color: u32, y: f32, blur: f32, spread: f32) -> BoxShadow {
    BoxShadow {
        color: rgba(color).into(),
        offset: point(px(0.), px(y)),
        blur_radius: px(blur),
        spread_radius: px(spread),
        inset: false,
    }
}

impl Render for PillView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.advance(window, cx) {
            window.request_animation_frame();
        }
        let stage = div().size_full().flex().items_center().justify_center();
        let Some(look) = self.look.clone() else { return stage };
        // The new content comes in while the old one leaves, both in the middle of the same pill.
        let old = self.old.clone().map(|old| (old, (1. - self.swap * 2.).max(0.)));
        let swap = if self.old.is_some() { ((self.swap - 0.3) / 0.7).max(0.) } else { 1. };
        let layers: Vec<_> = old
            .into_iter()
            .chain([(look, swap)])
            .map(|(look, strength)| {
                let width = self.natural_width(&look, window);
                div()
                    .absolute()
                    .top_0()
                    .left(px((self.width.at - width) / 2.))
                    .w(px(width))
                    .h(px(PILL_HEIGHT))
                    .opacity(strength)
                    .child(self.draw(&look, window, cx))
            })
            .collect();
        stage.child(
            div()
                .relative()
                .w(px(self.width.at))
                .h(px(PILL_HEIGHT))
                .rounded(px(RADIUS))
                .bg(linear_gradient(180., linear_color_stop(rgb(TOP), 0.), linear_color_stop(rgb(BOTTOM), 1.)))
                // A dark line outside for white pages, a light one inside for dark windows, and the light
                // that catches the top edge.
                .shadow(vec![shadow(0x00000099, 0., 0., 1.), shadow(0x000000aa, 16., 40., 0.), highlight()])
                .opacity(self.shown)
                .font(system(gpui::FontWeight::NORMAL))
                .text_size(px(TEXT))
                .line_height(px(20.))
                .text_color(white())
                .child(div().absolute().inset_0().rounded(px(RADIUS)).overflow_hidden().children(layers))
                .child(
                    div().absolute().inset_0().rounded(px(RADIUS)).border_1().border_color(rgba(0xffffff24)),
                ),
        )
    }
}

/// The window around the view.
///
/// AppKit reports a change of style, frame or order to GPUI at once, and GPUI needs the App for that.
/// Inside `update` the App is already borrowed, so GPUI would log "RefCell already borrowed" and drop
/// the event. That is why every such call on `native` runs from a task of its own, after the borrow ends.
pub struct Pill {
    window: WindowHandle<PillView>,
    native: Retained<NSWindow>,
    shown: bool,
    hiding: Option<Task<()>>,
    /// Lets clicks through beside the pill while it has a button.
    pointer: Option<Task<()>>,
}

impl Pill {
    /// Makes the hidden window.
    pub fn create(cx: &mut App) -> Task<Result<Pill>> {
        cx.set_reduce_motion(mac::reduce_motion());
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(point(px(0.), px(0.)), size(px(WINDOW.0), px(WINDOW.1))))),
            titlebar: None,
            focus: false,
            show: false,
            kind: WindowKind::PopUp,
            is_movable: false,
            is_resizable: false,
            is_minimizable: false,
            window_background: WindowBackgroundAppearance::Transparent,
            // GPUI slows inactive windows to 30 fps, and this window is never active. Without a limit it
            // follows the display, so 120 fps on ProMotion.
            inactive_frame_interval: None,
            ..Default::default()
        };
        let opening = cx.open_window(options, |_, cx| cx.new(PillView::new));
        cx.spawn(async move |cx| {
            let window = opening.await?;
            let native = cx.update(|cx| window.update(cx, |_, window, _| mac::ns_window(window)))?;
            let native = native.context("the pill has no NSWindow")?;
            mac::make_overlay(&native);
            Ok(Pill { window, native, shown: false, hiding: None, pointer: None })
        })
    }

    /// Shows or hides the window so that it fits what is going on.
    pub fn follow(&mut self, phase: &Phase, cx: &mut App) -> Result<()> {
        let button = look::message(phase).is_some_and(|message| message.button.is_some());
        if button != self.pointer.is_some() {
            self.pointer = button.then(|| self.watch_pointer(cx));
            if !button {
                mac::let_clicks_through(&self.native, true);
            }
        }
        let wanted = look::shows(phase);
        if wanted == self.shown {
            return Ok(());
        }
        self.shown = wanted;
        if wanted {
            self.show(cx);
        } else {
            self.hide(cx);
        }
        Ok(())
    }

    /// The window is larger than the pill. A window that takes clicks takes them everywhere, so it does
    /// so only while the pointer is over the button: a click anywhere else goes to what is below.
    fn watch_pointer(&self, cx: &mut App) -> Task<()> {
        let (pill, native) = (self.window, self.native.clone());
        cx.spawn(async move |cx| {
            loop {
                let pointer = mac::pointer_from_middle(&native);
                let Ok(over) = cx.update(|cx| pill.update(cx, |view, window, _| view.button_at(pointer, window))) else {
                    return;
                };
                mac::let_clicks_through(&native, !over);
                cx.background_executor().timer(Duration::from_millis(30)).await;
            }
        })
    }

    fn show(&mut self, cx: &mut App) {
        self.hiding = None; // Cancels an `orderOut` that is still waiting.
        cx.set_reduce_motion(mac::reduce_motion());
        let native = self.native.clone();
        // A task, so the move and the order happen after the App is free again (see `Pill`). It runs
        // on the next turn of the main thread, well before the next frame.
        cx.spawn(async move |_| {
            if let Some(screen) = mac::active_screen() {
                let gap = (GAP - (WINDOW.1 - PILL_HEIGHT) / 2.) as f64;
                mac::place_bottom_center(&native, &screen, WINDOW.0 as f64, WINDOW.1 as f64, gap);
            }
            mac::show_without_focus(&native);
        })
        .detach();
    }

    fn hide(&mut self, cx: &mut App) {
        let (window, native) = (self.window, self.native.clone());
        self.hiding = Some(cx.spawn(async move |cx| {
            cx.background_executor().timer(HIDE_AFTER).await;
            // Also when no frame came to finish the fade, for example on a locked screen.
            cx.update(|cx| window.update(cx, |view, _, _| view.gone()).ok());
            mac::hide(&native);
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::Spring;

    #[test]
    fn the_spring_arrives_without_bouncing() {
        for frame in [1. / 120., 1. / 60., 1. / 20., 0.5] {
            let mut spring = Spring { at: 100., speed: 0., goal: 240. };
            let mut passed = 0.;
            while spring.moving() {
                let before = spring.at;
                spring.advance(frame, 0.28);
                assert!(spring.at >= before && spring.at <= 240.);
                passed += frame;
                assert!(passed < 1.5);
            }
        }
    }
}
