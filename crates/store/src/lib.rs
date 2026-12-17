//! Everything SpeakUp keeps on disk: settings, history and downloaded models.

mod disk;
mod lock;
mod read;
mod store;

pub use disk::free_bytes;
pub use lock::{Lock, lock};
pub use store::{Store, over};
