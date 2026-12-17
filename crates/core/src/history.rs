//! One thing the user said.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// Grows with every dictation and is never used twice.
    pub id: u64,
    /// Seconds since 1970, UTC.
    pub at: i64,
    /// What was typed.
    pub text: String,
    /// What the model heard, before the cleanup. Empty when it is the same.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub heard: String,
    /// The app the words went to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
    pub seconds: f32,
    /// The id of the speech model.
    #[serde(default)]
    pub model: String,
    /// How loud it was over time, 0 to 255: the small waveform next to the time.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub levels: Vec<u8>,
}

impl Entry {
    pub fn words(&self) -> usize {
        self.text.split_whitespace().count()
    }
}
