//! The History group: how many dictations stay, and deleting them all. A choice that would delete some
//! asks in place first, with the number, and "Deleted. Undo" follows once it is done.

use super::SettingsPage;
use crate::{
    pages::setting,
    state::{self, Command},
    theme::{ActiveTheme, u},
    widgets::{Button, Segments},
};
use gpui::{AnyElement, Context, IntoElement, SharedString, div, prelude::*};
use speakup_core::Keep;

/// The choices, with the width of each segment in design pixels.
const CHOICES: [(Keep, &str, f32); 3] =
    [(Keep::CHOICES[0], "Last 10", 76.), (Keep::CHOICES[1], "Last 50", 78.), (Keep::CHOICES[2], "Everything", 96.)];

/// A question waiting in the History group.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ask {
    /// Keep fewer, which deletes the oldest.
    Keep(Keep),
    /// Delete everything.
    All,
}

/// The rows of the History group.
pub fn rows(ask: Option<Ask>, cx: &mut Context<SettingsPage>) -> Vec<AnyElement> {
    let state = state::state(cx).read(cx);
    let (keep, saved) = (state.settings.keep, state.history.len());
    // A question about nothing, because the history got shorter since, is no question.
    let ask = ask.filter(|ask| match ask {
        Ask::Keep(choice) => deletes(*choice, saved) > 0,
        Ask::All => saved > 0,
    });
    let selected = shown(keep);
    let widths: Vec<(&'static str, f32)> = CHOICES.iter().map(|(_, name, width)| (*name, *width)).collect();

    let keep_row = match ask {
        Some(Ask::Keep(choice)) => {
            let last = CHOICES.iter().find(|(c, ..)| *c == choice).map_or("", |(_, name, _)| name).to_lowercase();
            question(format!("Keep the {last} and delete {}?", deletes(choice, saved)), Ask::Keep(choice), cx)
        }
        _ => setting(
            "Keep",
            Segments::new("keep", &widths, selected).label("Keep").on_change(cx.listener(move |page, ix: &usize, _, cx| {
                let choice = CHOICES[*ix].0;
                if deletes(choice, state::state(cx).read(cx).history.len()) > 0 {
                    page.ask = Some(Ask::Keep(choice));
                    cx.notify();
                } else {
                    state::change(cx, |s| s.keep = choice);
                }
            })),
        )
        .into_any_element(),
    };
    let mut rows = vec![keep_row];
    match ask {
        Some(Ask::All) => rows.push(question(format!("Delete all {saved}?"), Ask::All, cx)),
        // Nothing to delete, nothing to offer.
        _ if saved == 0 => {}
        _ => rows.push(
            setting(
                "Delete everything",
                Button::new("delete-all").label("Delete").name("Delete everything").on_click(cx.listener(|page, _, _, cx| {
                    page.ask = Some(Ask::All);
                    cx.notify();
                })),
            )
            .into_any_element(),
        ),
    }
    rows
}

/// A row that asks before it deletes: the question, then Cancel and Delete. Delete is the confirmation.
fn question(text: String, then: Ask, cx: &mut Context<SettingsPage>) -> AnyElement {
    let theme = *cx.theme();
    setting(
        SharedString::from(text),
        div()
            .flex()
            .gap(u(8.))
            .child(Button::new("ask-cancel").label("Cancel").on_click(cx.listener(|page, _, _, cx| {
                page.ask = None;
                cx.notify();
            })))
            .child(Button::new("ask-delete").label("Delete").on_click(cx.listener(move |page, _, _, cx| {
                page.ask = None;
                match then {
                    Ask::Keep(keep) => state::change(cx, |s| s.keep = keep),
                    Ask::All => state::act(Command::DeleteAll, cx),
                }
                cx.notify();
            }))),
    )
    .text_color(theme.text)
    .into_any_element()
}

/// How many go when this many are kept.
fn deletes(keep: Keep, saved: usize) -> usize {
    match keep {
        Keep::Last(count) => saved.saturating_sub(count as usize),
        Keep::Everything => 0,
    }
}

/// The segment of `keep`. The backend has already turned a number the app does not offer into the one
/// `Keep::offered` gives, so this is also what is really kept.
fn shown(keep: Keep) -> usize {
    let keep = keep.offered();
    CHOICES.iter().position(|(choice, ..)| *choice == keep).unwrap_or(CHOICES.len() - 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_segment_shown_is_what_is_kept() {
        // Last 200 of an older version, with 250 saved: the screen says Everything, and once the
        // backend has loaded it nothing is deleted either.
        let keep = Keep::Last(200);
        assert_eq!(CHOICES[shown(keep)].0, Keep::Everything);
        assert_eq!(deletes(keep.offered(), 250), 0);
        assert_eq!(shown(Keep::Last(10)), 0);
        assert_eq!(shown(Keep::Last(30)), 1);
        assert_eq!(CHOICES[shown(Keep::Last(30))].0, Keep::Last(30).offered());
        assert_eq!(shown(Keep::Everything), 2);
    }

    #[test]
    fn only_what_is_over_the_limit_goes() {
        assert_eq!(deletes(Keep::Last(10), 38), 28);
        assert_eq!(deletes(Keep::Last(50), 38), 0);
        assert_eq!(deletes(Keep::Everything, 38), 0);
    }
}
