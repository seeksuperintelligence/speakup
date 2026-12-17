//! The models people can download. Every file is pinned to one revision and checked by its SHA-256.

/// What a model is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Speech,
    /// A small language model that tidies punctuation when a dictation ends. Optional.
    Cleanup,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModelInfo {
    /// Stable, and also the name of the file on disk without its ending.
    pub id: &'static str,
    pub name: &'static str,
    /// One short sentence in plain words.
    pub about: &'static str,
    pub kind: Kind,
    /// For example "handy-computer/parakeet-unified-en-0.6b-gguf".
    pub repo: &'static str,
    pub file: &'static str,
    /// The commit of the repository the size and the hash belong to.
    pub revision: &'static str,
    pub bytes: u64,
    pub sha256: &'static str,
    /// Two letter codes. Empty means that it does not matter.
    pub languages: &'static [&'static str],
    /// The model itself types as you talk. The others are asked again and again instead.
    pub live: bool,
    /// Seconds from letting go of the key to the finished text, for a sentence of ten seconds on an M3 Pro.
    pub wait: f32,
    /// Words it gets right out of 100, measured by us on the same recordings for every model.
    pub right: f32,
    pub license: &'static str,
}

impl ModelInfo {
    /// The page on Hugging Face.
    pub fn page(&self) -> String {
        format!("https://huggingface.co/{}", self.repo)
    }
    /// The file itself.
    pub fn url(&self) -> String {
        format!("https://huggingface.co/{}/resolve/{}/{}", self.repo, self.revision, self.file)
    }
}

/// Where a model is on its way to this Mac.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum ModelState {
    #[default]
    Absent,
    /// `speed` is in bytes per second, 0 while it is not known yet.
    Downloading { done: u64, speed: u64 },
    Paused { done: u64 },
    /// Everything is here and the SHA-256 is being computed.
    Checking,
    Ready,
    Failed { done: u64, why: String },
}

pub fn find(id: &str) -> Option<&'static ModelInfo> {
    CATALOG.iter().find(|m| m.id == id)
}

const EN: &[&str] = &["en"];
const EUROPE: &[&str] = &[
    "bg", "hr", "cs", "da", "nl", "en", "et", "fi", "fr", "de", "el", "hu", "it", "lv", "lt", "mt", "pl", "pt", "ro", "sk", "sl", "es", "sv",
    "ru", "uk",
];

/// In the order they are shown: the best place to start first, then from small to large.
/// TODO(catalog): sizes, hashes, revisions and measured numbers.
pub static CATALOG: &[ModelInfo] = &[
    ModelInfo {
        id: "parakeet-unified-en-0.6b-q4",
        name: "Parakeet Unified",
        about: "Types as you talk. The best place to start.",
        kind: Kind::Speech,
        repo: "handy-computer/parakeet-unified-en-0.6b-gguf",
        file: "parakeet-unified-en-0.6b-Q4_K_M.gguf",
        revision: "main",
        bytes: 477_000_000,
        sha256: "",
        languages: EN,
        live: true,
        wait: 0.1,
        right: 94.,
        license: "CC BY 4.0",
    },
    ModelInfo {
        id: "parakeet-ultra-q4",
        name: "Parakeet Ultra",
        about: "Very fast and accurate across Europe.",
        kind: Kind::Speech,
        repo: "handy-computer/parakeet-ultra-gguf",
        file: "parakeet-ultra-Q4_K_M.gguf",
        revision: "main",
        bytes: 486_300_000,
        sha256: "c69b7a5f9071a7afd8a1818ef7ae542c386c4b01ed0cac380c19a99947646bf9",
        languages: EUROPE,
        live: false,
        wait: 0.2,
        right: 94.,
        license: "CC BY 4.0",
    },
];
