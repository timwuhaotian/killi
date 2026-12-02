//! Pair mode (`/pair`): a mentor model plans and reviews, an executor model carries out
//! the work. Each role is an agent of its own with its own history: the mentor keeps the full
//! picture (the task plus every executor report), the executor keeps its own work plus the
//! mentor's instructions. The session's own history is untouched; the pair shows in the same
//! transcript and keeps its own logs.

use super::*;

mod control;
mod drive;
mod prompts;
mod types;

pub use types::*;
#[cfg(test)]
pub use prompts::*;

#[cfg(test)]
mod tests;
