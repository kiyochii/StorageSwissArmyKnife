//! Everything shown in the terminal: progress indicators and human-readable
//! reports.
//!
//! Progress goes to **stderr** and is hidden when stderr is not a terminal or
//! when `--json` is set, so stdout always carries exactly one report that can
//! be piped or parsed. Files written to disk live in [`crate::output`].

pub mod checklist;
pub mod console;
pub mod format;
pub mod progress;

pub use checklist::Checklist;
pub use progress::{ProgressDisplay, while_working};
