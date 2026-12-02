//! A multi-stage progress display: one overall bar plus a ✓/✗ line per stage.
//!
//! ```text
//! ✓ Prepare batch target
//! ✓ Start USB capture
//! ✗ SCSI VPD query
//! ⠋ Batch 3/12 stages · Mount and unmount 00:00:04
//!   ⠋ Writing [██████████░░░░░░] 61% 00:00:02      <- nested engine bar
//! ```

use anyhow::Result;
use indicatif::{MultiProgress, ProgressBar, ProgressStyle};

use super::progress::{self, ProgressDisplay};

pub struct Checklist {
    /// Overall bar; its position counts *attempted* stages, failures included,
    /// so it reflects how much of the run actually happened.
    bar: ProgressBar,
    /// Engines running inside a stage add their own bars to this group, so
    /// they render below the checklist instead of fighting over the terminal.
    group: MultiProgress,
    /// Expected number of stages. Kept here because a hidden bar has no length.
    total: u64,
}

impl Checklist {
    /// Create a checklist expecting `total` stages.
    pub fn new(total: u64, label: &str, quiet: bool) -> Self {
        let group = progress::group(quiet);
        let bar = ProgressDisplay::Group(&group).bar(total, label);
        bar.set_style(
            ProgressStyle::with_template(
                "{spinner:.cyan} Batch {pos}/{len} stages · {msg} {elapsed_precise}",
            )
            .expect("valid checklist template"),
        );
        Self { bar, group, total }
    }

    /// Where engines running inside a stage should draw their own bars.
    pub fn display(&self) -> ProgressDisplay<'_> {
        ProgressDisplay::Group(&self.group)
    }

    /// Run `work` as a named stage and record whether it succeeded.
    pub fn stage<T>(&self, label: &str, work: impl FnOnce() -> Result<T>) -> Result<T> {
        self.bar.set_message(label.to_owned());
        let result = work();
        self.record(label, result.is_ok());
        result
    }

    /// Record the outcome of a stage that was not run through [`Self::stage`],
    /// e.g. when success is decided by more than a single `Result`.
    pub fn record(&self, label: &str, passed: bool) {
        let mark = if passed { "✓" } else { "✗" };
        self.bar.println(format!("{mark} {label}"));
        self.bar.inc(1);
    }

    /// Update the current activity without completing a stage.
    pub fn set_message(&self, message: &str) {
        self.bar.set_message(message.to_owned());
    }

    /// Temporarily hide the bars, e.g. to ask the user a question on stderr.
    pub fn suspend<R>(&self, f: impl FnOnce() -> R) -> R {
        self.bar.suspend(f)
    }

    /// Report how many stages never ran (an earlier one failed) and clear the
    /// bars from the terminal.
    pub fn finish(self) {
        let skipped = self.total.saturating_sub(self.bar.position());
        if skipped > 0 {
            self.bar.println(format!("– {skipped} stages skipped"));
        }
        self.bar.finish_and_clear();
    }
}
