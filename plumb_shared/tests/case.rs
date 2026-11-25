//! The versioned case format and the documents the application ships.

use plumb_shared::case::CaseDocument;
use plumb_shared::case::bundled_cases;

const FIXTURE: &str = include_str!("fixtures/harbour-sound.json");

#[test]
fn all_bundled_cases_validate() {
	bundled_cases().unwrap();
}

#[test]
fn case_json_round_trips() {
	let document = CaseDocument::from_json(FIXTURE).unwrap();
	let encoded = serde_json::to_string(&document).unwrap();
	let decoded = CaseDocument::from_json(&encoded).unwrap();
	assert_eq!(decoded, document);
}

#[test]
fn case_schema_matches_snapshot() {
	let schema = schemars::schema_for!(CaseDocument);
	let actual = serde_json::to_string_pretty(&schema).unwrap();
	if std::env::var_os("UPDATE_CASE_SCHEMA").is_some() {
		std::fs::write(
			concat!(env!("CARGO_MANIFEST_DIR"), "/tests/case.schema.json"),
			format!("{actual}\n"),
		)
		.unwrap();
		return;
	}
	assert_eq!(actual, include_str!("case.schema.json").trim_end());
}

#[test]
fn invalid_documents_name_the_field() {
	let invalid_source = FIXTURE.replace("https://example.test/field-notes", "file:///local.html");
	let error = CaseDocument::from_json(&invalid_source).unwrap_err();
	assert_eq!(error.field, "sources[0].url");

	let bad_dial = FIXTURE.replace(
		"\"delay\", \"air_temperature\", \"distance\"",
		"\"not-an-input\"",
	);
	let error = CaseDocument::from_json(&bad_dial).unwrap_err();
	assert_eq!(error.field, "claims[0].check.physics.dials[0]");

	let bad_range = FIXTURE.replace("\"distance\": 3000.0", "\"distance\": -1.0");
	let error = CaseDocument::from_json(&bad_range).unwrap_err();
	assert_eq!(error.field, "claims[0].check.physics.inputs.distance");

	let bad_instrument = FIXTURE.replace("sound.arrival", "sound.impossible");
	let error = CaseDocument::from_json(&bad_instrument).unwrap_err();
	assert_eq!(error.field, "claims[0].check.physics.instrument");
}
