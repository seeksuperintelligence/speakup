//! The models people can download. Every file is pinned to one revision and checked by its SHA-256.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModelInfo {
    /// Stable, and also the name of the file on disk without its ending.
    pub id: &'static str,
    pub name: &'static str,
    /// What it is good at, in a few plain words, for its card.
    pub about: &'static str,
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
    /// Seconds from the end of speech to the finished text. Measured as the median over short clips on one
    /// Mac (an M3 Pro), so other Macs and longer sentences will differ. No screen shows it yet.
    pub wait: f32,
    /// Words it gets right out of 100 on LibriSpeech test-clean (clear English speech), for this very file:
    /// 100 minus the word error rate that transcribe.cpp publishes in `docs/models/<model>.md`.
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
    /// The connection dropped, and the download tries again by itself soon.
    Waiting { done: u64 },
    /// Everything is here and the SHA-256 is being computed.
    Checking,
    Ready,
    Failed { done: u64, why: String },
}

pub fn find(id: &str) -> Option<&'static ModelInfo> {
    CATALOG.iter().find(|m| m.id == id)
}

const EN: &[&str] = &["en"];
/// The same 14 for both Cohere models.
const COHERE: &[&str] = &["en", "ar", "de", "el", "es", "fr", "it", "ja", "ko", "nl", "pl", "pt", "vi", "zh"];
const EUROPE: &[&str] = &[
    "en", "bg", "cs", "da", "de", "el", "es", "et", "fi", "fr", "hr", "hu", "it", "lt", "lv", "mt", "nl", "pl", "pt", "ro", "ru", "sk", "sl",
    "sv", "uk",
];
const WHISPER: &[&str] = &[
    "en", "af", "am", "ar", "as", "az", "ba", "be", "bg", "bn", "bo", "br", "bs", "ca", "cs", "cy", "da", "de", "el", "es", "et", "eu", "fa",
    "fi", "fil", "fo", "fr", "gl", "gu", "ha", "haw", "he", "hi", "hr", "ht", "hu", "hy", "id", "is", "it", "ja", "jv", "ka", "kk", "km", "kn",
    "ko", "la", "lb", "ln", "lo", "lt", "lv", "mg", "mi", "mk", "ml", "mn", "mr", "ms", "mt", "my", "nb", "ne", "nl", "nn", "oc", "pa", "pl",
    "ps", "pt", "ro", "ru", "sa", "sd", "si", "sk", "sl", "sn", "so", "sq", "sr", "su", "sv", "sw", "ta", "te", "tg", "th", "tk", "tr", "tt",
    "uk", "ur", "uz", "vi", "yi", "yo", "yue", "zh",
];

/// In the order they are shown, from small to large. `right` comes from the published word error rates, `wait` is measured (see its comment).
pub static CATALOG: &[ModelInfo] = &[
    ModelInfo {
        id: "parakeet-unified-en-0.6b-Q4_K_M",
        name: "Parakeet Unified",
        about: "Types while you speak",
        repo: "handy-computer/parakeet-unified-en-0.6b-gguf",
        file: "parakeet-unified-en-0.6b-Q4_K_M.gguf",
        revision: "843b1b175ace04f5a89d379c79e2518c0d065b25",
        bytes: 477_274_496,
        sha256: "a8bf3de2b393bd14ead5a858c3748d5e3b07a20fdeabdd3b498fba4f463fa929",
        languages: EN,
        live: true,
        wait: 0.289,
        right: 98.38,
        license: "NVIDIA Open Model License",
    },
    ModelInfo {
        id: "cohere-transcribe-2.0-nano-Q8_0",
        name: "Cohere Nano",
        about: "Quick, in 14 languages",
        repo: "handy-computer/cohere-transcribe-2.0-nano-gguf",
        file: "cohere-transcribe-2.0-nano-Q8_0.gguf",
        revision: "e964315c3683c5c767418452ccce0819f455ac11",
        bytes: 527_797_280,
        sha256: "2afb16bce03e75f2c25aefc3dbc0eaba8734a98a6ddb3bba50147d6b6fcbcd89",
        languages: COHERE,
        live: false,
        wait: 0.105,
        right: 98.41,
        license: "Apache 2.0",
    },
    ModelInfo {
        id: "nemotron-labs-unified-asr-0.6b-Q8_0",
        name: "Nemotron Unified",
        about: "Types while you speak, 25 languages",
        repo: "handy-computer/nemotron-labs-unified-asr-0.6b-gguf",
        file: "nemotron-labs-unified-asr-0.6b-Q8_0.gguf",
        revision: "b4e9896606dea32ab54d35ad8751e54864fb1af2",
        bytes: 740_361_088,
        sha256: "53af479a0b724cf53a4c60931bac1808f5cee6d3c0fe52bbd29a310ad8fd662c",
        languages: EUROPE,
        live: true,
        wait: 0.294,
        right: 98.31,
        license: "OpenMDW 1.1",
    },
    ModelInfo {
        id: "whisper-large-v3-turbo-Q8_0",
        name: "Whisper Turbo",
        about: "Knows 100 languages",
        repo: "handy-computer/whisper-large-v3-turbo-gguf",
        file: "whisper-large-v3-turbo-Q8_0.gguf",
        revision: "18ada752005f5fddef499256f9a458d0b37a203a",
        bytes: 886_381_728,
        sha256: "257aa7ec9121c22c167d5e2c49e3e76b4ba0e6e27ebc13074eba0a80f8190220",
        languages: WHISPER,
        live: false,
        wait: 1.351,
        right: 97.99,
        license: "MIT",
    },
    ModelInfo {
        id: "cohere-transcribe-2.0-Q4_K_M",
        name: "Cohere Large",
        about: "The fewest mistakes, 14 languages",
        repo: "handy-computer/cohere-transcribe-2.0-gguf",
        file: "cohere-transcribe-2.0-Q4_K_M.gguf",
        revision: "c5ee570b152bafdede71a08da15a10526d889209",
        bytes: 1_404_711_296,
        sha256: "27ce7f9d9a69bf00353e8d69a17a4a79f070fad993a3e836ab76514589da8890",
        languages: COHERE,
        live: false,
        wait: 0.367,
        right: 98.62,
        license: "Apache 2.0",
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_model_has_a_measured_wait() {
        for m in CATALOG {
            assert!(m.wait > 0. && m.wait < 10., "{} has wait {}", m.name, m.wait);
        }
    }
}
