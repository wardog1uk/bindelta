use std::process::ExitCode;

use bindelta::{Command, USAGE, parse_args};

fn main() -> ExitCode {
    match parse_args(std::env::args_os()) {
        Ok(Command::Help) => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        Ok(Command::Version) => {
            println!("{} {}", env!("CARGO_PKG_NAME"), env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Ok(Command::Diff { left, right }) => {
            println!(
                "bindelta: comparing '{}' and '{}' (not yet implemented)",
                left.display(),
                right.display()
            );
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("error: {err}\n\n{USAGE}");
            ExitCode::FAILURE
        }
    }
}
