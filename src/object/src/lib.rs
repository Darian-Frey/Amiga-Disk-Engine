//! Object model — files, directories, links, comments, protection bits, datestamps.
//!
//! The neutral representation the UI and catalogue consume. Undelete and salvage
//! operate here (F-012).
//!
//! Content signatures (F-020) live here: recognising what bytes *are*, as
//! distinct from what a directory entry calls them.

pub mod amos;
pub mod anim;
pub mod annotations;
pub mod catalog;
pub mod datatype;
pub mod decoded;
pub mod explain;
#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::panic,
    clippy::too_many_lines,
    clippy::nonminimal_bool,
    reason = "a test module over every opcode word"
)]
mod explain_audit;
pub mod export;
pub mod find;
pub mod flow;
pub mod font;
pub mod ftxt;
pub mod graph;
pub mod hardware;
pub mod hunk;
pub mod icon;
pub mod iffprefs;
pub mod ilbm;
pub mod keymap;
pub mod listing;
pub mod lvo;
pub mod m68k;
pub mod prefs;
pub mod printer;
pub mod program;
pub mod replay;
pub mod signature;
pub mod smus;
pub mod svx;
pub mod tracker;
