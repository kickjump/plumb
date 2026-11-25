//! Runs the pinned `LeptosKit` CLI. Implemented by the foundation task.

use std::process::ExitCode;

/// Reports that the task is not implemented yet.
pub fn run(_args: &[String]) -> ExitCode {
	eprintln!("cargo xtask lk is not implemented yet");
	ExitCode::from(2)
}
