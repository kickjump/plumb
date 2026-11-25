//! Runs the `LeptosKit` CLI from the same git revision as the workspace.

use std::env;
use std::fs;
use std::io;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::ExitCode;
use std::process::ExitStatus;

const MANIFEST: &str = include_str!("../../Cargo.toml");

/// Installs the pinned CLI in the user cache on first use and forwards its exit status.
pub fn run(args: &[String]) -> ExitCode {
	let result = match args {
		[flag] if flag == "--revision" => {
			pin(MANIFEST).map(|(_, rev)| {
				println!("{rev}");
				ExitCode::SUCCESS
			})
		}
		[flag, rev] if flag == "--pin" => update_pin(rev).map(exit_code),
		[separator, rest @ ..] if separator == "--" => run_cli(rest).map(exit_code),
		_ => run_cli(args).map(exit_code),
	};

	match result {
		Ok(code) => code,
		Err(error) => {
			eprintln!("cargo xtask lk: {error}");
			ExitCode::FAILURE
		}
	}
}

/// Locates the cached executable, installing it if absent, and runs it.
fn run_cli(args: &[String]) -> io::Result<ExitStatus> {
	let (git, rev) = pin(MANIFEST)?;
	let root = cache_dir()?.join("plumb/leptoskit-cli").join(rev);
	let executable = root
		.join("bin")
		.join(format!("lk{}", env::consts::EXE_SUFFIX));

	if !executable.is_file() {
		let status = Command::new("cargo")
			.args([
				"install",
				"--git",
				git,
				"--rev",
				rev,
				"leptoskit_cli",
				"--locked",
				"--root",
			])
			.arg(&root)
			.status()?;

		if !status.success() {
			return Ok(status);
		}
	}

	// Use the same Cargo on PATH for the CLI's nested commands.
	Command::new(executable)
		.args(args)
		.env_remove("CARGO")
		.status()
}

/// Reads the SDK source from the workspace's primary `LeptosKit` dependency.
fn pin(manifest: &str) -> io::Result<(&str, &str)> {
	manifest
		.lines()
		.find_map(|line| line.strip_prefix("leptoskit = { git = \""))
		.and_then(|line| line.split_once("\", rev = \""))
		.and_then(|(git, rest)| rest.split_once('"').map(|(rev, _)| (git, rev)))
		.ok_or_else(|| io::Error::other("missing LeptosKit pin in Cargo.toml"))
}

/// Updates the repeated Cargo declarations together and refreshes the lockfile.
fn update_pin(revision: &str) -> io::Result<ExitStatus> {
	if revision.len() != 40 || !revision.bytes().all(|byte| byte.is_ascii_hexdigit()) {
		return Err(io::Error::other(
			"--pin requires a full 40-character commit SHA",
		));
	}

	let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
	let path = workspace.join("Cargo.toml");
	let manifest = fs::read_to_string(&path)?;
	let (git, old) = pin(&manifest)?;
	let old = format!("git = \"{git}\", rev = \"{old}\"");
	let new = format!(
		"git = \"{git}\", rev = \"{}\"",
		revision.to_ascii_lowercase()
	);
	fs::write(&path, manifest.replace(&old, &new))?;

	let result = Command::new("cargo")
		.current_dir(workspace)
		.args(["update", "--workspace"])
		.status();

	if !result.as_ref().is_ok_and(ExitStatus::success) {
		fs::write(path, manifest)?;
	}

	result
}

/// Resolves the XDG cache location or the default under the user's home.
fn cache_dir() -> io::Result<PathBuf> {
	env::var_os("XDG_CACHE_HOME")
		.filter(|value| !value.is_empty())
		.map(PathBuf::from)
		.or_else(|| env::home_dir().map(|home| home.join(".cache")))
		.ok_or_else(|| io::Error::other("set XDG_CACHE_HOME or HOME to locate the CLI cache"))
}

/// Preserves normal process exit codes and reports abnormal termination as failure.
fn exit_code(status: ExitStatus) -> ExitCode {
	status
		.code()
		.and_then(|code| u8::try_from(code).ok())
		.map_or(ExitCode::FAILURE, ExitCode::from)
}

#[cfg(test)]
mod tests {
	use super::MANIFEST;
	use super::pin;

	#[test]
	fn pin_replacement_covers_every_leptoskit_declaration() {
		let (git, old) = pin(MANIFEST).expect("primary leptoskit pin");
		let needle = format!("git = \"{git}\", rev = \"{old}\"");
		let replacement = format!("git = \"{git}\", rev = \"{}\"", "0".repeat(40));
		let updated = MANIFEST.replace(&needle, &replacement);

		let leptoskit_lines: Vec<&str> = updated
			.lines()
			.filter(|line| line.starts_with("leptoskit") && line.contains("git = \""))
			.collect();
		assert!(
			leptoskit_lines.len() >= 12,
			"expected at least 12 leptoskit declarations including leptoskit_axum"
		);

		for line in leptoskit_lines {
			assert!(
				line.contains(&replacement),
				"pin update missed declaration: {line}"
			);
			assert!(!line.contains(old), "stale revision remained in: {line}");
		}
	}
}
