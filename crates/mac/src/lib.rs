//! Everything SpeakUp asks of macOS: hearing the shortcut, typing the words, permissions, sounds,
//! starting at login. The rest of the app never talks to the system about these.

pub mod apps;
pub mod keys;
pub mod login;
pub mod permissions;
pub mod sounds;
pub mod typist;

mod ax;
mod post;
mod text;
