//! Speech to text on this Mac: one thread that owns the model, takes sound and gives back words.
//!
//! Start with [`Engine::start`]. Words come as [`Event::Text`], and what came once never changes.
pub mod agree;
mod answers;
pub mod engine;
pub mod profile;
pub mod redecode;
pub mod sound;
pub mod take;
pub mod trouble;
pub mod vad;
pub mod words;

pub use engine::{Config, Engine, Event, Speech, TakeId};
pub use profile::Wishes;
