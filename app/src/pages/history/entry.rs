//! One thing that was said: the words, and the time beside them that gives way to copy and delete.

use super::HistoryPage;
use crate::{
    assets::Icon,
    pages::{icon_button, untipped_icon_button},
    state,
    theme::{ActiveTheme, u},
    widgets::{surface_part, tip_note},
};
use gpui::{
    Animation, AnimationExt as _, AnyElement, Context, FontFeatures, HighlightStyle, Hsla, IntoElement, Role,
    SharedString, StrikethroughStyle, StyledText, div, ease_out_quint, prelude::*, px,
};
use speakup_core::Entry;
use speakup_text::{Mark, MarkKind, marks};
use std::{ops::Range, sync::Arc, time::Duration};

/// Between the words and the time.
const GAP: f32 = 20.;
/// The words are 15/20, and the time 13 on the same 20.
const LINE: f32 = 20.;
/// Around the words in a row: above and below, and at the sides.
pub(super) const PAD: (f32, f32) = (13., 16.);
/// The two buttons that take the time's place: 16 icons 14 apart, so the time's place is at least this wide.
const BUTTONS: f32 = 16. * 2. + 14.;

/// There is something to show under "What was heard".
pub fn heard_differs(entry: &Entry) -> bool {
    !entry.heard.trim().is_empty() && entry.heard.trim() != entry.text.trim()
}

impl HistoryPage {
    /// One row of a day's box. `first` and `last` say where it is in that box: the box is drawn in parts.
    pub(super) fn entry(&mut self, at: usize, id: u64, (first, last): (bool, bool), cx: &mut Context<Self>) -> AnyElement {
        let theme = *cx.theme();
        let state = state::state(cx);
        let Some(entry) = state.read(cx).history.get(at).filter(|entry| entry.id == id) else {
            return div().into_any_element();
        };
        let time = self.days.get(at).map(|local| local.clock(self.twelve_hours)).unwrap_or_default();
        let lit = !self.pointing && self.selected == Some(id);
        let pointing = self.pointing;
        let has_heard = heard_differs(entry);
        let heard = has_heard && self.heard.contains(&id);
        let copied = self.copied.as_ref().is_some_and(|(copied, _)| *copied == id);
        let app = entry.app.as_deref().filter(|app| !app.is_empty());
        // Where it went and how long it took: only asked for, never over the words.
        let facts: SharedString = match app {
            Some(app) => format!("{app}, {}", super::when::length(entry.seconds)).into(),
            None => super::when::length(entry.seconds).into(),
        };
        let label = format!("{time}, {facts}. {}", entry.text);

        let words = div()
            .id("words")
            .flex_1()
            .min_w_0()
            .text_color(theme.text)
            .line_height(u(LINE))
            .when(has_heard, |el| {
                el.cursor_pointer().on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.toggle_heard(id, cx)
                }))
            });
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

        // The time and the buttons share one place, and the buttons never make the row taller.
        let shown = lit || copied;
        let time = div()
            .text_size(u(13.))
            .line_height(u(LINE))
            .text_color(theme.text_3)
            .font_features(FontFeatures(Arc::new(vec![("tnum".into(), 1)])))
            .whitespace_nowrap()
            .when(shown, |el| el.opacity(0.))
            .when(pointing && !shown, |el| el.group_hover("entry", |style| style.opacity(0.)))
            .child(time);
        // 28 squares around 16 icons: 6 out past the edge of the words' column, centred on the first line.
        let buttons = div()
            .absolute()
            .top(u((LINE - 28.) / 2.))
            .right(u(-6.))
            .flex()
            .gap(u(2.))
            .opacity(if shown { 1. } else { 0. })
            .when(pointing, |el| el.group_hover("entry", |style| style.opacity(1.)))
            .child(
                // Its own id once copied, so the tooltip that said "Copy" goes away with the icon. Where the
                // words went and how long they took stand in its tooltip, near the time and not over the words.
                untipped_icon_button(if copied { "copied" } else { "copy" }, if copied { Icon::Check } else { Icon::Copy }, 16., if copied { "Copied" } else { "Copy" }, cx)
                    // Hidden until pointed at, so Tab must not stop on them. The list has ⌘C and Delete.
                    .tab_stop(false)
                    .tooltip(if copied { tip_note("Copied", SharedString::default()) } else { tip_note("Copy", facts) })
                    .on_click(cx.listener(move |this, _, _, cx| this.copy(id, cx))),
            )
            .child(icon_button("delete", Icon::Trash, 16., "Delete", cx).tab_stop(false).on_click(cx.listener(move |this, _, _, cx| this.delete(id, cx))));
        let side = div().relative().flex_none().min_w(u(BUTTONS)).flex().justify_end().child(time).child(buttons);

        // The tint is mixed into the part's own fill, so that it keeps to the box's round corners.
        let tint = |amount: f32| theme.surface.blend(theme.fill_2.opacity(amount));
        let (y, x) = PAD;
        let row = surface_part(first, last, cx)
            .id(("entry", id))
            .role(Role::ListItem)
            .aria_label(label)
            .aria_selected(lit)
            .group("entry")
            .flex()
            .items_start()
            .gap(u(GAP))
            .px(u(x))
            // The line between two rows lies over the top of the lower one.
            .pt(u(if first { y } else { y + 1. }))
            .pb(u(y))
            .when(lit, |el| el.bg(tint(1.)))
            .when(pointing, |el| el.hover(move |style| style.bg(tint(0.6))))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.selected = Some(id);
                cx.notify();
            }))
            .child(words)
            .child(side);
        if self.fresh.contains(&id) {
            row.with_animation(("fresh", id), Animation::new(Duration::from_millis(280)).with_easing(ease_out_quint()), |el, t| el.opacity(t))
                .into_any_element()
        } else {
            row.into_any_element()
        }
    }
}

// ------------------------------------------------------------------------------------ what was heard

/// The removed words struck through where they were, and what was added in colour.
fn what_was_heard(pieces: &[Mark], removed: Hsla, added: Hsla) -> StyledText {
    let mut text = String::new();
    let mut styles: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
    for Mark { text: piece, kind } in pieces {
        let start = text.len();
        text.push_str(piece);
        let style = match kind {
            MarkKind::Same => continue,
            MarkKind::Removed => {
                // The line goes through the words, not through the space around them.
                let (from, to) = (piece.len() - piece.trim_start().len(), piece.trim_end().len());
                if from < to {
                    let strikethrough = Some(StrikethroughStyle { thickness: px(1.), color: None });
                    styles.push((start + from..start + to, HighlightStyle { color: Some(removed), strikethrough, ..Default::default() }));
                }
                continue;
            }
            MarkKind::Added => HighlightStyle { color: Some(added), ..Default::default() },
        };
        styles.push((start..text.len(), style));
    }
    StyledText::new(text).with_highlights(styles)
}

fn mix(from: Hsla, to: Hsla, t: f32) -> Hsla {
    use gpui::Interpolate as _;
    gpui::Rgba::interpolate(from.to_rgb(), to.to_rgb(), t).into()
}
