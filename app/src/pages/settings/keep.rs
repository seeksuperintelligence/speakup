//! Keep history: how many dictations stay. A choice that would delete some says how many in the menu,
//! so picking it is the confirmation, and "Deleted. Undo" follows in the footer.

use super::value;
use crate::{
    assets::Icon,
    state::{self, Command},
    widgets::{Choice, Opens, Popup},
};
use gpui::{AnyElement, App, IntoElement};
use speakup_core::Keep;

const CHOICES: [(Keep, &str); 4] =
    [(Keep::Last(10), "Last 10"), (Keep::Last(50), "Last 50"), (Keep::Last(200), "Last 200"), (Keep::Everything, "Everything")];

pub fn menu(cx: &App) -> AnyElement {
    let state = state::state(cx).read(cx);
    let (keep, saved) = (state.settings.keep, state.history.len());
    let selected = CHOICES.iter().position(|(choice, _)| at_least(*choice, keep)).unwrap_or(CHOICES.len() - 1);
    let mut choices: Vec<Choice> = CHOICES
        .iter()
        .enumerate()
        .map(|(ix, (choice, name))| match deletes(*choice, saved) {
            gone if gone > 0 && ix != selected => Choice::new(format!("{name}, deletes {gone}"), ""),
            _ => Choice::new(*name, ""),
        })
        .collect();
    if saved > 0 {
        choices.push(Choice::new("Delete everything", "").apart());
    }
    // The row is low on the page, so there is room above it.
    Popup::new("keep", "Keep history", choices, selected)
        .opens(Opens::Up)
        .align_right()
        .trigger(value(CHOICES[selected].1, Icon::ChevronDown, cx))
        .on_change(|ix, _, cx| match CHOICES.get(ix) {
            Some((keep, _)) => state::change(cx, |s| s.keep = *keep),
            None => state::act(Command::DeleteAll, cx),
        })
        .into_any_element()
}

/// How many go when this many are kept.
fn deletes(keep: Keep, saved: usize) -> usize {
    match keep {
        Keep::Last(count) => saved.saturating_sub(count as usize),
        Keep::Everything => 0,
    }
}

/// A number set by hand in the settings file shows as the next larger choice.
fn at_least(choice: Keep, keep: Keep) -> bool {
    match (choice, keep) {
        (Keep::Everything, _) => true,
        (Keep::Last(choice), Keep::Last(keep)) => choice >= keep,
        (Keep::Last(_), Keep::Everything) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unknown_number_picks_the_next_larger_choice() {
        let pick = |keep| CHOICES.iter().position(|(choice, _)| at_least(*choice, keep));
        assert_eq!(pick(Keep::Last(10)), Some(0));
        assert_eq!(pick(Keep::Last(100)), Some(2));
        assert_eq!(pick(Keep::Last(500)), Some(3));
        assert_eq!(pick(Keep::Everything), Some(3));
    }

    #[test]
    fn only_what_is_over_the_limit_goes() {
        assert_eq!(deletes(Keep::Last(10), 38), 28);
        assert_eq!(deletes(Keep::Last(50), 38), 0);
        assert_eq!(deletes(Keep::Everything, 38), 0);
    }
}
