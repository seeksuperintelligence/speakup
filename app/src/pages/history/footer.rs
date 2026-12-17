//! The bottom of the page: how many stay, and the questions before something is deleted.

use super::{Asking, HistoryPage, Row};
use crate::{
    assets::Icon,
    pages::{label, row},
    state::{self, Command},
    theme::{ActiveTheme, AXIS_GAP, MARGIN_WIDTH, PAGE_LEFT, PAGE_RIGHT, SIDEBAR_WIDTH, u},
    widgets::{Button, ButtonKind, Segments},
};
use gpui::{
    Animation, AnimationExt as _, AnyElement, Context, IntoElement, ListOffset, Role, Window, div, ease_out_quint,
    prelude::*, px,
};
use speakup_core::Keep;
use std::time::{Duration, Instant};

/// How long "Undo" is offered.
const UNDO: Duration = Duration::from_secs(6);

const CHOICES: [Keep; 4] = [Keep::Last(10), Keep::Last(50), Keep::Last(200), Keep::Everything];

impl HistoryPage {
    /// `deleted` is when the last delete was. The offer disappears by itself.
    pub(super) fn offer_undo(&mut self, deleted: Option<Instant>, cx: &mut Context<Self>) {
        let left = deleted.and_then(|at| UNDO.checked_sub(at.elapsed()));
        if left.is_none() && self.undo_until.is_none() {
            return;
        }
        self.undo_until = left.map(|left| {
            let timer = cx.background_executor().timer(left);
            cx.spawn(async move |this, cx| {
                timer.await;
                this.update(cx, |this, cx| {
                    this.undo_until = None;
                    cx.notify();
                })
                .ok();
            })
        });
        cx.notify();
    }

    pub(super) fn ask(&mut self, question: Asking, cx: &mut Context<Self>) {
        self.asking = question;
        self.rebuild(cx);
        // Show where the cut falls, with the last ones that stay above it.
        if let Some(ix) = self.rows.iter().position(|row| matches!(row, Row::Cut(_)))
            && self.list.bounds_for_item(ix).is_none_or(|bounds| bounds.bottom() + px(60.) > self.list.viewport_bounds().bottom())
        {
            self.list.scroll_to(ListOffset { item_ix: ix.saturating_sub(2), offset_in_item: px(0.) });
        }
    }

    fn choose(&mut self, keep: Keep, cx: &mut Context<Self>) {
        match keep {
            Keep::Last(count) if (count as usize) < self.known.len() => self.ask(Asking::Fewer(count), cx),
            _ => {
                self.ask(Asking::Nothing, cx);
                state::change(cx, |settings| settings.keep = keep);
            }
        }
    }

    fn confirm(&mut self, cx: &mut Context<Self>) {
        match std::mem::replace(&mut self.asking, Asking::Nothing) {
            Asking::Nothing => {}
            Asking::Fewer(count) => state::change(cx, |settings| settings.keep = Keep::Last(count)),
            Asking::DeleteAll => state::act(Command::DeleteAll, cx),
        }
        self.rebuild(cx);
    }

    pub(super) fn footer(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = *cx.theme();
        let margin = div().line_height(u(18.)).child(self.title(cx)).child(div().text_color(theme.text_3).truncate().child(self.numbers()));
        // In design pixels: less of them when the window is small or the text is large.
        let room = window.viewport_size().width / window.rem_size() * 16.
            - (SIDEBAR_WIDTH + PAGE_LEFT + MARGIN_WIDTH + AXIS_GAP + PAGE_RIGHT);
        let content = if self.asking == Asking::Nothing { self.choices(room, cx) } else { self.question(cx) };
        row(margin, content)
            .relative()
            .flex_none()
            .h(u(56.))
            .items_center()
            // Drawn inside, because a border would move everything by half a pixel.
            .child(div().absolute().top_0().left_0().right_0().h(px(1.)).bg(theme.line))
    }

    fn title(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = *cx.theme();
        let deleted = state::state(cx).read(cx).deleted.as_ref().map_or(0, |deleted| deleted.entries.len());
        match self.asking {
            Asking::Fewer(count) => label(format!("Keep the last {count}?")).into_any_element(),
            Asking::DeleteAll => label("Delete everything?").into_any_element(),
            Asking::Nothing if self.undo_until.is_some() && deleted > 0 => div()
                .flex()
                .gap(u(5.))
                .child(label(if deleted == 1 { "Deleted.".to_string() } else { format!("{deleted} deleted.") }))
                .child(
                    label("Undo")
                        .id("undo")
                        .role(Role::Button)
                        .aria_label("Undo")
                        .text_color(theme.accent_text)
                        .cursor_pointer()
                        .hover(|style| style.opacity(0.8))
                        .on_click(cx.listener(|this, _, _, cx| this.undo(cx))),
                )
                .with_animation("undo-offer", Animation::new(Duration::from_millis(160)).with_easing(ease_out_quint()), |el, t| el.opacity(t))
                .into_any_element(),
            Asking::Nothing => label("Keep").into_any_element(),
        }
    }

    fn numbers(&self) -> String {
        let all = self.known.len();
        if !self.query.is_empty() {
            return format!("{} of {all} found", self.found);
        }
        match self.cut() {
            Some(cut) => format!("{} older {} go", all - cut, if all - cut == 1 { "one will" } else { "ones will" }),
            None if all == 0 => "Nothing saved".into(),
            None => format!("{all} saved, {}", space(self.known.iter().map(|known| known.bytes).sum())),
        }
    }

    fn choices(&self, room: f32, cx: &mut Context<Self>) -> AnyElement {
        let selected = CHOICES.iter().position(|choice| at_least(*choice, self.keep)).unwrap_or(CHOICES.len() - 1);
        let words = ["Last 10", "Last 50", "Last 200", "Everything"];
        let choices: [(&'static str, f32); 4] = if room >= 388. {
            [(words[0], 69.), (words[1], 72.), (words[2], 79.), (words[3], 90.)]
        } else if room >= 322. {
            [(words[0], 60.), (words[1], 63.), (words[2], 71.), (words[3], 82.)]
        } else {
            [("10", 34.), ("50", 34.), ("200", 40.), ("All", 36.)]
        };
        let delete = Button::new("delete-all").kind(ButtonKind::Quiet).on_click(cx.listener(|this, _, _, cx| this.ask(Asking::DeleteAll, cx)));
        div()
            .flex()
            .items_center()
            .justify_between()
            .child(Segments::new("keep", &choices, selected).on_change(cx.listener(|this, ix: &usize, _, cx| this.choose(CHOICES[*ix], cx))))
            .when(!self.known.is_empty(), |el| {
                el.child(if room >= 388. {
                    // The word ends at the edge of the page, the space around it does not count.
                    div().mr(u(-11.)).child(delete.label("Delete all"))
                } else {
                    div().mr(u(-7.)).child(delete.icon(Icon::Trash).tip("Delete all", None))
                })
            })
            .into_any_element()
    }

    fn question(&self, cx: &mut Context<Self>) -> AnyElement {
        let count = self.cut().map_or(self.known.len(), |cut| self.known.len() - cut);
        div()
            .flex()
            .items_center()
            .gap(u(8.))
            .child(Button::new("yes").label(format!("Delete {count}")).on_click(cx.listener(|this, _, _, cx| this.confirm(cx))))
            .child(Button::new("no").kind(ButtonKind::Quiet).label("Keep them").on_click(cx.listener(|this, _, _, cx| this.ask(Asking::Nothing, cx))))
            .with_animation("question", Animation::new(Duration::from_millis(160)).with_easing(ease_out_quint()), |el, t| el.opacity(t))
            .into_any_element()
    }
}

fn at_least(choice: Keep, keep: Keep) -> bool {
    match (choice, keep) {
        (Keep::Everything, _) => true,
        (Keep::Last(choice), Keep::Last(keep)) => choice >= keep,
        (Keep::Last(_), Keep::Everything) => false,
    }
}

/// "1 KB", "31 KB", "1.2 MB".
fn space(bytes: usize) -> String {
    if bytes < 999_500 { format!("{} KB", bytes.div_ceil(1000)) } else { format!("{:.1} MB", bytes as f64 / 1e6) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn space_is_never_zero() {
        assert_eq!(space(12), "1 KB");
        assert_eq!(space(31_000), "31 KB");
        assert_eq!(space(1_240_000), "1.2 MB");
    }

    #[test]
    fn an_unknown_number_picks_the_next_larger_choice() {
        let pick = |keep| CHOICES.iter().position(|choice| at_least(*choice, keep));
        assert_eq!(pick(Keep::Last(10)), Some(0));
        assert_eq!(pick(Keep::Last(100)), Some(2));
        assert_eq!(pick(Keep::Last(500)), Some(3));
        assert_eq!(pick(Keep::Everything), Some(3));
    }
}
