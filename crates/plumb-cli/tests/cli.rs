//! The CLI prints contract JSON with `--json`, and readable text without it.

use std::path::Path;

use assert_cmd::Command;
use plumb_core::model::Comparison;
use plumb_core::model::Grade;
use plumb_core::model::SceneSpec;
use plumb_core::model::Verdict;

fn plumb() -> Command {
	let mut command = Command::cargo_bin("plumb").unwrap();
	command
		.arg("--cases")
		.arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../cases"));
	command
}

fn json<T: serde::de::DeserializeOwned>(args: &[&str]) -> T {
	let output = plumb().arg("--json").args(args).output().unwrap();
	assert!(
		output.status.success(),
		"{}",
		String::from_utf8_lossy(&output.stderr)
	);
	serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn tests_accounts_by_reference_and_by_file() {
	let viral: Verdict = json(&["test", "binnenrotte/viral"]);
	assert_eq!(viral.grade, Grade::Breaks);
	let file =
		Path::new(env!("CARGO_MANIFEST_DIR")).join("../../cases/binnenrotte/accounts/police.json");
	let police: Verdict = json(&["test", file.to_str().unwrap()]);
	assert_eq!(police.grade, Grade::Holds);
}

#[test]
fn compares_and_builds_scenes() {
	let comparison: Comparison = json(&["compare", "binnenrotte"]);
	assert_eq!(comparison.ranking[0].account_id, "police");
	let scene: SceneSpec = json(&["scene", "bobcat/reported"]);
	assert!(matches!(
		scene.stage,
		plumb_core::model::Stage::Terrain { .. }
	));
}

#[test]
fn readable_verdict_text() {
	let output = plumb()
		.args(["test", "binnenrotte/viral"])
		.output()
		.unwrap();
	let text = String::from_utf8(output.stdout).unwrap();
	let without_version: Vec<&str> = text
		.lines()
		.filter(|line| !line.starts_with("engine "))
		.collect();
	insta::assert_snapshot!(without_version.join("\n"));
}

#[test]
fn explains_bad_input() {
	let output = plumb().args(["test", "binnenrotte/nope"]).output().unwrap();
	assert!(!output.status.success());
	assert!(String::from_utf8_lossy(&output.stderr).contains("has no account \"nope\""));
	let output = plumb()
		.args([
			"render",
			"binnenrotte/viral",
			"--style",
			"noir",
			"--provider",
			"veo",
		])
		.output()
		.unwrap();
	assert!(String::from_utf8_lossy(&output.stderr).contains("interface only"));
}

#[test]
fn stores_evidence_by_hash_and_spots_duplicates() {
	let dir = std::env::temp_dir().join(format!("plumb-evidence-{}", std::process::id()));
	let cases = dir.join("cases");
	std::fs::create_dir_all(cases.join("binnenrotte")).unwrap();
	let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../cases/binnenrotte/case.json");
	std::fs::copy(&source, cases.join("binnenrotte/case.json")).unwrap();
	let photo = dir.join("photo.jpg");
	std::fs::write(&photo, b"not really a jpeg").unwrap();
	let run = || {
		let output = Command::cargo_bin("plumb")
			.unwrap()
			.args([
				"--cases",
				cases.to_str().unwrap(),
				"--json",
				"evidence",
				"add",
				photo.to_str().unwrap(),
				"--case",
				"binnenrotte",
			])
			.output()
			.unwrap();
		assert!(
			output.status.success(),
			"{}",
			String::from_utf8_lossy(&output.stderr)
		);
		serde_json::from_slice::<plumb_core::model::Evidence>(&output.stdout).unwrap()
	};
	let first = run();
	assert!(first.duplicate_of.is_none());
	assert!(
		cases
			.join("binnenrotte/evidence")
			.join(format!("{}.jpg", first.sha256))
			.is_file()
	);
	let second = run();
	assert_eq!(second.duplicate_of.as_deref(), Some(first.sha256.as_str()));
	std::fs::remove_dir_all(dir).unwrap();
}
