//! Settings and history. Everything is answered from memory and written on a thread of its own, so the app never
//! waits for the disk.

use crate::{disk, read};
use speakup_core::{Entry, Keep, Settings};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// A draft is written at most this often.
const DRAFT_PAUSE: Duration = Duration::from_millis(250);
/// A power cut loses at most this much of a running dictation. Asking the disk more often only wears it out.
const DRAFT_SAFE: Duration = Duration::from_secs(2);
/// How long to wait before trying again when the disk is full.
const TRY_AGAIN: Duration = Duration::from_secs(5);

/// How many entries would go with this setting.
pub fn over(history: &[Entry], keep: Keep) -> usize {
    match keep {
        Keep::Last(n) => history.len().saturating_sub(n as usize),
        Keep::Everything => 0,
    }
}

pub struct Store {
    shared: Arc<Shared>,
    writer: Option<JoinHandle<()>>,
    is_new: bool,
}

struct Shared {
    files: Files,
    now: Mutex<Now>,
    changed: Condvar,
}

struct Files {
    settings: PathBuf,
    history: PathBuf,
    draft: PathBuf,
}

/// What is true now, and what of it the disk does not have yet.
#[derive(Default)]
struct Now {
    settings: Settings,
    /// Newest first.
    entries: Vec<Entry>,
    next_id: u64,
    /// The highest id of a dictation that ended. A late draft of it must not come back to life.
    ended: u64,
    draft: Option<Entry>,
    todo: Todo,
    /// The writer has taken work and is not done with it.
    busy: bool,
    closing: bool,
    /// Why the last write failed, until one works again.
    trouble: Option<String>,
}

#[derive(Default)]
struct Todo {
    settings: bool,
    append: Vec<Entry>,
    rewrite: bool,
    draft: bool,
}

impl Todo {
    fn is_empty(&self) -> bool {
        !self.settings && self.append.is_empty() && !self.rewrite && !self.draft
    }
}

impl Store {
    /// Never fails because of a broken file: that one is kept aside and a new one starts.
    pub fn open(dir: &Path) -> anyhow::Result<Store> {
        disk::private_dir(dir)?;
        let files = Files { settings: dir.join("settings.json"), history: dir.join("history.jsonl"), draft: dir.join("draft.json") };
        for file in [&files.settings, &files.history, &files.draft] {
            let _ = disk::remove(&disk::unfinished(file));
        }
        let (settings, had_settings) = read::settings(&files.settings);
        let history = read::history(&files.history);
        let is_new = !had_settings && history.entries.is_empty();
        let mut now = Now { settings, entries: history.entries, next_id: history.next_id, ..Now::default() };
        now.todo.rewrite = history.untidy;
        now.todo.draft = files.draft.exists();
        if let Some(draft) = read::draft(&files.draft).filter(|draft| !now.entries.iter().any(|e| e.id == draft.id)) {
            now.add(draft);
        }

        let shared = Arc::new(Shared { files, now: Mutex::new(now), changed: Condvar::new() });
        let for_writer = shared.clone();
        let writer = std::thread::Builder::new().name("store".into()).spawn(move || for_writer.write_until_closed())?;
        Ok(Store { shared, writer: Some(writer), is_new })
    }

    /// Nothing was saved here before: the moment to look for the old app.
    pub fn is_new(&self) -> bool {
        self.is_new
    }

    pub fn settings(&self) -> Settings {
        self.shared.now().settings.clone()
    }

    /// Returns at once. An error tells that the last write did not work, for example because the disk is full; it is
    /// tried again by itself.
    pub fn save_settings(&self, settings: &Settings) -> anyhow::Result<()> {
        let mut now = self.shared.now();
        if now.settings != *settings {
            now.settings = settings.clone();
            now.todo.settings = true;
            self.shared.changed.notify_all();
        }
        match &now.trouble {
            Some(why) => Err(anyhow::anyhow!("{why}")),
            None => Ok(()),
        }
    }

    /// Newest first.
    pub fn history(&self) -> Vec<Entry> {
        self.shared.now().entries.clone()
    }

    /// An id for a new dictation. Every call gives another one, because the next dictation can start while the last one is
    /// still being finished.
    pub fn next_id(&self) -> u64 {
        let mut now = self.shared.now();
        now.next_id += 1;
        now.next_id - 1
    }

    /// The running dictation, as it grows.
    pub fn draft(&self, entry: &Entry) {
        let mut now = self.shared.now();
        if entry.id > now.ended {
            now.draft = Some(entry.clone());
            now.todo.draft = true;
            self.shared.changed.notify_all();
        }
    }

    /// This dictation is not wanted. A newer one that is already running keeps its draft.
    pub fn drop_draft(&self, id: u64) {
        let mut now = self.shared.now();
        now.ended = now.ended.max(id);
        if now.draft.take_if(|draft| draft.id <= id).is_some() {
            now.todo.draft = true;
            self.shared.changed.notify_all();
        }
    }

    /// A finished dictation. Ends the draft.
    pub fn add(&self, entry: Entry) {
        let mut now = self.shared.now();
        now.ended = now.ended.max(entry.id);
        if now.draft.take_if(|draft| draft.id <= entry.id).is_some() {
            now.todo.draft = true;
        }
        now.add(entry);
        self.shared.changed.notify_all();
    }

    /// Gone from the file too, not only from the list.
    pub fn delete(&self, ids: &[u64]) {
        let mut now = self.shared.now();
        let before = now.entries.len();
        now.entries.retain(|e| !ids.contains(&e.id));
        if now.entries.len() != before {
            now.todo.rewrite = true;
            self.shared.changed.notify_all();
        }
    }

    /// Puts deleted entries back where they were.
    pub fn restore(&self, entries: &[Entry]) {
        let mut now = self.shared.now();
        for entry in entries {
            now.add(entry.clone());
        }
        self.shared.changed.notify_all();
    }

    /// Takes over the history of the old app, with new ids.
    pub fn import(&self, entries: &[Entry]) {
        let mut now = self.shared.now();
        for entry in entries.iter().rev() {
            let id = now.next_id;
            now.add(Entry { id, ..entry.clone() });
        }
        self.shared.changed.notify_all();
    }

    /// Waits until the disk has everything, or until it is clear that it cannot. Call it before the process ends
    /// without dropping the store. False when something is not saved.
    pub fn flush(&self) -> bool {
        let mut now = self.shared.now();
        while now.busy || (!now.todo.is_empty() && now.trouble.is_none()) {
            now = self.shared.changed.wait(now).unwrap_or_else(PoisonError::into_inner);
        }
        now.todo.is_empty()
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        self.shared.now().closing = true;
        self.shared.changed.notify_all();
        if let Some(writer) = self.writer.take() {
            let _ = writer.join();
        }
    }
}

impl Now {
    fn add(&mut self, entry: Entry) {
        self.next_id = self.next_id.max(entry.id.saturating_add(1));
        if let Some(same) = self.entries.iter_mut().find(|e| e.id == entry.id) {
            if *same != entry {
                *same = entry;
                self.todo.rewrite = true;
            }
            return;
        }
        let place = self.entries.partition_point(|e| (e.at, e.id) > (entry.at, entry.id));
        self.entries.insert(place, entry.clone());
        self.todo.append.push(entry);
    }
}

impl Shared {
    /// A panic somewhere else must not cost the history.
    fn now(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn write_until_closed(&self) {
        let mut draft_written: Option<Instant> = None;
        let mut draft_safe: Option<Instant> = None;
        loop {
            let mut now = self.now();
            while now.todo.is_empty() && !now.closing {
                now = self.changed.wait(now).unwrap_or_else(PoisonError::into_inner);
            }
            if now.todo.is_empty() {
                return;
            }
            // A growing draft waits for its turn. Everything else goes at once.
            let only_draft = now.draft.is_some() && !now.todo.settings && !now.todo.rewrite && now.todo.append.is_empty();
            if let Some(wait) = draft_written.and_then(|at| DRAFT_PAUSE.checked_sub(at.elapsed())).filter(|_| only_draft && !now.closing) {
                drop(self.changed.wait_timeout(now, wait));
                continue;
            }

            let mut todo = std::mem::take(&mut now.todo);
            // Deleted before it was ever written: it must not reach the file.
            todo.append.retain(|new| now.entries.iter().any(|e| e.id == new.id));
            let settings = todo.settings.then(|| now.settings.clone());
            let all = todo.rewrite.then(|| (now.next_id, now.entries.clone()));
            let draft = todo.draft.then(|| now.draft.clone());
            now.busy = true;
            drop(now);

            let mut failed = Todo::default();
            let mut trouble = None;
            let mut check = |result: io::Result<()>| result.map_err(|e| trouble = Some(e.to_string())).is_err();
            if let Some(settings) = settings {
                failed.settings = check(self.save_settings(&settings));
            }
            // A failed append may have left half a line, so the next try writes the whole file.
            failed.rewrite = match all {
                Some((next_id, entries)) => check(self.rewrite(next_id, &entries)),
                None if todo.append.is_empty() => false,
                None => check(self.append(&todo.append)),
            };
            match draft {
                Some(Some(draft)) => {
                    let safe = draft_safe.is_none_or(|at| at.elapsed() > DRAFT_SAFE);
                    failed.draft = check(write_draft(&self.files.draft, &draft, safe));
                    draft_written = Some(Instant::now());
                    if safe {
                        draft_safe = draft_written;
                    }
                }
                // The draft is the only copy until the history has the entry.
                Some(None) if failed.rewrite => failed.draft = true,
                Some(None) => failed.draft = check(disk::remove(&self.files.draft)),
                None => {}
            }

            let mut now = self.now();
            now.busy = false;
            now.todo.settings |= failed.settings;
            now.todo.rewrite |= failed.rewrite;
            now.todo.draft |= failed.draft;
            if let Some(why) = &trouble {
                log::error!("could not save: {why}");
            }
            let wait = trouble.is_some();
            now.trouble = trouble;
            self.changed.notify_all();
            if wait {
                if now.closing {
                    return;
                }
                drop(self.changed.wait_timeout_while(now, TRY_AGAIN, |now| !now.closing));
            }
        }
    }

    fn save_settings(&self, settings: &Settings) -> io::Result<()> {
        let mut text = serde_json::to_vec_pretty(settings)?;
        text.push(b'\n');
        disk::replace(&self.files.settings, &text, true)
    }

    fn append(&self, entries: &[Entry]) -> io::Result<()> {
        let mut file = disk::private_file().append(true).open(&self.files.history)?;
        file.write_all(&lines(entries.iter())?)?;
        file.sync_all()
    }

    /// Oldest first, as if it had been appended all along.
    fn rewrite(&self, next_id: u64, entries: &[Entry]) -> io::Result<()> {
        let mut text = serde_json::to_vec(&read::Header { next_id })?;
        text.push(b'\n');
        text.extend(lines(entries.iter().rev())?);
        disk::replace(&self.files.history, &text, true)
    }
}

fn lines<'a>(entries: impl Iterator<Item = &'a Entry>) -> io::Result<Vec<u8>> {
    let mut text = Vec::new();
    for entry in entries {
        serde_json::to_writer(&mut text, entry)?;
        text.push(b'\n');
    }
    Ok(text)
}

fn write_draft(path: &Path, draft: &Entry, safe: bool) -> io::Result<()> {
    disk::replace(path, &serde_json::to_vec(draft)?, safe)
}

#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;
