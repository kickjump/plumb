//! The committed schemas and fixtures must match the Rust types.

use std::path::Path;
use std::path::PathBuf;

use plumb_core::model::Account;
use plumb_core::model::Case;
use plumb_core::model::RenderJob;

fn repo() -> PathBuf {
	Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[test]
fn committed_schemas_are_current() {
	for (name, schema) in plumb_core::schema::all() {
		let path = repo().join("schemas").join(name);
		let committed = std::fs::read_to_string(&path)
			.unwrap_or_else(|error| panic!("missing {}: {error}", path.display()));
		assert_eq!(
			committed,
			plumb_core::schema::to_file_text(&schema),
			"{name} is stale: run `cargo run -p plumb-core --bin plumb-schemas`",
		);
	}
}

fn read<T: serde::de::DeserializeOwned>(relative: &str) -> T {
	let path = repo().join(relative);
	let text = std::fs::read_to_string(&path)
		.unwrap_or_else(|error| panic!("missing {}: {error}", path.display()));
	serde_json::from_str(&text)
		.unwrap_or_else(|error| panic!("{} is invalid: {error}", path.display()))
}

#[test]
fn case_fixtures_parse_and_are_consistent() {
	for id in ["binnenrotte", "bobcat"] {
		let case: Case = read(&format!("cases/{id}/case.json"));
		assert_eq!(case.id, id);
		assert_eq!(case.contract, plumb_core::model::CONTRACT_VERSION);
		for claim in &case.claims {
			assert!(
				case.sources.iter().any(|source| source.id == claim.source),
				"{id}: claim {} cites unknown source {}",
				claim.id,
				claim.source,
			);
		}
		for account in &case.accounts {
			for accepted in &account.accepts {
				assert!(
					case.claims.iter().any(|claim| &claim.id == accepted),
					"{id}: account {} accepts unknown claim {accepted}",
					account.id,
				);
			}
		}
	}
}

#[test]
fn account_and_render_fixtures_parse() {
	let account: Account = read("cases/binnenrotte/accounts/viral.json");
	assert_eq!(account.case_id, "binnenrotte");
	let job: RenderJob = read("schemas/examples/render-job.binnenrotte.json");
	assert_eq!(
		job.scene.watermark,
		plumb_core::model::REENACTMENT_WATERMARK
	);
}
