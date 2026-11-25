//! Guards the workspace's binary names.
//!
//! The `plumb` command (this crate) and the web server (the root package) once
//! both built a binary called `plumb`. Cargo warns about that collision and
//! lets one binary overwrite the other under `target/<profile>/`, so
//! `target/debug/plumb` could be either. These tests fail if any two packages
//! in the workspace produce a binary with the same name again.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

use serde_json::Value;

/// A binary target and the package that declares it.
struct Binary {
	package: String,
	name: String,
}

fn workspace_metadata() -> Value {
	let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
	let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
	let output = Command::new(cargo)
		.args([
			"metadata",
			"--format-version",
			"1",
			"--no-deps",
			"--offline",
		])
		.current_dir(root)
		.output()
		.expect("cargo metadata should start");
	assert!(
		output.status.success(),
		"cargo metadata failed: {}",
		String::from_utf8_lossy(&output.stderr)
	);
	serde_json::from_slice(&output.stdout).expect("cargo metadata prints JSON")
}

fn workspace_binaries(metadata: &Value) -> Vec<Binary> {
	let members = metadata["workspace_members"]
		.as_array()
		.expect("workspace_members is an array");
	metadata["packages"]
		.as_array()
		.expect("packages is an array")
		.iter()
		.filter(|package| members.contains(&package["id"]))
		.flat_map(|package| {
			let package_name = package["name"].as_str().expect("package name").to_owned();
			package["targets"]
				.as_array()
				.expect("targets is an array")
				.iter()
				.filter(|target| {
					target["kind"]
						.as_array()
						.is_some_and(|kinds| kinds.iter().any(|kind| kind == "bin"))
				})
				.map(move |target| {
					Binary {
						package: package_name.clone(),
						name: target["name"].as_str().expect("target name").to_owned(),
					}
				})
				.collect::<Vec<_>>()
		})
		.collect()
}

#[test]
fn no_two_workspace_packages_build_a_binary_with_the_same_name() {
	let metadata = workspace_metadata();
	let mut owners: BTreeMap<String, Vec<String>> = BTreeMap::new();
	for binary in workspace_binaries(&metadata) {
		owners.entry(binary.name).or_default().push(binary.package);
	}
	assert!(!owners.is_empty(), "the workspace should have binaries");

	let collisions: Vec<String> = owners
		.iter()
		.filter(|(_, packages)| packages.len() > 1)
		.map(|(name, packages)| format!("`{name}` is built by {}", packages.join(" and ")))
		.collect();
	assert!(
		collisions.is_empty(),
		"binary names must be unique across the workspace, because Cargo writes every binary to \
		 target/<profile>/<name>: {}",
		collisions.join("; ")
	);
}

#[test]
fn the_command_is_plumb_and_the_server_is_a_different_binary() {
	let metadata = workspace_metadata();
	let binaries = workspace_binaries(&metadata);
	let owner_of = |name: &str| {
		binaries
			.iter()
			.find(|binary| binary.name == name)
			.map(|binary| binary.package.as_str())
	};
	assert_eq!(
		owner_of("plumb"),
		Some("plumb_cli"),
		"`plumb` is the command"
	);

	// LeptosKit picks the server from the package's binaries: the one named
	// after the package, or the only one. Keep it unambiguous.
	let server: Vec<&str> = binaries
		.iter()
		.filter(|binary| binary.package == "plumb")
		.map(|binary| binary.name.as_str())
		.collect();
	assert_eq!(
		server,
		["plumb-server"],
		"the root `plumb` package should build exactly one binary, the web server"
	);
}
