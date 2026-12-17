//! What a card says about a download, or about what is in the way.

use super::Doing;
use crate::{
    pages::size,
    state::{Engine, State},
};
use speakup_core::{ModelInfo, ModelState};

/// What stands instead of the sentence of the large card, or of the accuracy of a small one. `None`
/// while there is nothing to tell.
pub fn note(info: &ModelInfo, model: &ModelState, doing: Doing, state: &State) -> Option<String> {
    Some(match (doing, model, &state.engine) {
        (Doing::Asking, ..) => format!("Delete it? Frees {}", size(info.bytes)),
        (Doing::NoRoom, ..) => format!("Needs {}, {} free", size(info.bytes), space(state.free_bytes)),
        (_, ModelState::Downloading { done, speed }, _) => progress(*done, info.bytes, *speed),
        (_, ModelState::Paused { done }, _) => format!("Paused at {}%", percent(*done, info.bytes)),
        (_, ModelState::Waiting { .. }, _) => "The connection dropped".into(),
        (_, ModelState::Checking, _) => "Checking".into(),
        (_, ModelState::Failed { why, .. }, _) => why.clone(),
        (Doing::Broken, _, Engine::Failed(why)) => why.clone(),
        _ => return None,
    })
}

/// The state a screen reader tells with the card's name, as the tag and the note show it to the eye.
pub fn told(shown: &super::Shown) -> Option<String> {
    let tag = match shown.doing {
        Doing::InUse => Some("In use"),
        Doing::Starting => Some("Loading"),
        Doing::Here => Some("Downloaded"),
        _ => None,
    };
    match (tag, shown.note.as_deref()) {
        (Some(tag), Some(note)) => Some(format!("{tag}, {note}")),
        (tag, note) => tag.map(str::to_string).or(note.map(str::to_string)),
    }
}

/// How far a download is, 0 to 1.
pub fn fraction(info: &ModelInfo, model: &ModelState) -> f32 {
    match model {
        ModelState::Downloading { done, .. } | ModelState::Paused { done } | ModelState::Waiting { done } => *done as f32 / info.bytes.max(1) as f32,
        ModelState::Checking => 1.,
        _ => 0.,
    }
}

/// "98.4%", from the words right out of 100.
pub fn accuracy(info: &ModelInfo) -> String {
    if info.right > 0. { format!("{:.1}%", info.right) } else { String::new() }
}

/// The third cell of the large card: "English" over "Language", or "14" over "Languages".
pub fn languages(info: &ModelInfo) -> (String, &'static str) {
    match info.languages {
        ["en"] => ("English".into(), "Language"),
        [_] => ("1".into(), "Language"),
        many => (many.len().to_string(), "Languages"),
    }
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
        let cells: Vec<(String, &str)> = CATALOG.iter().map(languages).collect();
        let counts: Vec<&str> = cells.iter().map(|(count, _)| count.as_str()).collect();
        assert_eq!(counts, ["English", "14", "25", "100", "14"]);
        assert_eq!(cells[0].1, "Language");
        assert!(CATALOG.iter().all(|info| info.right > 90.), "every model has a measured accuracy");
        assert!(CATALOG.iter().all(|info| !info.about.is_empty() && info.about.len() < 40), "every card has one short line");
        let shown: Vec<String> = CATALOG.iter().map(accuracy).collect();
        assert_eq!(shown, ["98.4%", "98.4%", "98.3%", "98.0%", "98.6%"]);
    }
}
