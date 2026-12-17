//! The shortcut and the history of the app that came before this one. Only ever read.
//!
//! It kept its settings and the last 50 texts with their dates in the Mac's preferences, and every text, without a date
//! but with what was heard, in `~/.speakup/history.txt`.

use serde::Deserialize;
use speakup_core::{Entry, Mods, Shortcut};
use std::path::Path;
use std::time::UNIX_EPOCH;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Imported {
    pub shortcut: Option<Shortcut>,
    /// The old shortcut, such as "⇧W", when it was not taken over: Shift with a letter would make it impossible to type
    /// that capital letter. `shortcut` is right Option then.
    pub replaced: Option<String>,
    /// Talk while the key is down. Otherwise press once to start and once more to stop.
    pub hold: bool,
    /// Newest first, like the history itself. Hand it to `Store::import`, which gives out the ids.
    pub history: Vec<Entry>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OldShortcut {
    modifier_only: bool,
    code: u16,
    #[serde(default)]
    mods: u64,
    #[serde(default)]
    name: String,
}

#[derive(Deserialize)]
struct Recent {
    text: String,
    /// Seconds since 2001, as Apple counts.
    date: f64,
}

const FROM_1970_TO_2001: i64 = 978_307_200;

/// F1 to F19. They type nothing, so they are fine with Shift or alone.
const FUNCTION_KEYS: [u16; 19] = [122, 120, 99, 118, 96, 97, 98, 100, 101, 109, 103, 111, 105, 107, 113, 106, 64, 79, 80];

/// `None` when the old app was never here.
pub fn import_old(home: &Path) -> Option<Imported> {
    let preferences = plist::Value::from_file(home.join("Library/Preferences/local.speakup.plist")).ok();
    let saved = |key: &str| preferences.as_ref()?.as_dictionary()?.get(key);
    let path = home.join(".speakup/history.txt");
    let heard = std::fs::read(&path).map(|bytes| pairs(&String::from_utf8_lossy(&bytes))).unwrap_or_default();
    let old: Option<OldShortcut> = saved("binding").and_then(|v| serde_json::from_slice(v.as_data()?).ok());
    let recent: Vec<Recent> = saved("recent").and_then(|v| serde_json::from_slice(v.as_data()?).ok()).unwrap_or_default();
    if old.is_none() && recent.is_empty() && heard.is_empty() {
        return None;
    }
    let last_change = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
    let last_change = last_change.and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64);
    let (shortcut, replaced) = match old {
        Some(old) => convert(old),
        None => (None, None),
    };
    Some(Imported {
        shortcut,
        replaced,
        hold: saved("mode").and_then(|v| v.as_string()) != Some("toggle"),
        history: join(heard, recent, last_change),
    })
}

fn convert(old: OldShortcut) -> (Option<Shortcut>, Option<String>) {
    if old.modifier_only {
        return (Shortcut::modifier(old.code), None);
    }
    // The flags of a key event on the Mac.
    let mods = [(0x2_0000, Mods::SHIFT), (0x4_0000, Mods::CONTROL), (0x8_0000, Mods::OPTION), (0x10_0000, Mods::COMMAND)]
        .into_iter()
        .filter(|(flag, _)| old.mods & flag != 0)
        .fold(Mods::NONE, |all, (_, one)| all.with(one));
    let types_something = !FUNCTION_KEYS.contains(&old.code);
    if types_something && (mods.is_none() || mods == Mods::SHIFT) {
        return (Some(Shortcut::default()), Some(old.name));
    }
    let name = old.name.trim_start_matches(['⌃', '⌥', '⇧', '⌘']).to_string();
    (Some(Shortcut { code: old.code, mods, alone: false, name }), None)
}

/// What was heard and what was typed, oldest first. Every text can have several lines.
fn pairs(file: &str) -> Vec<(String, String)> {
    let mut all: Vec<(String, String)> = Vec::new();
    let mut in_clean = false;
    for line in file.lines() {
        if line.starts_with("[stt ") && line.ends_with("s]") {
            all.push(Default::default());
            in_clean = false;
            continue;
        }
        let Some((heard, typed)) = all.last_mut() else { continue };
        if let Some(text) = line.strip_prefix("RAW:   ").filter(|_| !in_clean && heard.is_empty()) {
            heard.push_str(text);
        } else if let Some(text) = line.strip_prefix("CLEAN: ").filter(|_| !in_clean) {
            typed.push_str(text);
            in_clean = true;
        } else {
            let text = if in_clean { typed } else { heard };
            text.push('\n');
            text.push_str(line);
        }
    }
    for (heard, typed) in &mut all {
        *heard = heard.trim().to_string();
        *typed = typed.trim().to_string();
    }
    // A dash stands for silence.
    all.retain(|(_, typed)| says_something(typed));
    all
}

fn says_something(text: &str) -> bool {
    text.chars().any(char::is_alphanumeric)
}

/// Puts the dates of the one list on the texts of the other. Texts without a date go just before the next one that has one.
fn join(heard: Vec<(String, String)>, mut recent: Vec<Recent>, last_change: i64) -> Vec<Entry> {
    recent.retain(|r| says_something(&r.text));
    let mut recent = recent.into_iter().map(|r| (r.text.trim().to_string(), r.date as i64 + FROM_1970_TO_2001)).collect::<Vec<_>>();
    recent.sort_by_key(|(_, at)| std::cmp::Reverse(*at));
    let mut all: Vec<Entry> = Vec::new();
    let mut before = recent.first().map_or(last_change, |(_, at)| *at).max(last_change);
    let entry = |at, text, heard| Entry { at, text, heard, ..Entry::default() };
    for (heard, typed) in heard.into_iter().rev() {
        let heard = if heard == typed { String::new() } else { heard };
        let at = match recent.iter().position(|(text, _)| *text == typed) {
            Some(place) => {
                let mut passed: Vec<_> = recent.drain(..=place).collect();
                let at = passed.pop().map_or(before, |(_, at)| at);
                all.extend(passed.into_iter().map(|(text, at)| entry(at, text, String::new())));
                at
            }
            None => before - 1,
        };
        before = at;
        all.push(entry(at, typed, heard));
    }
    all.extend(recent.into_iter().map(|(text, at)| entry(at, text, String::new())));
    all.sort_by_key(|e| std::cmp::Reverse(e.at));
    for (entry, id) in all.iter_mut().rev().zip(1..) {
        entry.id = id;
    }
    all
}

#[cfg(test)]
#[path = "import_tests.rs"]
mod tests;
