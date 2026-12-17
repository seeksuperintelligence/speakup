//! The data every part of SpeakUp shares: settings, models, history, microphones.
//! Plain values only. Nothing here talks to the system.

pub mod catalog;
pub mod history;
pub mod mic;
pub mod settings;
pub mod shortcut;

pub use catalog::{ModelInfo, ModelState};
pub use history::Entry;
pub use mic::{Connection, Mic, MicChoice};
pub use settings::{Cleanup, Keep, Look, Replacement, Settings, Trigger};
pub use shortcut::{Mods, Shortcut};
