//! What a changed setting does, and what moves over from the old app.

use super::{Happened, Live};
use crate::state::{Deleted, Engine as EngineState, State};
use speakup_core::{Cleanup, Keep, ModelState, Settings, Trigger};
use speakup_mac::login;
use speakup_speech::{Speech, Wishes};
use speakup_store::{self as store, Store};
use std::{path::Path, time::Duration};

/// Shortcut and history of the app this one replaces. It only reads there.
pub fn import(store: &Store, settings: &mut Settings) {
    let Some(home) = std::env::var_os("HOME") else { return };
    let Some(old) = store::import_old(Path::new(&home)) else { return };
    if let Some(shortcut) = old.shortcut {
        settings.shortcut = shortcut;
    }
    settings.trigger = if old.hold { Trigger::Hold } else { Trigger::Press };
    log::info!("took over {} dictations from the old app", old.history.len());
    store.import(&old.history);
}

impl Live {
    pub(super) fn apply(&mut self, before: &Settings, state: &mut State) {
        let now = state.settings.clone();
        if now.shortcut != before.shortcut
            && let Some(keys) = &self.keys
        {
            keys.set_shortcut(now.shortcut.clone());
        }
        if now.language != before.language || now.words != before.words || now.cleanup != before.cleanup {
            self.wish(state);
        }
        if now.model != before.model {
            self.load(state);
        }
        if now.start_at_login != before.start_at_login
            && let Err(error) = login::set(now.start_at_login)
        {
            log::warn!("start at login: {error:#}");
            state.settings.start_at_login = login::is_on();
        }
        if now.keep != before.keep {
            self.lowered(before.keep, state);
        }
        if now.mic != before.mic && self.meters.is_some() {
            self.watch_mics(true, state);
        }
        self.save(state);
    }

    pub(super) fn save(&self, state: &State) {
        if let Err(error) = self.store.save_settings(&state.settings) {
            log::error!("the settings could not be saved: {error:#}");
        }
    }

    /// Keep history was set lower: what is over the new limit goes, with "Undo" in the footer.
    fn lowered(&mut self, before: Keep, state: &mut State) {
        // The same choice the screen shows, never a number it cannot show.
        let Keep::Last(limit) = state.settings.keep.offered() else { return };
        if state.history.len() <= limit as usize {
            return;
        }
        let gone = state.history.split_off(limit as usize);
        self.store.delete(&gone.iter().map(|entry| entry.id).collect::<Vec<_>>());
        Deleted::put_aside(&mut state.deleted, gone, Some(before));
    }

    /// Deletes what is over the limit after a new dictation, the oldest first, as the setting says.
    pub(super) fn shorten(&mut self, state: &mut State) {
        // The same choice the screen shows, never a number it cannot show.
        let Keep::Last(limit) = state.settings.keep.offered() else { return };
        let gone: Vec<u64> = state.history.iter().skip(limit as usize).map(|entry| entry.id).collect();
        if !gone.is_empty() {
            self.store.delete(&gone);
            state.history.truncate(limit as usize);
        }
    }

    /// Tells the engine about language and special words.
    pub(super) fn wish(&self, state: &State) {
        self.engine.wishes(Wishes {
            language: state.settings.language.clone(),
            vocabulary: state.settings.words.clone(),
            drop_fillers: state.settings.cleanup != Cleanup::Off,
        });
    }

    /// Loads the chosen model. If there is none, the first one on this Mac will do.
    pub(super) fn load(&mut self, state: &mut State) {
        if state.in_use().is_none() {
            let here = state.models.iter().find(|m| m.state == ModelState::Ready);
            state.settings.model = here.map(|m| m.info.id.to_string()).or(state.settings.model.take());
        }
        match state.in_use().map(|model| model.info.id) {
            Some(id) => {
                state.engine = EngineState::Loading;
                self.engine.load(&self.downloads.path(id));
            }
            None => {
                state.engine = EngineState::Empty;
                self.engine.unload();
            }
        }
    }

    /// "Use", a click on a row, or "Try again" on a model the engine could not run. The backend is out of
    /// the state while it acts, so `State::change` would not reach it: the setting is applied here.
    pub(super) fn use_model(&mut self, id: &'static str, state: &mut State) {
        let before = state.settings.clone();
        state.settings.model = Some(id.into());
        if before.model == state.settings.model {
            // The same model again only makes sense after it failed: load it once more. The one already
            // loaded or loading stays as it is, or the engine would say a second time that it is ready.
            if matches!(state.engine, EngineState::Failed(_) | EngineState::Empty) {
                self.load(state);
            }
        } else {
            self.apply(&before, state);
        }
    }

    pub(super) fn remove_model(&mut self, id: &'static str, state: &mut State) {
        let in_use = state.in_use().is_some_and(|model| model.info.id == id);
        if in_use {
            self.engine.unload();
        }
        self.downloads.remove(id);
        self.set_model(id, ModelState::Absent, state);
        if in_use {
            state.settings.model = None;
            self.load(state);
            self.save(state);
        }
        self.look_at_disk();
    }

    pub(super) fn downloaded(&mut self, id: &'static str, to: ModelState, state: &mut State) {
        let ready = to == ModelState::Ready;
        if let ModelState::Failed { why, .. } = &to {
            log::warn!("download of {id}: {why}");
        }
        self.set_model(id, to, state);
        if ready {
            // The first model is the one to use. A later one waits until it is chosen.
            if state.in_use().is_none() || state.settings.model.as_deref() == Some(id) {
                state.settings.model = Some(id.into());
                self.load(state);
                self.save(state);
            }
            self.look_at_disk();
        }
    }

    fn set_model(&self, id: &str, to: ModelState, state: &mut State) {
        if let Some(model) = state.models.iter_mut().find(|model| model.info.id == id) {
            model.state = to;
        }
    }

    /// A row that says "Needs 1.4 GB, 900 MB free" has nothing to click, and the user makes room in the
    /// Finder, so while one does, the space is measured again every few seconds. It costs next to nothing.
    pub(super) fn measured(&mut self, bytes: u64, state: &mut State) {
        state.free_bytes = bytes;
        let no_room = state.models.iter().any(|m| m.state == ModelState::Absent && m.info.bytes > bytes);
        if no_room && !self.disk_later {
            self.disk_later = true;
            self.later(Duration::from_secs(3), Happened::LookAtDisk);
        }
    }

    pub(super) fn look_at_disk(&self) {
        let dir = self.models_dir.clone();
        self.reports.after(move || Happened::FreeBytes(store::free_bytes(&dir)));
    }
}
