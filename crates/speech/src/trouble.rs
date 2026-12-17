//! What went wrong, in words for the person who talks, with the next step in it.
use std::io::Read;
use std::path::Path;
use transcribe_cpp as t;

pub const NO_MODEL: &str = "No speech model is chosen yet. Pick one in Models.";
pub const MISSING: &str = "The speech model is not on this Mac anymore. Download it again in Models.";
pub const DAMAGED: &str = "The speech model file is damaged. Delete it in Models and download it again.";
pub const STOPPED: &str = "The speech model stopped. Try again, or choose another one in Models.";
const MEMORY: &str = "There is not enough memory for this speech model. Close some apps, or choose a smaller one in Models.";
const GRAPHICS: &str = "The speech model could not use the graphics chip. Restart SpeakUp and try again.";
const DISK: &str = "SpeakUp could not write its own files. Make some space on the disk and try again.";

/// The library's own message goes to the log.
pub fn sentence(e: &t::Error) -> String {
    log::warn!("speech: {e}");
    match e {
        t::Error::ModelFileNotFound(_) => MISSING,
        t::Error::ModelLoad(_) => DAMAGED,
        t::Error::OutOfMemory(_) => MEMORY,
        t::Error::Backend(_) => GRAPHICS,
        t::Error::Other(m) if m == CANNOT_WRITE => DISK,
        _ => STOPPED,
    }
    .into()
}

pub(crate) const CANNOT_WRITE: &str = "cannot write the speech finder";

/// Looks at the file before the library does, which tells a missing file from a broken one.
pub fn check_file(path: &Path) -> Result<(), String> {
    let mut magic = [0; 4];
    match std::fs::File::open(path) {
        Err(e) => {
            log::warn!("speech: {}: {e}", path.display());
            Err(MISSING.into())
        }
        Ok(mut f) => match f.read_exact(&mut magic) {
            Ok(()) if &magic == b"GGUF" => Ok(()),
            _ => Err(DAMAGED.into()),
        },
    }
}
