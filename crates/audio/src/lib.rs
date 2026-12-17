//! The microphone: which inputs the Mac has, their sound as 16 kHz mono, and their levels.
//!
//! Everything goes straight to CoreAudio. Opening an input here never changes the Mac's own setting, and the
//! sound is only ever handed to the caller, never written anywhere.

mod convert;
mod device;
mod level;
mod listen;
mod meters;
mod mix;
mod property;
mod recording;
mod resample;
mod stream;

pub use device::inputs;
pub use level::loudness;
pub use listen::Watch;
pub use meters::Meters;
pub use recording::{Event, Recording};
