//! Writes the contract's JSON Schemas into a directory (default `schemas/`).
//!
//! ```sh
//! cargo run -p plumb-core --bin plumb-schemas -- schemas
//! ```

use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
	let dir = PathBuf::from(
		std::env::args()
			.nth(1)
			.unwrap_or_else(|| "schemas".to_owned()),
	);
	if let Err(error) = std::fs::create_dir_all(&dir) {
		eprintln!("cannot create {}: {error}", dir.display());
		return ExitCode::FAILURE;
	}
	for (name, schema) in plumb_core::schema::all() {
		let path = dir.join(name);
		if let Err(error) = std::fs::write(&path, plumb_core::schema::to_file_text(&schema)) {
			eprintln!("cannot write {}: {error}", path.display());
			return ExitCode::FAILURE;
		}
		println!("wrote {}", path.display());
	}
	ExitCode::SUCCESS
}
