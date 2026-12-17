//! What the user chose. Saved as one small file.

use crate::{MicChoice, Shortcut};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub shortcut: Shortcut,
    pub trigger: Trigger,
    /// Type the words while they are being said, not after.
    pub live: bool,
    pub cleanup: Cleanup,
    /// Two letter code such as "en". `None` lets the model find out.
    pub language: Option<String>,
    pub mic: MicChoice,
    /// A soft tick at the start and at the end.
    pub sounds: bool,
    pub start_at_login: bool,
    pub keep: Keep,
    /// The id of the speech model in use.
    pub model: Option<String>,
    /// Names and special words, so that they are spelled right.
    pub words: Vec<String>,
    /// Said this, write that.
    pub replacements: Vec<Replacement>,
    /// How large everything is, 1.0 is the design size. `None` until the user picks one with cmd + or cmd -:
    /// then the app chooses for the display it opens on. Saved under a new name, because the old `zoom`
    /// was 1.0 for everybody and would read as a choice.
    #[serde(rename = "scale")]
    pub zoom: Option<f32>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            shortcut: Shortcut::default(),
            trigger: Trigger::Hold,
            live: true,
            cleanup: Cleanup::Light,
            language: None,
            mic: MicChoice::SameAsMac,
            sounds: true,
            start_at_login: false,
            keep: Keep::Everything,
            model: None,
            words: Vec::new(),
            replacements: Vec::new(),
            zoom: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Trigger {
    /// Talk while the key is down.
    #[default]
    Hold,
    /// Press once to start, press again to stop.
    Press,
}

/// How much is tidied. No level ever swaps a word for another one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Cleanup {
    /// Exactly what was heard.
    Off,
    /// Without "um" and words said twice.
    #[default]
    Light,
    /// Also without "you know", "I mean" and "like" where they only fill a pause.
    Full,
}

/// How much history stays.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Keep {
    Last(u32),
    #[default]
    Everything,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Replacement {
    pub said: String,
    pub write: String,
}
