//! The talk box on Home: the sound as a wave over the full width, the words in one large line, and the
//! key cap. It is also the first run and the place for problems: the same line says what is missing,
//! with one blue button in the key's place.

use crate::{
    state::{self, Command, Permission, Phase, State},
    theme::{ActiveTheme, BOX_RADIUS, MEDIUM, Theme, u},
    widgets::{Button, ButtonKind, raised, tip},
};
use gpui::{
    BoxShadow, Context, Div, Hsla, IntoElement, Render, SharedString, Subscription, Task, Window, div, point, prelude::*, px,
};
use speakup_core::{ModelState, Trigger, catalog::CATALOG};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

/// The box's height at the default window size.
pub const HEIGHT: f32 = 264.;
/// The wave: how many strokes, how wide, how high the loudest.
const STROKES: usize = 84;
const STROKE: f32 = 4.;
const WAVE: f32 = 110.;
/// A new stroke comes in this often while dictating.
const TICK: Duration = Duration::from_millis(55);
/// The last words stay this long after a dictation.
const STAYS: Duration = Duration::from_secs(8);

pub struct TalkBox {
    /// The newest at the back, 0 to 1.
    levels: VecDeque<f32>,
    /// The words of the last dictation, and when it ended.
    last: Option<(SharedString, Instant)>,
    /// Draws the wave while dictating; takes the last words away after a while.
    ticking: Option<Task<()>>,
    _subs: [Subscription; 1],
}

impl TalkBox {
    pub fn new(_: &mut Window, cx: &mut Context<Self>) -> Self {
        let subs = [cx.observe(&state::state(cx), |this: &mut Self, state, cx| {
            let busy = state.read(cx).phase.is_busy();
            if busy && this.ticking.is_none() {
                this.last = None;
                this.ticking = Some(cx.spawn(async move |this, cx| {
                    loop {
                        cx.background_executor().timer(TICK).await;
                        let alive = this.update(cx, |this, cx| this.tick(cx)).unwrap_or(false);
                        if !alive {
                            break;
                        }
                    }
                }));
            }
            if busy {
                let state = state.read(cx);
                let words: SharedString = format!("{}{}", state.settled, state.guess).trim().to_string().into();
                if !words.is_empty() {
                    this.last = Some((words, Instant::now()));
                }
            }
            cx.notify();
        })];
        Self { levels: std::iter::repeat_n(0., STROKES).collect(), last: None, ticking: None, _subs: subs }
    }

    /// One step of the wave. Returns false when there is nothing left to move.
    fn tick(&mut self, cx: &mut Context<Self>) -> bool {
        let state = state::state(cx).read(cx);
        let busy = state.phase.is_busy();
        let level = if matches!(state.phase, Phase::Listening { .. }) { state.level.get() } else { 0. };
        self.levels.pop_front();
        self.levels.push_back(level);
        let moving = busy || self.levels.iter().any(|level| *level > 0.02);
        let stays = self.last.as_ref().is_some_and(|(_, at)| at.elapsed() < STAYS);
        if !moving && !stays {
            self.last = None;
            self.ticking = None;
        }
        cx.notify();
        moving || stays
    }

    /// 84 strokes over the full width; dots when silent.
    fn wave(&self, theme: &Theme) -> Div {
        let rest = theme.text.opacity(0.25);
        div().flex().items_center().justify_between().h(u(WAVE)).children(self.levels.iter().map(|level| {
            let loud = *level > 0.02;
            div()
                .w(u(STROKE))
                .h(u((level.min(1.) * WAVE).max(STROKE)))
                .rounded_full()
                .bg(if loud { theme.text } else { rest })
        }))
    }
}

/// What the line says, and the blue button that takes the key's place, if something is missing first.
enum Line {
    Rest(&'static str),
    Words { settled: SharedString, guess: SharedString, caret: bool },
    Todo { says: SharedString, step: Option<&'static str>, button: &'static str, command: Command },
    Getting(SharedString),
}

fn line(talk: &TalkBox, state: &State) -> Line {
    let recommended = CATALOG[0].id;
    if state.in_use().is_none() {
        let fetching = state.models.iter().find_map(|model| match model.state {
            ModelState::Downloading { done, .. } | ModelState::Paused { done } | ModelState::Waiting { done } => {
                Some(done.saturating_mul(100) / model.info.bytes.max(1))
            }
            ModelState::Checking => Some(100),
            _ => None,
        });
        return match fetching {
            Some(percent) => Line::Getting(format!("Getting it, {}%", percent.min(100)).into()),
            None => Line::Todo { says: "Get a model to start".into(), step: None, button: "Download", command: Command::Download(recommended) },
        };
    }
    match state.allowed.microphone {
        Permission::Granted => {}
        _ => return Line::Todo { says: "Allow the microphone".into(), step: None, button: "Allow", command: Command::AllowMicrophone },
    }
    match state.allowed.accessibility {
        Permission::Granted => {}
        Permission::Partial => {
            return Line::Todo {
                says: "Finish allowing typing".into(),
                step: Some("Click ⓘ next to SpeakUp and choose All Apps"),
                button: "Open",
                command: Command::AllowAccessibility,
            };
        }
        // Since macOS 27.3 asking adds nothing to the list it opens, so the one step to take goes along.
        Permission::Unasked | Permission::Denied => {
            return Line::Todo {
                says: "Allow typing".into(),
                step: Some("Under System & App Protection Override, click + and add SpeakUp"),
                button: "Allow",
                command: Command::AllowAccessibility,
            };
        }
    }
    if state.phase.is_busy() {
        return Line::Words { settled: state.settled.clone(), guess: state.guess.clone(), caret: true };
    }
    if let Some((words, at)) = &talk.last
        && at.elapsed() < STAYS
    {
        return Line::Words { settled: words.clone(), guess: SharedString::default(), caret: false };
    }
    Line::Rest(match state.settings.trigger {
        Trigger::Hold => "Hold and talk",
        Trigger::Press => "Press and talk",
    })
}

/// The newest part of a long text, cut at a word, so that the line keeps the newest two lines.
fn newest(text: &str, chars: usize) -> &str {
    let count = text.chars().count();
    if count <= chars {
        return text;
    }
    let start = text.char_indices().nth(count - chars).map_or(0, |(ix, _)| ix);
    let start = text[start..].find(' ').map_or(start, |space| start + space + 1);
    &text[start..]
}

/// The key cap, 44 square or wider for a long name. It goes down and turns blue while the real key is down.
fn cap(state: &State, theme: &Theme) -> Div {
    let down = matches!(state.phase, Phase::Opening | Phase::Listening { .. });
    let (top, bottom, edge, under): (Hsla, Hsla, Hsla, Hsla) = if theme.dark {
        (gpui::rgb(0x34343a).into(), gpui::rgb(0x2a2a2f).into(), gpui::white().opacity(0.11), gpui::rgb(0x0a0a0b).into())
    } else {
        (gpui::white(), gpui::rgb(0xf4f4f6).into(), gpui::black().opacity(0.12), gpui::black().opacity(0.14))
    };
    let base = div()
        .flex()
        .items_center()
        .justify_center()
        .min_w(u(44.))
        .h(u(44.))
        .px(u(12.))
        .rounded(u(12.))
        .border_1()
        .text_size(u(20.))
        .line_height(u(24.));
    if down {
        base.mt(u(2.)).bg(theme.accent_fill).border_color(gpui::white().opacity(0.14)).text_color(theme.on_accent)
    } else {
        base.mb(u(2.))
            .bg(gpui::linear_gradient(180., gpui::linear_color_stop(top, 0.), gpui::linear_color_stop(bottom, 1.)))
            .border_color(edge)
            .text_color(theme.text)
            .shadow(vec![BoxShadow { color: under, offset: point(px(0.), px(2.)), blur_radius: px(0.), spread_radius: px(0.), inset: false }])
    }
    .child(state.settings.shortcut.symbol())
}

impl Render for TalkBox {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = *cx.theme();
        let state = state::state(cx).read(cx);
        let big = div().max_w(u(640.)).text_size(u(26.)).line_height(u(34.)).font_weight(gpui::FontWeight(500.)).min_w_0();
        let (words, right): (Div, gpui::AnyElement) = match line(self, state) {
            Line::Rest(says) => (big.text_color(theme.text_2).child(says), self.key(state, &theme)),
            Line::Words { settled, guess, caret } => {
                let all = format!("{settled}{guess}");
                let shown = newest(&all, 90);
                // The newest part of the settled words, then the open ones in grey.
                let cut = all.len() - shown.len();
                let settled_shown = settled.get(cut.min(settled.len())..).unwrap_or_default().to_string();
                let guess_shown = shown[settled_shown.len().min(shown.len())..].to_string();
                let text = div()
                    .child(gpui::StyledText::new(format!("{settled_shown}{guess_shown}")).with_highlights([(
                        settled_shown.len()..settled_shown.len() + guess_shown.len(),
                        gpui::HighlightStyle { color: Some(theme.text_3), ..Default::default() },
                    )]));
                let bar = div().flex_none().w(px(2.)).h(u(28.)).mb(u(3.)).ml(u(2.)).bg(theme.accent);
                (big.flex().items_end().text_color(theme.text).child(text).when(caret, |el| el.child(bar)), self.key(state, &theme))
            }
            Line::Getting(says) => (big.text_color(theme.text).child(says), self.key(state, &theme)),
            Line::Todo { says, step, button, command } => (
                big.text_color(theme.text)
                    .child(says)
                    .children(step.map(|step| div().text_size(u(13.)).line_height(u(18.)).font_weight(gpui::FontWeight::NORMAL).text_color(theme.text_2).child(step))),
                Button::new("todo").kind(ButtonKind::Primary).label(button).on_click(move |_, _, cx| state::act(command.clone(), cx)).into_any_element(),
            ),
        };
        let (from, to): (Hsla, Hsla) =
            if theme.dark { (gpui::rgb(0x212125).into(), gpui::rgb(0x19191c).into()) } else { (gpui::white(), gpui::rgb(0xfafafb).into()) };
        div()
            .relative()
            .flex()
            .flex_col()
            .justify_between()
            .h(u(HEIGHT))
            .flex_none()
            .pt(u(28.))
            .pb(u(26.))
            .px(u(32.))
            .rounded(u(BOX_RADIUS))
            .border_1()
            .border_color(theme.surface_border)
            .shadow(raised(&theme))
            .bg(gpui::linear_gradient(180., gpui::linear_color_stop(from, 0.), gpui::linear_color_stop(to, 1.)))
            .child(self.wave(&theme))
            .child(div().flex().items_end().justify_between().gap(u(24.)).min_h(u(68.)).child(words).child(div().flex_none().child(right)))
    }
}

impl TalkBox {
    /// The cap. A click does nothing but say which key it is.
    fn key(&self, state: &State, theme: &Theme) -> gpui::AnyElement {
        let name: SharedString = state.settings.shortcut.label().into();
        div().id("key").font_weight(MEDIUM).child(cap(state, theme)).tooltip(tip(name, None)).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::newest;

    #[test]
    fn a_long_line_keeps_its_newest_words() {
        assert_eq!(newest("short", 90), "short");
        assert_eq!(newest("one two three four", 10), "four");
        assert_eq!(newest("one two three four", 11), "three four");
    }
}
