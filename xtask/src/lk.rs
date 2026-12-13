//! Runs the `LeptosKit` CLI from the same source as the workspace.

use std::env;
use std::fs;
use std::io;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::ExitCode;
use std::process::ExitStatus;

const MANIFEST: &str = include_str!("../../Cargo.toml");

/// Where the workspace resolves its `LeptosKit` packages from.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Source {
	/// A published crates.io version.
	Registry(String),
	/// A git revision.
	Git { git: String, rev: String },
}

impl Source {
	/// The cache key and CI identifier for the source.
	fn key(&self) -> &str {
		match self {
			Self::Registry(version) => version,
			Self::Git { rev, .. } => rev,
		}
	}

	/// The declaration the workspace repeats for every `LeptosKit` crate.
	fn declaration(&self) -> String {
		match self {
			Self::Registry(version) => format!("version = \"{version}\""),
			Self::Git { git, rev } => format!("git = \"{git}\", rev = \"{rev}\""),
		}
	}
}

/// Installs the pinned CLI in the user cache on first use and forwards its exit status.
pub fn run(args: &[String]) -> ExitCode {
	let result = match args {
		[flag] if flag == "--source" || flag == "--revision" => {
			source(MANIFEST).map(|source| {
				println!("{}", source.key());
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
	let source = source(MANIFEST)?;
	let root = cache_dir()?.join("plumb/leptoskit-cli").join(source.key());
	let executable = root
		.join("bin")
		.join(format!("lk{}", env::consts::EXE_SUFFIX));

	if !executable.is_file() {
		let mut install = Command::new("cargo");
		install.arg("install");
		match &source {
			Source::Registry(version) => {
				install.args(["leptoskit_cli", "--version", version, "--locked"]);
			}
			Source::Git { git, rev } => {
				install.args(["--git", git, "--rev", rev, "leptoskit_cli", "--locked"]);
			}
		}

		let status = install.arg("--root").arg(&root).status()?;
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

/// Reads the workspace's primary `LeptosKit` dependency.
fn source(manifest: &str) -> io::Result<Source> {
	let line = manifest
		.lines()
		.find(|line| line.starts_with("leptoskit = {"))
		.ok_or_else(|| io::Error::other("missing LeptosKit declaration in Cargo.toml"))?;

	if let Some(rest) = line.strip_prefix("leptoskit = { version = \"") {
		let (version, _) = rest
			.split_once('"')
			.ok_or_else(|| io::Error::other("unterminated LeptosKit version"))?;
		return Ok(Source::Registry(version.to_string()));
	}

	if let Some(rest) = line.strip_prefix("leptoskit = { git = \"") {
		let (git, rest) = rest
			.split_once("\", rev = \"")
			.ok_or_else(|| io::Error::other("LeptosKit git source needs a revision"))?;
		let (rev, _) = rest
			.split_once('"')
			.ok_or_else(|| io::Error::other("unterminated LeptosKit revision"))?;
		return Ok(Source::Git {
			git: git.to_string(),
			rev: rev.to_string(),
		});
	}

	Err(io::Error::other(
		"the LeptosKit declaration needs a `version` or `git` source",
	))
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
	let source = source(&manifest)?;
	let old = source.declaration();
	let git = match source {
		Source::Git { git, .. } => git,
		Source::Registry(_) => {
			return Err(io::Error::other(
				"the workspace resolves LeptosKit from crates.io; update the version declarations \
				 instead",
			));
		}
	};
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
	use super::Source;
	use super::source;

	#[test]
	fn source_covers_every_leptoskit_declaration() {
		let source = source(MANIFEST).expect("primary LeptosKit source");
		let needle = source.declaration();
		let replacement = format!("version = \"{}\"", "0.0.1");
		let updated = MANIFEST.replace(&needle, &replacement);

		let leptoskit_lines: Vec<&str> = updated
			.lines()
			.filter(|line| line.starts_with("leptoskit") && line.contains("version = \""))
			.collect();
		assert!(
			leptoskit_lines.len() >= 12,
			"expected at least 12 leptoskit declarations including leptoskit_axum"
		);

		for line in leptoskit_lines {
			assert!(
				line.contains(&replacement),
				"source update missed declaration: {line}"
			);
		}
	}

	#[test]
	fn source_reads_a_registry_version() {
		let source = source("leptoskit = { version = \"0.5.0\", default-features = false }")
			.expect("registry source");

		assert_eq!(source, Source::Registry("0.5.0".into()));
		assert_eq!(source.key(), "0.5.0");
		assert_eq!(source.declaration(), "version = \"0.5.0\"");
	}

	#[test]
	fn source_reads_a_git_revision() {
		let source = source(
			"leptoskit = { git = \"https://example.com/sdk\", rev = \"abc\", default-features = \
			 false }",
		)
		.expect("git source");

		assert_eq!(source.key(), "abc");
		assert_eq!(
			source.declaration(),
			"git = \"https://example.com/sdk\", rev = \"abc\""
		);
	}
}
