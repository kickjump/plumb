//! The versioned case format and the documents the application ships.

use plumb_engine::InstrumentId;
use plumb_engine::describe;
use plumb_shared::case::CASE_JSON_LIMIT;
use plumb_shared::case::CaseDocument;
use plumb_shared::case::ClaimCheck;
use plumb_shared::case::ContraryEvidence;
use plumb_shared::case::PlaybackStep;
use plumb_shared::case::bundled_cases;
use serde::Deserialize;
use serde_json::Value;
use serde_json::json;

const FIXTURE: &str = include_str!("fixtures/harbour-sound.json");
const STARSHIP: &str = include_str!("../../cases/starship-flight-15.json");

/// Minimal version 1 document with none of the version 2 sections, proving
/// existing v1 cases continue to load and round-trip unchanged.
const LEGACY_V1_FIXTURE: &str = r#"{
  "version": 1,
  "slug": "legacy-harbour",
  "title": "Legacy v1 harbour note",
  "summary": "A version 1 case with no extended investigation sections.",
  "prompt": {"kind": "question", "text": "Does a v1 document still load unchanged?"},
  "illustrative": true,
  "place": {"label": "Harbour entrance", "point": {"lat_deg": 0.0, "lon_deg": 0.0}},
  "time": {"start": "2026-01-05T12:00:00Z", "end": null},
  "sources": [
    {
      "id": "field-notes",
      "kind": "measurement",
      "url": "https://example.test/field-notes",
      "title": "Field notes",
      "site": "Harbour log",
      "author": null,
      "published_at": "2026-01-05T12:30:00Z",
      "excerpt": "We heard the signal.",
      "retrieved_at": "2026-01-06T10:30:00Z",
      "content_sha256": null
    }
  ],
  "claims": [
    {
      "id": "ferry-signal",
      "statement": "The ferry sounded the signal.",
      "source_ids": ["field-notes"],
      "place": {"label": "Outer harbour", "point": {"lat_deg": 0.027, "lon_deg": 0.0}},
      "time": null,
      "check": {"evidence": {
        "question": "Which vessel signalled?",
        "would_settle": "Time-stamped recordings."
      }}
    }
  ],
  "hypotheses": [],
  "evidence": [],
  "unknowns": []
}"#;

fn fixture_json() -> Value {
	serde_json::from_str(FIXTURE).unwrap()
}

fn starship_json() -> Value {
	serde_json::from_str(STARSHIP).unwrap()
}

fn parse_err(value: &Value) -> plumb_shared::validation::InvalidField {
	CaseDocument::from_json(&value.to_string()).unwrap_err()
}

#[test]
fn all_bundled_cases_validate() {
	bundled_cases().unwrap();
}

#[test]
fn case_json_round_trips() {
	for raw in [FIXTURE, STARSHIP, LEGACY_V1_FIXTURE] {
		let document = CaseDocument::from_json(raw).unwrap();
		let encoded = serde_json::to_string(&document).unwrap();
		let decoded = CaseDocument::from_json(&encoded).unwrap();
		assert_eq!(decoded, document);
	}
}

#[test]
fn old_cases_can_leave_new_evidence_bounds_unknown() {
	for (instrument, key, unknown) in [
		(InstrumentId::SightHorizon, "refraction_upper_bound", -1.0),
		(InstrumentId::MotionTravel, "verified_speed_limit", 0.0),
	] {
		let mut check =
			json!({"instrument": instrument, "inputs": {}, "assumptions": {}, "dials": []});
		for spec in describe(instrument).inputs {
			if spec.key == key {
				continue;
			}
			check["inputs"][spec.key.as_str()] = json!(spec.default_value());
			check["assumptions"][spec.key.as_str()] = json!({
				"reported": null,
				"plausible": spec.plausible,
				"source_ids": ["field-notes"],
			});
		}
		let mut legacy: Value = serde_json::from_str(LEGACY_V1_FIXTURE).unwrap();
		legacy["claims"][0]["check"] = json!({"physics": check});
		let doc = CaseDocument::from_json(&legacy.to_string()).unwrap();
		let ClaimCheck::Physics(physics) = &doc.claims[0].check else {
			panic!("expected a physics check");
		};
		assert_eq!(physics.inputs.get(key), None);
		assert!(!physics.assumptions.contains_key(key));
		assert_eq!(physics.finding().unwrap().inputs.get(key), Some(unknown));

		let path = format!("claims[0].check.physics.inputs.{key}");
		let mut dial_without_value = legacy.clone();
		dial_without_value["claims"][0]["check"]["physics"]["dials"] = json!([key]);
		assert_eq!(parse_err(&dial_without_value).field, path);

		legacy["claims"][0]["check"]["physics"]["inputs"][key] = json!(unknown);
		assert_eq!(
			parse_err(&legacy).field,
			format!("claims[0].check.physics.assumptions.{key}"),
		);
	}
}

#[test]
fn legacy_v1_document_loads_unchanged_and_rejects_v2_sections_under_v1() {
	let v1 = CaseDocument::from_json(LEGACY_V1_FIXTURE).unwrap();
	assert_eq!(v1.version, 1);
	assert!(!v1.has_extended_sections());

	// Round-tripped v1 JSON omits all v2 keys so it stays a valid v1 document.
	let encoded: Value = serde_json::to_value(&v1).unwrap();
	for key in [
		"authors",
		"ledger",
		"precedents",
		"walkthrough",
		"explainers",
	] {
		assert!(
			encoded.get(key).is_none(),
			"unexpected v2 key `{key}` in v1"
		);
	}

	// Claiming version 1 while carrying a v2 section is rejected on `version`.
	let mut mixed: Value = serde_json::from_str(LEGACY_V1_FIXTURE).unwrap();
	mixed["authors"] = json!([]);
	let error = parse_err(&mixed);
	assert_eq!(error.field, "version");
	let mut core: Value = serde_json::from_str(LEGACY_V1_FIXTURE).unwrap();
	core["version"] = json!(2);
	assert!(parse_err(&core).message.contains("core-only"));

	// Version 0 and future versions are rejected on `version`.
	for bad_version in [0, 3] {
		let mut bad = fixture_json();
		bad["version"] = json!(bad_version);
		let error = parse_err(&bad);
		assert_eq!(error.field, "version");
	}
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

#[test]
fn rejects_legacy_editorial_claims_and_removed_sections_at_the_file_boundary() {
	for (key, value) in [
		(
			"authorship",
			json!({"review": {"reviewer":"Invented editor"}, "publication":{"status":"published"}}),
		),
		("corpus", json!({"queries": [], "pinned_events": []})),
	] {
		let mut case = fixture_json();
		case[key] = value;
		assert!(parse_err(&case).message.contains(key));
	}
}

#[test]
fn file_and_typed_readers_check_the_version_before_unknown_fields() {
	let mut future = fixture_json();
	future["version"] = json!(3);
	future["unknown_future_section"] = json!({});
	assert!(parse_err(&future).message.contains("needs a newer reader"));
	let json = future.to_string();
	let mut reader = serde_json::Deserializer::from_str(&json);
	for error in [
		serde_json::from_value::<CaseDocument>(future.clone()).unwrap_err(),
		serde_json::from_str::<CaseDocument>(&json).unwrap_err(),
		CaseDocument::deserialize(&mut reader).unwrap_err(),
	] {
		assert!(
			error.to_string().contains("needs a newer reader"),
			"{error}"
		);
	}
}

#[test]
fn document_size_limit_applies_to_raw_and_typed_ingress() {
	let mut document = CaseDocument::from_json(FIXTURE).unwrap();
	let mut citation = document.sources[0].clone();
	citation.excerpt = Some("x".repeat(4000));
	citation.url = Some(format!("https://example.test/{}", "x".repeat(1500)));
	for number in 0..60 {
		citation.id = format!("source-{number}");
		document.sources.push(citation.clone());
	}

	assert_eq!(document.validate().unwrap_err().field, "document");
	let encoded = serde_json::to_string(&document).unwrap();
	assert!(encoded.len() > CASE_JSON_LIMIT);
	assert_eq!(
		CaseDocument::from_json(&encoded).unwrap_err().field,
		"document"
	);
	let error = serde_json::from_str::<CaseDocument>(&encoded).unwrap_err();
	assert!(error.to_string().contains("exceeds 256 KiB"), "{error}");
}

#[test]
fn ledger_citations_are_distinct_and_resolve_to_excerpts() {
	let mut case = fixture_json();
	let doc = CaseDocument::from_json(FIXTURE).unwrap();
	let ledger = doc.ledger.as_ref().unwrap();
	assert!(
		doc.source(&ledger.actors[0].source_id)
			.unwrap()
			.excerpt
			.is_some()
	);

	case["ledger"]["by_hypothesis"]["ferry"]["entries"][0]["source_id"] = json!("harbour-register");
	assert_eq!(
		parse_err(&case).field,
		"ledger.by_hypothesis.ferry.entries[0].source_id"
	);

	let mut case = fixture_json();
	case["ledger"]["official_account"]["source_id"] = json!("unknown");
	assert_eq!(parse_err(&case).field, "ledger.official_account.source_id");

	let mut case = fixture_json();
	case["ledger"]["actors"][0]["name"] = json!("All residents of the fictional North Shore");
	case["ledger"]["actors"][0]["source_id"] = json!("absent");
	assert_eq!(parse_err(&case).field, "ledger.actors[0].source_id");
}

#[test]
fn ledger_covers_every_hypothesis_and_never_changes_a_finding() {
	let mut case = fixture_json();
	case["ledger"]["by_hypothesis"]
		.as_object_mut()
		.unwrap()
		.remove("ferry");
	assert_eq!(parse_err(&case).field, "ledger.by_hypothesis");

	let mut case = fixture_json();
	case["ledger"]["by_hypothesis"]["ferry"]["entries"][0]["verdict"] = json!("holds");
	assert!(parse_err(&case).message.contains("verdict"));

	let mut case = fixture_json();
	case["ledger"]["verdict"] = json!("holds");
	assert!(parse_err(&case).message.contains("verdict"));

	let mut case = fixture_json();
	case["ledger"]["epistemic_note"] = json!("Author-supplied notice");
	assert!(parse_err(&case).message.contains("epistemic_note"));

	let base = CaseDocument::from_json(FIXTURE).unwrap();
	let before = base.claims[0].check.clone();
	let mut case = fixture_json();
	case["ledger"]["by_hypothesis"]["ferry"]["entries"][0]["summary"] =
		json!("Fictional motive offered as proof of this account.");
	let doc = CaseDocument::from_json(&case.to_string()).unwrap();
	assert_eq!(doc.claims[0].check, before);
}

#[test]
fn precedents_have_both_directions_or_a_reason_and_no_rate_field() {
	let mut case = fixture_json();
	case["precedents"]["items"].as_array_mut().unwrap().pop();
	assert_eq!(
		parse_err(&case).field,
		"precedents.missing_direction_reason"
	);
	case["precedents"]["missing_direction_reason"] =
		json!("No documented alternative case was found.");
	let case_with_one_direction = CaseDocument::from_json(&case.to_string()).unwrap();
	let counts = case_with_one_direction
		.precedents
		.unwrap()
		.direction_counts();
	assert_eq!(counts.official_account_fell, 1);
	assert_eq!(counts.alternative_theory_fell, 0);

	case["precedents"]["selection"] =
		json!({"kind": "exhaustive", "rate_note": "Four times in five."});
	assert!(parse_err(&case).message.contains("selection"));
}

fn contrary_ids(document: &CaseDocument, hypothesis: &str) -> Vec<String> {
	let playback = document.walkthrough_playback().unwrap().unwrap();
	let balance = playback
		.steps
		.iter()
		.flat_map(PlaybackStep::balance)
		.find(|item| item.hypothesis.id == hypothesis)
		.unwrap();
	match &balance.contrary {
		ContraryEvidence::NoneRecorded => vec![],
		ContraryEvidence::Rows(rows) => {
			rows.iter()
				.map(|row| {
					assert!(!row.row.observation.text.is_empty());
					assert_eq!(row.sources[0].id, row.row.observation.source_ids[0]);
					row.id.to_owned()
				})
				.collect()
		}
	}
}

#[test]
fn walkthrough_balance_comes_from_the_matrix_even_for_undeclared_explanations() {
	let mut case = starship_json();
	let original = CaseDocument::from_json(STARSHIP).unwrap();
	let mut expected = contrary_ids(&original, "guidance-fault");
	expected.sort();

	case["walkthrough"]["steps"][5]["hypothesis_ids"] = json!([]);
	case["evidence"].as_array_mut().unwrap().swap(1, 3);
	let reordered = CaseDocument::from_json(&case.to_string()).unwrap();
	let mut actual = contrary_ids(&reordered, "guidance-fault");
	actual.sort();
	assert_eq!(actual, expected);
	assert_eq!(actual, ["huot-correction", "musk-engine-account"]);
	assert!(contrary_ids(&reordered, "low-fuel-boostback").is_empty());
	let playback = reordered.walkthrough_playback().unwrap().unwrap();
	assert!(matches!(
		playback.steps.last(),
		Some(PlaybackStep::ClosingBalance(balance))
			if balance.iter().any(|item| item.hypothesis.id == "guidance-fault")
	));
}

#[test]
fn walkthrough_requires_at_least_one_explanation() {
	let mut case = starship_json();
	case["hypotheses"] = json!([]);
	for row in case["evidence"].as_array_mut().unwrap() {
		row["fits"] = json!({});
	}
	for step in case["walkthrough"]["steps"].as_array_mut().unwrap() {
		step["hypothesis_ids"] = json!([]);
	}
	assert_eq!(parse_err(&case).field, "walkthrough");
}

#[test]
fn evidence_ids_are_unique_and_required_in_playback() {
	let mut case = starship_json();
	case["evidence"][1]["id"] = json!("musk-engine-account");
	assert_eq!(parse_err(&case).field, "evidence[3].id");

	let mut case = starship_json();
	case["evidence"][1].as_object_mut().unwrap().remove("id");
	assert!(parse_err(&case).message.contains("stable evidence ID"));
}

#[test]
fn walkthrough_has_bounded_literal_text_and_sentence_citations() {
	let mut case = starship_json();
	case["walkthrough"]["steps"][0]["caption"] = json!("<literal> [caption]");
	let doc = CaseDocument::from_json(&case.to_string()).unwrap();
	let playback = doc.walkthrough_playback().unwrap().unwrap();
	assert!(matches!(
		&playback.steps[0],
		PlaybackStep::Authored { step, .. } if step.caption == "<literal> [caption]"
	));

	case["walkthrough"]["steps"][0]["narration"][0]["source_ids"] = json!([]);
	assert_eq!(parse_err(&case).field, "walkthrough.steps[0].narration[0]");
	case["walkthrough"]["steps"][0]["narration"][0]["source_ids"] = json!(["unknown"]);
	assert!(
		parse_err(&case)
			.field
			.starts_with("walkthrough.steps[0].narration[0].source_ids")
	);

	let mut case = starship_json();
	case["walkthrough"]["steps"][0]["evidence_indices"] = json!([0]);
	assert!(parse_err(&case).message.contains("evidence_indices"));

	let mut case = starship_json();
	let step = case["walkthrough"]["steps"][0].clone();
	case["walkthrough"]["steps"] = json!(vec![step; 33]);
	assert_eq!(parse_err(&case).field, "walkthrough.steps");
}

#[cfg(feature = "case-renderer")]
#[test]
fn explainer_admission_uses_the_renderer_and_refuses_streaming_repair() {
	let doc = CaseDocument::from_json(FIXTURE).unwrap();
	doc.validate_explainer_rendering().unwrap();

	for (body, diagnostic) in [
		(r#"<Progress value="full" />"#, "must be a number"),
		(
			"Complete paragraph.\n\n<Card title=\"unfinished",
			"partial document",
		),
		("![Example](https://example.test/preview.png)", "image"),
		(
			r#"<Var name="email" value="" /><TextField bind="email" label="Email address" />"#,
			"TextField",
		),
		(
			r#"<Var name="amount" value={0} /><NumberField bind="amount" />"#,
			"NumberField",
		),
		(
			r#"<Var name="email" value="" /><Var name="more" value={false} /><Show when={more}><TextField bind="email" /></Show>"#,
			"TextField",
		),
	] {
		let mut changed = doc.clone();
		changed.explainers[0].body = body.into();
		let error = changed.validate_explainer_rendering().unwrap_err();
		assert_eq!(error.field, "explainers[0].body");
		assert!(error.message.contains(diagnostic), "{error}");
	}
	let mut example = doc;
	example.explainers[0].body = "This example quotes `<TextField>` as literal code.".into();
	example.validate_explainer_rendering().unwrap();
}
