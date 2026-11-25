//! The versioned case format and the documents the application ships.

use plumb_shared::case::Actor;
use plumb_shared::case::ActorEntity;
use plumb_shared::case::Author;
use plumb_shared::case::CORPUS_PUBLICATION_NOTE;
use plumb_shared::case::CaseAuthorship;
use plumb_shared::case::CaseDocument;
use plumb_shared::case::HypothesisLedger;
use plumb_shared::case::OfficialAccountRef;
use plumb_shared::case::PrecedentSelection;
use plumb_shared::case::PublicationStatus;
use plumb_shared::case::bundled_cases;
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
fn legacy_v1_document_loads_unchanged_and_rejects_v2_sections_under_v1() {
	let v1 = CaseDocument::from_json(LEGACY_V1_FIXTURE).unwrap();
	assert_eq!(v1.version, 1);
	assert!(!v1.has_extended_sections());
	assert!(!v1.is_draft());

	// Round-tripped v1 JSON omits all v2 keys so it stays a valid v1 document.
	let encoded: Value = serde_json::to_value(&v1).unwrap();
	for key in [
		"authorship",
		"ledger",
		"precedents",
		"corpus",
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
	mixed["authorship"] = json!({
		"authors": [{"kind": "person", "name": "Fictional Author"}],
		"publication": {"status": "draft"}
	});
	let error = parse_err(&mixed);
	assert_eq!(error.field, "version");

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
fn rule_1_ledger_motive_is_not_proof() {
	// Valid fixture passes.
	let doc = CaseDocument::from_json(FIXTURE).unwrap();
	assert!(doc.ledger.is_some());

	// Altering the epistemic notice is rejected on `ledger.epistemic_note`.
	let mut altered = fixture_json();
	altered["ledger"]["epistemic_note"] = json!("Follow the money to prove who did it.");
	let error = parse_err(&altered);
	assert_eq!(error.field, "ledger.epistemic_note");

	// Attempting to attach a verdict or score to a ledger entry is rejected by `deny_unknown_fields`.
	let mut with_verdict = fixture_json();
	with_verdict["ledger"]["by_hypothesis"]["ferry"]["entries"][0]["verdict"] = json!("guilty");
	let error = parse_err(&with_verdict);
	assert_eq!(error.field, "ledger.by_hypothesis.ferry");
	assert!(
		error.message.contains("verdict"),
		"expected unknown verdict field error, got: {error}"
	);

	// Attempting to attach a verdict at the ledger root is also rejected.
	let mut ledger_verdict = fixture_json();
	ledger_verdict["ledger"]["verdict"] = json!("ferry");
	let error = parse_err(&ledger_verdict);
	assert_eq!(error.field, "ledger.verdict");
	assert!(
		error.message.contains("verdict"),
		"expected unknown verdict field error, got: {error}"
	);
}

#[test]
fn rule_2_ledger_symmetry_covers_official_account() {
	// Leaving the official hypothesis out of `by_hypothesis` is refused.
	let mut omitted = fixture_json();
	omitted["ledger"]["by_hypothesis"]
		.as_object_mut()
		.unwrap()
		.remove("ferry");
	let error = parse_err(&omitted);
	assert_eq!(error.field, "ledger.by_hypothesis");

	// Pointing `official_account` at a nonexistent hypothesis is refused.
	let mut bad_official = fixture_json();
	bad_official["ledger"]["official_account"] =
		json!({"status": "included", "hypothesis_id": "nonexistent"});
	let error = parse_err(&bad_official);
	assert_eq!(error.field, "ledger.official_account.hypothesis_id");

	// A documented hypothesis with zero entries is refused (must be marked missing instead).
	let mut empty_entries = fixture_json();
	empty_entries["ledger"]["by_hypothesis"]["ferry"]["entries"] = json!([]);
	let error = parse_err(&empty_entries);
	assert_eq!(error.field, "ledger.by_hypothesis.ferry.entries");

	// Marking the official hypothesis explicitly missing with a reason is accepted.
	let mut doc = CaseDocument::from_json(FIXTURE).unwrap();
	let ledger = doc.ledger.as_mut().unwrap();
	ledger.by_hypothesis.insert(
		"ferry".into(),
		HypothesisLedger::Missing {
			reason: "Not yet compiled for the official ferry account.".into(),
		},
	);
	doc.validate().unwrap();

	// Marking `official_account` itself missing with a reason is also accepted.
	doc.ledger.as_mut().unwrap().official_account = OfficialAccountRef::Missing {
		reason: "No authority issued an official account for this fictional fixture.".into(),
	};
	doc.validate().unwrap();
}

#[test]
fn rule_3_ledger_requires_specific_sourced_actors() {
	// A named person in a public role is accepted when sourced.
	let mut doc = CaseDocument::from_json(FIXTURE).unwrap();
	doc.ledger.as_mut().unwrap().actors.push(Actor {
		id: "ops-director".into(),
		name: "Morgan Vale (fictional)".into(),
		entity: ActorEntity::PublicPerson {
			public_role: "Ferry Operations Director".into(),
			affiliation: Some("Bay Crossing Ferry Co. (fictional)".into()),
		},
		source_ids: vec!["harbour-bulletin".into()],
	});
	doc.validate().unwrap();

	// Demographic categories are impossible in the schema.
	for forbidden in ["ethnic_group", "religion", "nationality", "people"] {
		let mut demographic = fixture_json();
		demographic["ledger"]["actors"][0]["entity"] = json!({"kind": forbidden});
		let error = parse_err(&demographic);
		assert!(
			error.field.contains("ledger.actors[0].entity"),
			"{forbidden}: {error}"
		);
	}

	// Unnamed collectives such as "they" are rejected on `ledger.actors[0].name`.
	let mut unnamed = fixture_json();
	unnamed["ledger"]["actors"][0]["name"] = json!("They");
	let error = parse_err(&unnamed);
	assert_eq!(error.field, "ledger.actors[0].name");

	// A `public_person` with a blank `public_role` is rejected.
	let mut no_role = fixture_json();
	no_role["ledger"]["actors"][0]["entity"] = json!({
		"kind": "public_person",
		"public_role": "   "
	});
	let error = parse_err(&no_role);
	assert_eq!(error.field, "ledger.actors[0].entity.public_role");

	// An actor without a source is rejected.
	let mut unsourced_actor = fixture_json();
	unsourced_actor["ledger"]["actors"][0]["source_ids"] = json!([]);
	let error = parse_err(&unsourced_actor);
	assert_eq!(error.field, "ledger.actors[0].source_ids");

	// A ledger entry without a source is rejected.
	let mut unsourced_entry = fixture_json();
	unsourced_entry["ledger"]["by_hypothesis"]["ferry"]["entries"][0]["source_ids"] = json!([]);
	let error = parse_err(&unsourced_entry);
	assert_eq!(
		error.field,
		"ledger.by_hypothesis.ferry.entries[0].source_ids"
	);
}

#[test]
fn rule_4_precedents_both_directions_and_selection_rules() {
	// Fixture carries both `official_account_fell` and `alternative_theory_fell`.
	let doc = CaseDocument::from_json(FIXTURE).unwrap();
	let precedents = doc.precedents.as_ref().unwrap();
	assert_eq!(precedents.items.len(), 2);

	// Exhaustive selection with an inclusion rule may carry a rate note.
	let mut exhaustive = doc.clone();
	exhaustive.precedents.as_mut().unwrap().selection = PrecedentSelection::Exhaustive {
		inclusion_rule:
			"All invented harbour-signal audits filed in Example Harbour from 2021 through 2023."
				.into(),
		rate_note: Some(
			"1 of 2 invented audits overturned the official notice; 1 of 2 overturned the rumour."
				.into(),
		),
	};
	exhaustive.validate().unwrap();

	// Illustrative selection cannot carry a `rate_note` field.
	let mut rate_field = fixture_json();
	rate_field["precedents"]["selection"]["rate_note"] = json!("50% were wrong");
	let error = parse_err(&rate_field);
	assert!(
		error.field.contains("precedents.selection"),
		"unexpected field: {error}"
	);

	// Illustrative selection cannot smuggle a percentage or fraction rate in `criterion`.
	for bad_criterion in [
		"Official accounts are false 80% of the time in cases like this.",
		"Selected cases showing 75 percent failed official claims.",
		"In 4 out of 5 cases the official story failed.",
	] {
		let mut smuggled = fixture_json();
		smuggled["precedents"]["selection"]["criterion"] = json!(bad_criterion);
		let error = parse_err(&smuggled);
		assert_eq!(error.field, "precedents.selection.criterion");
	}

	// Inverted resolution duration is rejected.
	let mut bad_span = fixture_json();
	bad_span["precedents"]["items"][0]["time_to_resolution"] = json!({
		"min_days": 20,
		"max_days": 10,
		"note": "Inverted bounds."
	});
	let error = parse_err(&bad_span);
	assert_eq!(
		error.field,
		"precedents.items[0].time_to_resolution.max_days"
	);

	// Unsourced precedent is rejected.
	let mut unsourced = fixture_json();
	unsourced["precedents"]["items"][0]["source_ids"] = json!([]);
	let error = parse_err(&unsourced);
	assert_eq!(error.field, "precedents.items[0].source_ids");
}

#[test]
fn rule_5_corpus_queries_pinned_items_and_publication_separation() {
	// Fixture corpus with both events and news passes.
	let doc = CaseDocument::from_json(FIXTURE).unwrap();
	assert!(doc.corpus.is_some());

	// Events-only corpus does not need `publication_note`.
	let mut events_only = fixture_json();
	events_only["corpus"]["publication_note"] = Value::Null;
	events_only["corpus"]["queries"] = json!([events_only["corpus"]["queries"][0]]);
	events_only["corpus"]["pinned_publications"] = json!([]);
	CaseDocument::from_json(&events_only.to_string()).unwrap();

	// News query or pinned publication without the publication notice is rejected.
	let mut missing_note = fixture_json();
	missing_note["corpus"]["publication_note"] = Value::Null;
	let error = parse_err(&missing_note);
	assert_eq!(error.field, "corpus.publication_note");

	// Attempting to store article text on a pinned publication is refused by `deny_unknown_fields`.
	let mut copied_article = fixture_json();
	copied_article["corpus"]["pinned_publications"][0]["article_body"] =
		json!("Full copied text of the article...");
	let error = parse_err(&copied_article);
	assert!(
		error.field.contains("corpus.pinned_publications[0]"),
		"unexpected field: {error}"
	);

	// Non-web link on a pinned publication is rejected.
	let mut bad_url = fixture_json();
	bad_url["corpus"]["pinned_publications"][0]["url"] = json!("file:///tmp/article.html");
	let error = parse_err(&bad_url);
	assert_eq!(error.field, "corpus.pinned_publications[0].url");

	// Cross-wiring an event pin to a news query (or vice versa) is rejected.
	let mut wrong_event_q = fixture_json();
	wrong_event_q["corpus"]["pinned_events"][0]["query_id"] = json!("harbour-signal-news");
	let error = parse_err(&wrong_event_q);
	assert_eq!(error.field, "corpus.pinned_events[0].query_id");

	let mut wrong_pub_q = fixture_json();
	wrong_pub_q["corpus"]["pinned_publications"][0]["query_id"] = json!("harbour-weather-window");
	let error = parse_err(&wrong_pub_q);
	assert_eq!(error.field, "corpus.pinned_publications[0].query_id");

	// Out-of-bounds radius and inverted time range are rejected.
	let mut bad_radius = fixture_json();
	bad_radius["corpus"]["queries"][0]["area"]["radius_km"] = json!(25_000.0);
	let error = parse_err(&bad_radius);
	assert_eq!(error.field, "corpus.queries[0].area.radius_km");

	let mut bad_time = fixture_json();
	bad_time["corpus"]["queries"][0]["time"]["end"] = json!("2026-01-01T00:00:00Z");
	let error = parse_err(&bad_time);
	assert_eq!(error.field, "corpus.queries[0].time.end");

	// Tampered publication notice is rejected.
	let mut bad_note = fixture_json();
	bad_note["corpus"]["publication_note"] = json!(format!("{CORPUS_PUBLICATION_NOTE} extra"));
	let error = parse_err(&bad_note);
	assert_eq!(error.field, "corpus.publication_note");
}

#[test]
fn rule_6_walkthrough_data_safety_and_bounds() {
	// Starship walkthrough passes cleanly.
	let doc = CaseDocument::from_json(STARSHIP).unwrap();
	assert!(doc.walkthrough.is_some());

	// HTML/script markup in narration is rejected.
	let mut html = starship_json();
	html["walkthrough"]["steps"][0]["narration"]["text"] =
		json!("Liftoff <script>alert(1)</script> from Pad 2.");
	let error = parse_err(&html);
	assert_eq!(error.field, "walkthrough.steps[0].narration.text");

	// Disallowed URI scheme in caption is rejected.
	let mut js_uri = starship_json();
	js_uri["walkthrough"]["steps"][0]["caption"] = json!("See javascript:alert(1) for details.");
	let error = parse_err(&js_uri);
	assert_eq!(error.field, "walkthrough.steps[0].caption");

	// Remote Markdown image in narration is rejected.
	let mut remote_img = starship_json();
	remote_img["walkthrough"]["steps"][0]["narration"]["text"] =
		json!("Pad 2 ![tracker](https://example.test/pixel.png) at liftoff.");
	let error = parse_err(&remote_img);
	assert_eq!(error.field, "walkthrough.steps[0].narration.text");

	// Non-web URL embedded in narration is rejected.
	let mut ftp_link = starship_json();
	ftp_link["walkthrough"]["steps"][0]["narration"]["text"] =
		json!("Mirrored at ftp://example.test/file.");
	let error = parse_err(&ftp_link);
	assert_eq!(error.field, "walkthrough.steps[0].narration.text");

	// Camera bounds and step duration limits are enforced.
	let mut bad_tilt = starship_json();
	bad_tilt["walkthrough"]["steps"][0]["camera"]["tilt_deg"] = json!(95.0);
	let error = parse_err(&bad_tilt);
	assert_eq!(error.field, "walkthrough.steps[0].camera.tilt_deg");

	let mut bad_duration = starship_json();
	bad_duration["walkthrough"]["steps"][0]["duration_ms"] = json!(120_000);
	let error = parse_err(&bad_duration);
	assert_eq!(error.field, "walkthrough.steps[0].duration_ms");

	// Exceeding the 32-step limit is rejected.
	let mut too_many = starship_json();
	let template = too_many["walkthrough"]["steps"][0].clone();
	let steps: Vec<Value> = (0..33)
		.map(|idx| {
			let mut s = template.clone();
			s["id"] = json!(format!("step-{idx}"));
			s
		})
		.collect();
	too_many["walkthrough"]["steps"] = Value::Array(steps);
	let error = parse_err(&too_many);
	assert_eq!(error.field, "walkthrough.steps");
}

#[test]
fn rule_7_walkthrough_cannot_be_unsourced_or_one_sided() {
	// Narration with neither claim_ids nor source_ids is rejected.
	let mut unbacked = starship_json();
	unbacked["walkthrough"]["steps"][0]["narration"]["claim_ids"] = json!([]);
	unbacked["walkthrough"]["steps"][0]["narration"]["source_ids"] = json!([]);
	let error = parse_err(&unbacked);
	assert_eq!(error.field, "walkthrough.steps[0].narration");

	// Presenting `guidance-fault` while omitting contrary evidence[3] (Musk's post) is refused.
	let mut omitted_ev3 = starship_json();
	omitted_ev3["walkthrough"]["steps"][4]["evidence_indices"] = json!([2]);
	let error = parse_err(&omitted_ev3);
	assert_eq!(error.field, "walkthrough.steps[3].hypothesis_ids");
	assert!(error.message.contains("evidence[3]"), "{error}");

	// Presenting `guidance-worked` while omitting contrary evidence[0] (Huot Friday) is refused.
	let mut omitted_ev0 = starship_json();
	omitted_ev0["walkthrough"]["steps"][3]["evidence_indices"] = json!([1]);
	let error = parse_err(&omitted_ev0);
	assert_eq!(error.field, "walkthrough.steps[3].hypothesis_ids");
	assert!(error.message.contains("evidence[0]"), "{error}");

	// Claiming to cover evidence[3] on a step that does not cite any of evidence[3]'s sources is refused.
	let mut ungrounded_cov = starship_json();
	ungrounded_cov["walkthrough"]["steps"][4]["narration"]["source_ids"] =
		json!(["spacecom-abort"]);
	let error = parse_err(&ungrounded_cov);
	assert_eq!(error.field, "walkthrough.steps[4].evidence_indices[1]");
}

#[test]
fn rule_8_explainer_validates_against_leptoskit_agent_ui() {
	// Fixture explainer passes cleanly.
	let doc = CaseDocument::from_json(FIXTURE).unwrap();
	assert_eq!(doc.explainers.len(), 1);

	let rejected_bodies: &[(&str, &str)] = &[
		("raw script tag", "Intro\n\n<script>alert(1)</script>\n"),
		("raw html div", "<div>plain html</div>\n"),
		("unknown component", "<CustomWidget title=\"hi\" />\n"),
		(
			"refused fixed class",
			"<View class=\"fixed inset-0 p-4\"><Text>Overlay</Text></View>\n",
		),
		(
			"refused variant class",
			"<View class=\"md:z-50 p-2\"><Text>Z</Text></View>\n",
		),
		(
			"refused dynamic class",
			"<Var name=\"x\" value={1} />\n<View class={x > 0 ? \"overflow-scroll\" : \"p-2\"}><Text>Hi</Text></View>\n",
		),
		(
			"remote markdown image",
			"Chart below:\n\n![tracker](https://example.test/pixel.png)\n",
		),
		(
			"javascript markdown link",
			"Read [this](javascript:alert(1)).\n",
		),
		("file markdown link", "Read [local](file:///etc/passwd).\n"),
		("unknown formula function", "Result: {eval(1)}\n"),
		("undeclared variable", "Result: {secret_global + 1}\n"),
		(
			"cyclic let formula",
			"<Let name=\"a\" value={b + 1} />\n<Let name=\"b\" value={a + 1} />\n{a}\n",
		),
		(
			"slider bound to formula",
			"<Var name=\"x\" value={1} />\n<Let name=\"y\" value={x * 2} />\n<Slider bind=\"y\" min={0} max={10} />\n",
		),
		(
			"button inside pressable",
			"<Pressable label=\"Pick\" action=\"pick\"><Button label=\"Inner\" /></Pressable>\n",
		),
		(
			"series outside chart",
			"<Series name=\"Lonely\" values={[1, 2, 3]} />\n",
		),
		(
			"mismatched tags",
			"<Card title=\"Bad\">\n\nText\n\n</View>\n",
		),
	];

	for (label, body) in rejected_bodies {
		let mut bad = fixture_json();
		bad["explainers"][0]["body"] = json!(body);
		let error = parse_err(&bad);
		assert_eq!(error.field, "explainers[0].body", "{label}: {error}");
	}

	// Oversized explainer body (> 32 KiB) is rejected.
	let mut huge = fixture_json();
	huge["explainers"][0]["body"] = json!("a".repeat(33 * 1024));
	let error = parse_err(&huge);
	assert_eq!(error.field, "explainers[0].body");

	// Missing claim or source reference is rejected.
	let mut no_claims = fixture_json();
	no_claims["explainers"][0]["claim_ids"] = json!([]);
	assert_eq!(parse_err(&no_claims).field, "explainers[0].claim_ids");

	let mut no_sources = fixture_json();
	no_sources["explainers"][0]["source_ids"] = json!([]);
	assert_eq!(parse_err(&no_sources).field, "explainers[0].source_ids");
}

#[test]
fn rule_9_authorship_and_agent_draft_rules() {
	// Fixture's agent+human reviewed and published case passes and is not a draft.
	let doc = CaseDocument::from_json(FIXTURE).unwrap();
	assert!(!doc.is_draft());

	// Pure agent draft with no human review is valid and marked as a draft.
	let mut draft = doc.clone();
	draft.authorship = Some(CaseAuthorship {
		authors: vec![Author::Agent {
			name: "Plumb Analyst".into(),
			model: "gemini-4-neon".into(),
		}],
		review: None,
		publication: PublicationStatus::Draft,
	});
	draft.validate().unwrap();
	assert!(draft.is_draft());

	// Pure human published case without a separate review record is valid.
	let mut human = doc.clone();
	human.authorship = Some(CaseAuthorship {
		authors: vec![Author::Person {
			name: "Fictional Reporter".into(),
		}],
		review: None,
		publication: PublicationStatus::Published {
			published_by: "Fictional Reporter".into(),
			published_at: chrono::DateTime::parse_from_rfc3339("2026-01-06T12:00:00Z")
				.unwrap()
				.to_utc(),
		},
	});
	human.validate().unwrap();
	assert!(!human.is_draft());

	// Agent missing `model` is rejected.
	let mut no_model = fixture_json();
	no_model["authorship"]["authors"] =
		json!([{"kind": "agent", "name": "Plumb Analyst", "model": "   "}]);
	assert_eq!(parse_err(&no_model).field, "authorship.authors[0].model");

	// Agent-drafted case marked `published` without a human review is rejected.
	let mut unreviewed_pub = fixture_json();
	unreviewed_pub["authorship"]["review"] = Value::Null;
	assert_eq!(parse_err(&unreviewed_pub).field, "authorship.publication");

	// Agent naming itself as `published_by` is rejected.
	let mut self_pub = fixture_json();
	self_pub["authorship"]["publication"]["published_by"] =
		json!("Plumb Fixture Agent (illustrative)");
	assert_eq!(
		parse_err(&self_pub).field,
		"authorship.publication.published_by"
	);

	// Agent naming itself as `reviewer` is rejected.
	let mut self_rev = fixture_json();
	self_rev["authorship"]["review"]["reviewer"] = json!("example-model-v1");
	assert_eq!(parse_err(&self_rev).field, "authorship.review.reviewer");

	// Publication timestamp preceding human review is rejected.
	let mut early_pub = fixture_json();
	early_pub["authorship"]["publication"]["published_at"] = json!("2026-01-06T10:00:00Z");
	assert_eq!(
		parse_err(&early_pub).field,
		"authorship.publication.published_at"
	);
}
