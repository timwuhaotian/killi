//! The input: the loop that waits for the next thing, and the keys, pastes and settings
//! that act on it.

mod keys;
mod paste;
mod read;
mod settings;

pub(in crate::tui) use keys::newline_key;
