//! The bundled Starship Flight 15 case: it validates, every physics claim runs, and each claim's
//! computed verdict is pinned so that an engine change which flips one is noticed.

use std::collections::BTreeSet;

use plumb_shared::case::CaseDocument;
use plumb_shared::case::ClaimCheck;
use plumb_shared::case::bundled_cases;
use serde_json::Value;

const SLUG: &str = "starship-flight-15";
const FILE: &str = include_str!("../../cases/starship-flight-15.json");

/// Sources that hold Plumb's own arithmetic, ranges and settings rather than a report.
const PLUMB_NOTES: [&str; 4] = [
	"plumb-derived",
	"plumb-estimates",
	"plumb-settings",
	"engine-defaults",
];

fn document() -> CaseDocument {
	CaseDocument::from_json(FILE).unwrap()
}

#[test]
fn starship_case_is_bundled_and_valid() {
	let bundled = bundled_cases()
		.unwrap()
		.into_iter()
		.find(|case| case.slug == SLUG)
		.expect("the Starship case is registered in BUNDLED_CASES");
	assert_eq!(bundled, document());
	assert!(
		!bundled.illustrative,
		"the figures are reported ones, with ranges"
	);
}

#[test]
fn every_physics_claim_evaluates() {
	let mut physics = 0;

	for claim in document().claims {
		if let ClaimCheck::Physics(check) = claim.check {
			physics += 1;
			check
				.finding()
				.unwrap_or_else(|error| panic!("{}: {error}", claim.id));
		}
	}

	assert!(physics >= 6, "expected the physics claims to stay in place");
}

/// Each claim's verdict under the engine in this checkout. If an engine change moves one, read the
/// new finding before updating this table: a flip is a finding about the engine or the data.
#[test]
fn claim_verdicts_match_the_snapshot() {
	let actual: Vec<(String, String)> = document()
		.claims
		.into_iter()
		.map(|claim| {
			let verdict = match claim.check {
				ClaimCheck::Physics(check) => check.finding().unwrap().verdict.label().to_owned(),
				ClaimCheck::Evidence(_) => "evidence".to_owned(),
			};
			(claim.id, verdict)
		})
		.collect();
	let expected = [
		("reached-orbit", "Holds"),
		("short-of-orbit-at-cutoff", "Breaks"),
		("payload-26-satellites", "Holds"),
		("ascent-to-that-orbit", "Strained"),
		("booster-could-return", "Holds"),
		("booster-loss", "evidence"),
		("booster-cause", "evidence"),
		("survived-reentry", "Can't tell"),
		("fourteen-orbits", "Holds"),
		("ship-caught", "evidence"),
		("satellites-deployed", "evidence"),
		("seen-from-brownsville", "Holds"),
		("heard-in-brownsville", "evidence"),
		("hawaii-airspace-pause", "evidence"),
	]
	.map(|(id, verdict)| (id.to_owned(), verdict.to_owned()));
	assert_eq!(actual, expected);
}

/// A reported value is entered as reported, and nothing is entered outside its own range.
#[test]
fn baselines_match_reports_and_sit_inside_their_ranges() {
	for claim in document().claims {
		let ClaimCheck::Physics(check) = claim.check else {
			continue;
		};

		for (key, assumption) in &check.assumptions {
			let value = check.inputs.get(key).unwrap();
			let at = format!("{}.{key}", claim.id);

			if let Some(reported) = assumption.reported {
				assert!(
					value.to_bits() == reported.to_bits(),
					"{at}: baseline {value} differs from the reported {reported}"
				);
			}

			let range = assumption.plausible;
			assert!(
				range.low <= value && value <= range.high,
				"{at}: baseline {value} is outside {range:?}"
			);
		}
	}
}

/// Never present an estimate as a report: a reported value cites an outside source, and a value
/// with no report cites one of Plumb's own notes saying where it came from.
#[test]
fn estimates_are_labelled_and_reports_are_sourced() {
	for claim in document().claims {
		let ClaimCheck::Physics(check) = claim.check else {
			continue;
		};

		for (key, assumption) in &check.assumptions {
			let from_notes = assumption
				.source_ids
				.iter()
				.any(|id| PLUMB_NOTES.contains(&id.as_str()));
			let at = format!("{}.{key}", claim.id);

			if assumption.reported.is_some() {
				assert!(
					assumption
						.source_ids
						.iter()
						.any(|id| !PLUMB_NOTES.contains(&id.as_str())),
					"{at}: a reported value needs a reported source"
				);
			} else {
				assert!(
					from_notes,
					"{at}: an unreported value must cite Plumb's note on where it came from"
				);
			}
		}
	}
}

#[test]
fn every_source_is_used_and_unopened_pages_say_so() {
	let document = document();
	let mut cited = BTreeSet::new();

	for claim in &document.claims {
		cited.extend(claim.source_ids.iter().map(String::as_str));

		if let ClaimCheck::Physics(check) = &claim.check {
			for assumption in check.assumptions.values() {
				cited.extend(assumption.source_ids.iter().map(String::as_str));
			}
		}
	}

	for evidence in &document.evidence {
		cited.extend(evidence.source_ids.iter().map(String::as_str));
	}

	for source in &document.sources {
		assert!(
			cited.contains(source.id.as_str()),
			"{} is never cited",
			source.id
		);
		let excerpt = source.excerpt.as_deref().unwrap_or_default();
		assert!(!excerpt.is_empty(), "{} has no excerpt", source.id);

		if source
			.url
			.as_deref()
			.is_some_and(|url| url.contains("x.com/"))
		{
			assert!(
				excerpt.contains("OPENED"),
				"{} must say it could not be opened",
				source.id
			);
		}
	}

	let encyclopedia = document
		.sources
		.iter()
		.find(|source| source.id == "wiki-f15")
		.unwrap();
	assert!(
		encyclopedia
			.excerpt
			.as_deref()
			.unwrap()
			.contains("SECOND-HAND"),
		"the timeline's encyclopedia source must be marked second-hand"
	);
}

fn words(value: &Value, out: &mut Vec<String>) {
	match value {
		Value::String(text) => {
			out.extend(
				text.split(|c: char| !c.is_alphanumeric())
					.filter(|word| !word.is_empty())
					.map(str::to_lowercase),
			)
		}
		Value::Array(items) => items.iter().for_each(|item| words(item, out)),
		Value::Object(map) => map.values().for_each(|item| words(item, out)),
		_ => {}
	}
}

#[test]
fn the_case_never_says_true_or_false() {
	let mut text = Vec::new();
	words(&serde_json::from_str(FILE).unwrap(), &mut text);

	for banned in ["debunked", "fake", "hoax", "true", "false"] {
		assert!(
			!text.iter().any(|word| word == banned),
			"the case uses the word {banned:?}"
		);
	}
}
