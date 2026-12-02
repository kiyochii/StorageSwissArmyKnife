//! Progress bars and spinners, drawn on stderr with `indicatif`.

use std::io::IsTerminal;
use std::time::Duration;

use anyhow::Result;
use indicatif::{MultiProgress, ProgressBar, ProgressDrawTarget, ProgressStyle};

/// Redraw interval for spinners, so they keep moving during long syscalls.
const TICK: Duration = Duration::from_millis(120);

/// Where a long-running operation should draw its progress bar.
///
/// Engines (benchmarks, integrity check, mount loop) take one of these instead
/// of a `quiet` flag so they can run either on their own or nested under the
/// batch checklist, without knowing which.
#[derive(Clone, Copy)]
pub enum ProgressDisplay<'a> {
    /// A standalone command: draw a top-level bar unless `quiet`.
    Standalone { quiet: bool },
    /// Draw below the other bars of a group (used by the batch checklist).
    Group(&'a MultiProgress),
}

/// `true` means quiet, so engines can still be called with a plain `bool`.
impl From<bool> for ProgressDisplay<'_> {
    fn from(quiet: bool) -> Self {
        Self::Standalone { quiet }
    }
}

impl ProgressDisplay<'_> {
    /// Create a bar for `total` units (bytes, files or iterations).
    ///
    /// Returns a hidden bar when nothing should be drawn, so callers can update
    /// it unconditionally. Callers are expected to `finish_and_clear` it.
    pub fn bar(self, total: u64, label: &str) -> ProgressBar {
        let bar = match self {
            Self::Standalone { quiet } if !visible(quiet) => return ProgressBar::hidden(),
            Self::Standalone { .. } => ProgressBar::new(total),
            Self::Group(group) if group.is_hidden() => return ProgressBar::hidden(),
            Self::Group(group) => group.add(ProgressBar::new(total)),
        };
        bar.set_style(
            ProgressStyle::with_template(
                "{spinner:.cyan} {msg} [{bar:32.cyan/blue}] {percent}% {elapsed_precise}",
            )
            .expect("valid progress template"),
        );
        bar.set_message(label.to_owned());
        bar.enable_steady_tick(TICK);
        bar
    }
}

/// Run `work` while showing an indeterminate spinner labelled `label`.
///
/// For operations without a measurable total, such as waiting on udev or an
/// external tool. The spinner is cleared whether `work` succeeds or fails.
pub fn while_working<T>(label: &str, quiet: bool, work: impl FnOnce() -> Result<T>) -> Result<T> {
    let spinner = spinner(label, quiet);
    let result = work();
    spinner.finish_and_clear();
    result
}

/// A group that nested bars can join; hidden under the same rules as a bar.
pub(crate) fn group(quiet: bool) -> MultiProgress {
    if visible(quiet) {
        MultiProgress::new()
    } else {
        MultiProgress::with_draw_target(ProgressDrawTarget::hidden())
    }
}

/// Draw only for interactive sessions: never under `--json` and never when
/// stderr is redirected to a file or pipe, where escape codes would be noise.
fn visible(quiet: bool) -> bool {
    !quiet && std::io::stderr().is_terminal()
}

fn spinner(label: &str, quiet: bool) -> ProgressBar {
    if !visible(quiet) {
        return ProgressBar::hidden();
    }
    let spinner = ProgressBar::new_spinner();
    spinner.set_style(
        ProgressStyle::with_template("{spinner:.cyan} {msg} {elapsed_precise}")
            .expect("valid activity template")
            // A bouncing marker reads as "busy" without implying a percentage.
            .tick_strings(&[
                "[=    ]", "[ =   ]", "[  =  ]", "[   = ]", "[    =]", "[   = ]", "[  =  ]",
                "[ =   ]",
            ]),
    );
    spinner.set_message(label.to_owned());
    spinner.enable_steady_tick(TICK);
    spinner
}
