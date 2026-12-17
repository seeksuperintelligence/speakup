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

/// Gives this thread the priority of the user interface. The keyboard of the whole Mac waits for the
/// shortcut thread, and macOS switches the shortcut off when the answer comes late on a busy Mac.
fn in_a_hurry() {
    unsafe extern "C" {
        fn pthread_set_qos_class_self_np(class: u32, relative: i32) -> i32;
    }
    const USER_INTERACTIVE: u32 = 0x21;
    unsafe { pthread_set_qos_class_self_np(USER_INTERACTIVE, 0) };
}

#[cfg(test)]
mod real;
