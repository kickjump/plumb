//! Validates one or more case files with the production explainer renderer.

use std::ffi::OsStr;
use std::fs::File;
use std::io::Read;
use std::process::ExitCode;

use plumb_shared::case::CASE_JSON_LIMIT;
use plumb_shared::case::CaseDocument;

fn main() -> ExitCode {
	let mut paths = std::env::args_os().skip(1).peekable();
	if paths.peek().is_none() {
		eprintln!("usage: validate-case <case.json>...");
		return ExitCode::FAILURE;
	}

	let mut exit = ExitCode::SUCCESS;
	for path in paths {
		if let Err(error) = validate(&path) {
			eprintln!("{}: {error}", path.to_string_lossy());
			exit = ExitCode::FAILURE;
		}
	}
	exit
}

fn validate(path: &OsStr) -> Result<(), Box<dyn std::error::Error>> {
	let mut json = String::new();
	File::open(path)?
		.take((CASE_JSON_LIMIT + 1) as u64)
		.read_to_string(&mut json)?;
	let document = CaseDocument::from_json(&json)?;
	document.revision()?;
	document.validate_explainer_rendering()?;
	Ok(())
}
