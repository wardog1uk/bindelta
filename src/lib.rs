pub mod cli;
pub mod diff;
pub mod term;
pub mod viewer;

use std::io::{self, IsTerminal};
use std::path::Path;

pub use cli::{Command, USAGE, parse_args};

use crate::diff::{DiffReport, FileData};
use crate::viewer::Viewer;

/// Load both binary files and launch the interactive viewer (or print a static frame if non-TTY).
pub fn run_diff(left: &Path, right: &Path) -> Result<(), String> {
    let left_data = FileData::from_path(left)
        .map_err(|e| format!("failed to read '{}': {e}", left.display()))?;
    let right_data = FileData::from_path(right)
        .map_err(|e| format!("failed to read '{}': {e}", right.display()))?;

    let report = DiffReport::compute(left_data, right_data);
    let (width, height) = term::query_terminal_size();

    if io::stdin().is_terminal() && io::stdout().is_terminal() {
        let mut viewer = Viewer::new(report, width, height);
        term::run_session(&mut viewer).map_err(|e| format!("terminal error: {e}"))?;
    } else {
        let viewer = Viewer::new(report, width, height);
        println!("{}", viewer.render_frame());
    }

    Ok(())
}
