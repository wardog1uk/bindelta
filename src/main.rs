use std::process::ExitCode;

use bindelta::{Command, format_usage, parse_args, run_diff};

fn main() -> ExitCode {
    match parse_args(std::env::args_os()) {
        Ok(Command::Help { program }) => {
            println!("{}", format_usage(&program));
            ExitCode::SUCCESS
        }
        Ok(Command::Version) => {
            println!("{} {}", env!("CARGO_PKG_NAME"), env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Ok(Command::Diff { left, right }) => match run_diff(&left, &right) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("error: {err}");
                ExitCode::FAILURE
            }
        },
        Err(err) => {
            eprintln!("{err}");
            ExitCode::FAILURE
        }
    }
}
