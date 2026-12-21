pub mod app;
pub mod cli;
pub mod diff;
pub mod term;
pub mod ui;

use std::io::{self, IsTerminal};
use std::path::Path;

pub use cli::{Command, USAGE, parse_args};

use crate::app::AppState;
use crate::diff::{DiffReport, FileData};

/// Load both binary files and launch the interactive viewer (or print a static frame if non-TTY).
pub fn run_diff(left: &Path, right: &Path) -> Result<(), String> {
    let left_data = FileData::from_path(left)
        .map_err(|e| format!("failed to read '{}': {e}", left.display()))?;
    let right_data = FileData::from_path(right)
        .map_err(|e| format!("failed to read '{}': {e}", right.display()))?;

    let report = DiffReport::compute(left_data, right_data);
    let mut state = AppState::new(report);

    if io::stdin().is_terminal() && io::stdout().is_terminal() {
        term::run_interactive(&mut state).map_err(|e| format!("terminal error: {e}"))?;
    } else {
        let (width, height) = term::query_terminal_size();
        println!("{}", ui::render_frame(&mut state, width, height));
    }

    Ok(())
}
