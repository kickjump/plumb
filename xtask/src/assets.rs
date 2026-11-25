//! Fetches and prepares the globe's base imagery. Implemented by the globe task.

use std::process::ExitCode;

/// Reports that the task is not implemented yet.
pub fn run(_args: &[String]) -> ExitCode {
	eprintln!("cargo xtask assets is not implemented yet");
	ExitCode::from(2)
}
