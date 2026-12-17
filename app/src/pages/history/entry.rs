//! One thing that was said: when and where in the margin, the words next to it, and what can be done with it.

use super::{HistoryPage, when};
use crate::{
    assets::{Icon, icon},
    state,
    theme::{ActiveTheme, AXIS_GAP, MARGIN_WIDTH, MEDIUM, SERIF, u},
};
use gpui::{
    Animation, AnimationExt as _, AnyElement, App, Context, FontFeatures, HighlightStyle, Hsla, IntoElement, Role,
    SharedString, StrikethroughStyle, StyledText, Window, canvas, div, ease_out_quint, fill, point, prelude::*, px, size,
};
use speakup_core::Entry;
use std::{ops::Range, sync::Arc, time::Duration};

/// How strong the rows are that would go.
pub const GONE: f32 = 0.38;

/// There is something to show under "What was heard".
pub fn heard_differs(entry: &Entry) -> bool {
    !entry.heard.trim().is_empty() && entry.heard.trim() != entry.text.trim()
}

impl HistoryPage {
    pub(super) fn entry(&mut self, at: usize, id: u64, _: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = *cx.theme();
        let state = state::state(cx);
        let Some(entry) = state.read(cx).history.get(at).filter(|entry| entry.id == id) else {
            return div().into_any_element();
        };
        let time = self.days.get(at).map(|local| local.clock(self.twelve_hours)).unwrap_or_default();
        let gone = self.cut().is_some_and(|cut| at >= cut);
        let lit = !self.pointing && self.selected == Some(id);
        let pointing = self.pointing;
        let has_heard = heard_differs(entry);
        let heard = has_heard && self.heard.contains(&id);
        let copied = self.copied.as_ref().is_some_and(|(copied, _)| *copied == id);
        let words = entry.words();
        let facts = format!("{}, {words} {}", when::length(entry.seconds), if words == 1 { "word" } else { "words" });
        let app = entry.app.clone().filter(|app| !app.is_empty()).map(SharedString::from);
        let label = format!("{time}, {}{facts}. {}", app.as_ref().map(|app| format!("{app}, ")).unwrap_or_default(), entry.text);

        let print = div()
            .text_color(if lit { theme.text_2 } else { theme.rest })
            .when(pointing, |el| el.group_hover("entry", move |style| style.text_color(theme.text_2)))
            .child(waveform(&entry.levels, entry.seconds));
        let margin = div()
            .flex_none()
            .w(u(MARGIN_WIDTH))
            .font_features(FontFeatures(Arc::new(vec![("tnum".into(), 1)])))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(8.))
                    .line_height(u(24.))
                    .text_color(theme.text_2)
                    .child(div().flex_none().min_w(u(66.)).child(time))
                    .child(print),
            )
            .child(
                // When there is no room the name of the app is cut, never the numbers.
                div()
                    .flex()
                    .text_color(theme.text_3)
                    .children(app.map(|app| div().min_w_0().truncate().child(app)))
                    .child(div().flex_none().whitespace_nowrap().child(if entry.app.is_some() { format!(", {facts}") } else { facts })),
            );

        let words = div()
            .max_w(u(620.)) // longer lines are hard to read
            .font_family(SERIF)
            .text_size(u(16.))
            .line_height(u(24.))
            .text_color(theme.text);
        let words = if heard {
            let pieces = marks(&entry.heard, &entry.text);
            words
                .with_animation(("heard", id), Animation::new(Duration::from_millis(200)).with_easing(ease_out_quint()), move |el, t| {
                    el.child(what_was_heard(&pieces, theme.text_3.opacity(t), mix(theme.text, theme.accent_text, t)))
                })
                .into_any_element()
        } else {
            let hit = HighlightStyle { background_color: Some(theme.accent.opacity(if theme.dark { 0.3 } else { 0.22 })), ..Default::default() };
            let hits = self.query.hits(&entry.text).into_iter().map(|range| (range, hit));
            words.child(StyledText::new(entry.text.clone()).with_highlights(hits)).into_any_element()
        };

        let actions = div()
            .flex()
            .items_center()
            .h(u(30.))
            .gap(u(14.))
            .opacity(if lit { 1. } else { 0. })
            .when(pointing, |el| el.group_hover("entry", |style| style.opacity(1.)))
            .when(copied, |el| el.opacity(1.))
            .child(
                // As wide as "Copied", so that its neighbours stay where they are.
                action("copy", if copied { Icon::Check } else { Icon::Copy }, if copied { "Copied" } else { "Copy" }, copied, cx)
                    .min_w(u(64.))
                    .on_click(cx.listener(move |this, _, _, cx| this.copy(id, cx))),
            )
            .when(has_heard, |el| {
                el.child(
                    action("heard", Icon::Ear, "What was heard", heard, cx)
                        .on_click(cx.listener(move |this, _, _, cx| this.toggle_heard(id, cx))),
                )
            })
            .child(action("delete", Icon::Trash, "Delete", false, cx).on_click(cx.listener(move |this, _, _, cx| this.delete(id, cx))));

        let row = div()
            .id(("entry", id))
            .role(Role::ListItem)
            .aria_label(label)
            .aria_selected(lit)
            .group("entry")
            .flex()
            .gap(u(AXIS_GAP))
            .pl(u(12.))
            .pr(u(10.))
            .pt(u(10.))
            .pb(u(2.))
            .rounded(u(12.))
            .when(lit, |el| el.bg(theme.fill_2))
            .when(pointing, |el| el.hover(move |style| style.bg(theme.fill_2)))
            .when(gone, |el| el.opacity(GONE))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.selected = Some(id);
                cx.notify();
            }))
            .child(margin)
            .child(div().flex_1().min_w_0().child(words).child(actions));
        let row = div().px(u(12.)).child(row);
        if self.fresh.contains(&id) {
            row.with_animation(("fresh", id), Animation::new(Duration::from_millis(280)).with_easing(ease_out_quint()), |el, t| el.opacity(t))
                .into_any_element()
        } else {
            row.into_any_element()
        }
    }
}

/// A quiet button with a picture and a word, in the line under the words.
fn action(id: &'static str, picture: Icon, label: &'static str, on: bool, cx: &App) -> gpui::Stateful<gpui::Div> {
    let theme = *cx.theme();
    let color = if on { theme.text } else { theme.text_2 };
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(label)
        .group("action")
        .flex()
        .flex_none()
        .items_center()
        .gap(u(6.))
        .h(u(30.))
        .whitespace_nowrap()
        .text_color(color)
        .when(on, |el| el.font_weight(MEDIUM))
        .cursor_pointer()
        .hover(move |style| style.text_color(theme.text))
        .active(|style| style.opacity(0.7))
        .child(icon(picture, 16.).text_color(color).group_hover("action", move |style| style.text_color(theme.text)))
        .child(label)
}

// ------------------------------------------------------------------------------------ what was heard

#[allow(dead_code)] // until the text crate is here
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Same,
    Removed,
    Added,
}

fn marks(heard: &str, _typed: &str) -> Vec<(String, Kind)> {
    vec![(heard.to_string(), Kind::Same)]
}

/// The removed words struck through where they were, and what was added in colour.
fn what_was_heard(pieces: &[(String, Kind)], removed: Hsla, added: Hsla) -> StyledText {
    let mut text = String::new();
    let mut styles: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
    for (piece, kind) in pieces {
        let start = text.len();
        text.push_str(piece);
        let style = match kind {
            Kind::Same => continue,
            Kind::Removed => {
                // The line goes through the words, not through the space around them.
                let (from, to) = (piece.len() - piece.trim_start().len(), piece.trim_end().len());
                if from < to {
                    let strikethrough = Some(StrikethroughStyle { thickness: px(1.), color: None });
                    styles.push((start + from..start + to, HighlightStyle { color: Some(removed), strikethrough, ..Default::default() }));
                }
                continue;
            }
            Kind::Added => HighlightStyle { color: Some(added), ..Default::default() },
        };
        styles.push((start..text.len(), style));
    }
    StyledText::new(text).with_highlights(styles)
}

fn mix(from: Hsla, to: Hsla, t: f32) -> Hsla {
    use gpui::Interpolate as _;
    gpui::Rgba::interpolate(from.to_rgb(), to.to_rgb(), t).into()
}

// ------------------------------------------------------------------------------------------ waveform

/// Heights of the strokes, 1 to 8, from how loud it was. A longer dictation gets more of them.
fn strokes(levels: &[u8], seconds: f32) -> Vec<u8> {
    let count = ((5. + seconds.max(0.) * 0.67).round() as usize).min(24).min(levels.len());
    // A quiet voice also deserves a picture, but silence does not become loud.
    let loudest = levels.iter().copied().max().unwrap_or(0).max(60) as f32;
    (0..count)
        .map(|ix| {
            // The loudest moment of each piece, not the average, which would make speech look flat.
            let piece = &levels[ix * levels.len() / count..(ix + 1) * levels.len() / count];
            let level = piece.iter().copied().max().unwrap_or(0) as f32 / loudest;
            (level * 8.).round().clamp(1., 8.) as u8
        })
        .collect()
}

/// Painted in the text colour around it, so it can follow the pointer like text does.
fn waveform(levels: &[u8], seconds: f32) -> impl IntoElement {
    let strokes = strokes(levels, seconds);
    let width = (strokes.len() as f32 * 4. - 2.).max(0.);
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let color = window.text_style().color;
            let unit = window.rem_size() / 16.;
            for (ix, height) in strokes.iter().enumerate() {
                // The same above and below keeps the strokes centred and sharp.
                let half = unit * *height as f32;
                let origin = bounds.origin + point(unit * (ix as f32 * 4.), unit * 8. - half);
                let stroke = gpui::Bounds::new(origin, size(unit * 2., half * 2.));
                window.paint_quad(fill(stroke, color).corner_radii(unit));
            }
        },
    )
    .w(u(width))
    .h(u(16.))
    .flex_none()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_waveform_fits_the_length() {
        let levels: Vec<u8> = (0..60).map(|ix| (ix * 4) as u8).collect();
        assert_eq!(strokes(&levels, 3.).len(), 7);
        assert_eq!(strokes(&levels, 18.).len(), 17);
        assert_eq!(strokes(&levels, 600.).len(), 24);
        assert_eq!(strokes(&levels, 3.).last(), Some(&8));
        assert_eq!(strokes(&[], 3.), Vec::<u8>::new());
        assert_eq!(strokes(&[0; 12], 3.), vec![1; 7]);
        assert_eq!(strokes(&[200, 100], 30.), [8, 4]);
    }
}
