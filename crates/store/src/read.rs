//! Reads the files back. A broken file never keeps the app from starting.

use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use speakup_core::{Entry, Settings};
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

/// The first line of a rewritten history. Without it, ids would start again after everything was deleted.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Header {
    pub next_id: u64,
}

#[derive(Default)]
pub struct History {
    /// Newest first.
    pub entries: Vec<Entry>,
    pub next_id: u64,
    /// The file holds something that is not needed or not readable, so it is worth writing it again.
    pub untidy: bool,
}

/// Newest first. The id decides when two have the same second.
pub fn sort(entries: &mut [Entry]) {
    entries.sort_by_key(|e| std::cmp::Reverse((e.at, e.id)));
}

pub fn history(path: &Path) -> History {
    let mut found = History { next_id: 1, ..History::default() };
    let Some(bytes) = bytes(path, "history.broken.jsonl") else { return found };
    for line in bytes.split(|b| *b == b'\n').filter(|line| !line.iter().all(u8::is_ascii_whitespace)) {
        if let Ok(entry) = serde_json::from_slice::<Entry>(line) {
            found.next_id = found.next_id.max(entry.id.saturating_add(1));
            found.entries.push(entry);
        } else if let Ok(header) = serde_json::from_slice::<Header>(line) {
            found.next_id = found.next_id.max(header.next_id);
        } else {
            // Never the line itself: it is what somebody said.
            log::warn!("one line of the history is broken and was left out ({} bytes)", line.len());
            found.untidy = true;
        }
    }
    let mut seen = std::collections::HashSet::new();
    let before = found.entries.len();
    found.entries.retain(|e| seen.insert(e.id));
    found.untidy |= found.entries.len() != before || (!bytes.is_empty() && !bytes.ends_with(b"\n"));
    sort(&mut found.entries);
    found
}

/// The dictation that was running when the app ended without a goodbye.
pub fn draft(path: &Path) -> Option<Entry> {
    let mut entry: Entry = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
    if entry.text.trim().is_empty() {
        entry.text = std::mem::take(&mut entry.heard);
    }
    (!entry.text.trim().is_empty()).then_some(entry)
}

/// The settings, and whether a file was there at all.
pub fn settings(path: &Path) -> (Settings, bool) {
    let Some(bytes) = bytes(path, "settings.broken.json") else { return (Settings::default(), false) };
    if let Ok(settings) = serde_json::from_slice(&bytes) {
        return (settings, true);
    }
    let aside = path.with_file_name("settings.broken.json");
    log::warn!("settings.json is broken, the old file is kept as settings.broken.json");
    let _ = fs::rename(path, aside);
    (serde_json::from_slice(&bytes).map(readable_part).unwrap_or_default(), true)
}

/// One value from a newer version or a typing mistake should not cost people all the other ones.
fn readable_part<T: Default + serde::Serialize + DeserializeOwned>(saved: Map<String, Value>) -> T {
    let Ok(Value::Object(mut good)) = serde_json::to_value(T::default()) else { return T::default() };
    for (name, value) in saved {
        let Some(before) = good.get(&name).cloned() else { continue };
        good.insert(name.clone(), value);
        if serde_json::from_value::<T>(Value::Object(good.clone())).is_err() {
            good.insert(name, before);
        }
    }
    serde_json::from_value(Value::Object(good)).unwrap_or_default()
}

/// `None` when there is no file. One that cannot be opened is moved aside, so that a new one can take its place.
fn bytes(path: &Path, aside: &str) -> Option<Vec<u8>> {
    match fs::read(path) {
        Ok(bytes) => Some(bytes),
        Err(e) if e.kind() == ErrorKind::NotFound => None,
        Err(e) => {
            log::warn!("cannot read {}: {e}", path.display());
            let _ = fs::rename(path, path.with_file_name(aside));
            None
        }
    }
}
