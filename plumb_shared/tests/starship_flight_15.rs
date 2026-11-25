//! The bundled Starship Flight 15 case: it validates, every physics claim runs, and each claim's
//! computed verdict is pinned so that an engine change which flips one is noticed.

use std::collections::BTreeMap;
use std::collections::BTreeSet;

use plumb_engine::Verdict;
use plumb_engine::evaluate;
use plumb_shared::case::CaseDocument;
use plumb_shared::case::ClaimCheck;
use plumb_shared::case::bundled_cases;
use serde_json::Value;
use url::Url;

const SLUG: &str = "starship-flight-15";
const FILE: &str = include_str!("../../cases/starship-flight-15.json");

/// Sources that hold Plumb's own arithmetic, ranges and settings rather than a report.
const PLUMB_NOTES: [&str; 4] = [
	"plumb-derived",
	"plumb-estimates",
	"plumb-settings",
	"engine-defaults",
];

/// Expected HTTPS host for every outside source so dropped or repointed links fail loudly.
const EXPECTED_HOSTS: [(&str, &str); 30] = [
	("wiki-f15", "en.wikipedia.org"),
	("mcdowell-x", "x.com"),
	("musk-x", "x.com"),
	("musk-x-caveat", "x.com"),
	("spacex-x-diversion", "x.com"),
	("spacex-x-deploy", "x.com"),
	("spacex-x-complete", "x.com"),
	("lopez-video", "x.com"),
	("spacecom-abort", "www.space.com"),
	("ap-pbs", "www.pbs.org"),
	("cnbc-launch", "www.cnbc.com"),
	("cnbc-catch", "www.cnbc.com"),
	("cbs-catch", "www.cbsnews.com"),
	("keeptrack", "keeptrack.space"),
	("ie-catch", "interestingengineering.com"),
	("spaceinfo", "spaceinfo.club"),
	("hotair-video", "hotair.com"),
	("spacecom-photos", "www.space.com"),
	("wiki-launch-list", "en.wikipedia.org"),
	("wiki-superheavy", "en.wikipedia.org"),
	("wiki-ship", "en.wikipedia.org"),
	("wiki-raptor", "en.wikipedia.org"),
	("wiki-spacex-starbase", "en.wikipedia.org"),
	("wiki-starbase", "en.wikipedia.org"),
	("wiki-brownsville", "en.wikipedia.org"),
	("wiki-honolulu", "en.wikipedia.org"),
	("wiki-f14", "en.wikipedia.org"),
	("wiki-f13", "en.wikipedia.org"),
	("nse-v3", "newspaceeconomy.ca"),
	("hn-hawaii", "news.ycombinator.com"),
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
fn booster_loss_stop_balances_both_reported_explanations() {
	let case = document();
	let playback = case.walkthrough_playback().unwrap().unwrap();
	let balance = playback
		.steps
		.iter()
		.find_map(|playback| {
			match playback {
				plumb_shared::case::PlaybackStep::Authored { step, balance }
					if step.id == "booster-loss" =>
				{
					Some(balance)
				}
				_ => None,
			}
		})
		.unwrap();
	assert_eq!(
		balance
			.iter()
			.map(|item| item.hypothesis.id.as_str())
			.collect::<Vec<_>>(),
		["low-fuel-boostback", "guidance-worked"],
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
	let claims = document().claims;
	let expected: [(&str, Option<Verdict>); 14] = [
		("reached-orbit", Some(Verdict::Holds)),
		("short-of-orbit-at-cutoff", Some(Verdict::Breaks)),
		("payload-26-satellites", Some(Verdict::Holds)),
		("booster-could-return", Some(Verdict::Holds)),
		("booster-loss", None),
		("booster-cause", None),
		("survived-reentry", Some(Verdict::CantTell)),
		("fourteen-orbits", None),
		("ship-caught", None),
		("satellites-deployed", None),
		("seen-from-brownsville", Some(Verdict::Holds)),
		("booster-explosion-seen-from-brownsville", None),
		("heard-in-brownsville", None),
		("hawaii-airspace-pause", None),
	];

	let actual_ids: Vec<&str> = claims.iter().map(|claim| claim.id.as_str()).collect();
	let expected_ids: Vec<&str> = expected.iter().map(|(id, _)| *id).collect();
	assert_eq!(actual_ids, expected_ids, "claim list drifted");

	for (claim, &(expected_id, expected_verdict)) in claims.iter().zip(&expected) {
		assert_eq!(claim.id, expected_id);
		match &claim.check {
			ClaimCheck::Physics(check) => {
				let finding = check
					.finding()
					.unwrap_or_else(|error| panic!("{expected_id}: {error}"));
				let tightest = finding
					.margins
					.first()
					.map(|margin| (margin.label.as_str(), margin.utilisation));
				assert_eq!(
					Some(finding.verdict),
					expected_verdict,
					"{expected_id}: verdict moved; tightest margin now {tightest:?}; summary: {}",
					finding.summary
				);
			}
			ClaimCheck::Evidence(_) => {
				assert!(
					expected_verdict.is_none(),
					"{expected_id}: expected physics verdict {expected_verdict:?}, found evidence check"
				);
			}
		}
	}
}

/// The orbit checks reproduce Wikipedia's reported 30.5 degree inclination rather than silently
/// falling back to an equatorial 0 degree path.
#[test]
fn orbit_checks_reproduce_the_reported_inclination() {
	let target = 30.5_f64.to_radians();
	for id in ["reached-orbit", "short-of-orbit-at-cutoff"] {
		let claim = document()
			.claims
			.into_iter()
			.find(|claim| claim.id == id)
			.unwrap_or_else(|| panic!("missing claim {id}"));
		let ClaimCheck::Physics(check) = claim.check else {
			panic!("{id} must be a physics claim");
		};
		let finding = check.finding().unwrap();
		let inclination = finding
			.fact("inclination")
			.unwrap_or_else(|| panic!("{id}: missing inclination fact"))
			.value;
		assert!(
			(inclination - target).abs() < 1e-3,
			"{id}: inclination {inclination:.6} rad differs from {target:.6} rad (30.5 deg)"
		);
	}
}

/// `booster-could-return` is Holds at Plumb's 600 t midpoint but Can't tell at its 300 t plausible
/// low, keeping the dependence on the unpublished propellant estimate visible.
#[test]
fn booster_return_verdict_depends_on_propellant_estimate() {
	let claim = document()
		.claims
		.into_iter()
		.find(|claim| claim.id == "booster-could-return")
		.expect("missing booster-could-return claim");
	let ClaimCheck::Physics(check) = claim.check else {
		panic!("booster-could-return must be a physics claim");
	};
	let baseline = check.finding().unwrap();
	assert_eq!(baseline.verdict, Verdict::Holds);

	let mut low_inputs = check.inputs.clone();
	low_inputs.set("propellant_at_staging", 300_000.0);
	let at_low = evaluate(check.instrument, &low_inputs).unwrap();
	assert_eq!(
		at_low.verdict,
		Verdict::CantTell,
		"expected Can't tell at 300 t propellant_at_staging; summary: {}",
		at_low.summary
	);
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

fn verify_outside_source<'a>(
	id: &str,
	url: Option<&'a str>,
	excerpt: &str,
	expected_hosts: &BTreeMap<&str, &str>,
	seen_urls: &mut BTreeSet<&'a str>,
) {
	let raw_url = url.unwrap_or_else(|| panic!("{id} is an outside source and must have a URL"));
	let parsed = Url::parse(raw_url).unwrap_or_else(|error| panic!("{id}: invalid URL: {error}"));
	assert_eq!(parsed.scheme(), "https", "{id} must use https");
	let expected_host = expected_hosts
		.get(id)
		.copied()
		.unwrap_or_else(|| panic!("{id} is missing from EXPECTED_HOSTS"));
	assert_eq!(
		parsed.host_str(),
		Some(expected_host),
		"{id}: host drifted from {expected_host}"
	);
	assert!(
		seen_urls.insert(raw_url),
		"{id}: duplicate source URL {raw_url}"
	);

	assert!(
		excerpt.contains("[Read directly")
			|| excerpt.contains("[Read through a summarising fetch tool")
			|| excerpt.contains("[Read earlier through a summarising fetch tool; not re-opened")
			|| excerpt.contains("NOT OPENED")
			|| excerpt.contains("COULD NOT BE OPENED"),
		"{id} must state how it was read or that it was not opened"
	);

	if matches!(parsed.host_str(), Some("x.com" | "twitter.com")) {
		let opened_directly = excerpt.contains("[Read directly on X");
		let unopened_with_origin = (excerpt.contains("NOT OPENED")
			|| excerpt.contains("COULD NOT BE OPENED"))
			&& excerpt.contains("Wikipedia");
		assert!(
			opened_directly || unopened_with_origin,
			"{id}: X/Twitter source must say it was read directly on X or name where an unopened quote came from"
		);
	}
}

#[test]
fn every_source_is_used_pinned_and_states_how_it_was_read() {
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

	let expected_hosts: BTreeMap<&str, &str> = EXPECTED_HOSTS.into_iter().collect();
	let mut seen_outside_ids = BTreeSet::new();
	let mut seen_urls = BTreeSet::new();

	for source in &document.sources {
		let id = source.id.as_str();
		assert!(cited.contains(id), "{id} is never cited");
		let excerpt = source.excerpt.as_deref().unwrap_or_default();
		assert!(!excerpt.is_empty(), "{id} has no excerpt");

		if PLUMB_NOTES.contains(&id) {
			assert!(
				source.url.is_none(),
				"{id} is a Plumb note and must have no URL"
			);
			assert!(
				!expected_hosts.contains_key(id),
				"{id} is a Plumb note and must not be in EXPECTED_HOSTS"
			);
			continue;
		}

		seen_outside_ids.insert(id);
		verify_outside_source(
			id,
			source.url.as_deref(),
			excerpt,
			&expected_hosts,
			&mut seen_urls,
		);
	}

	let table_ids: BTreeSet<&str> = expected_hosts.keys().copied().collect();
	assert_eq!(
		seen_outside_ids, table_ids,
		"EXPECTED_HOSTS must match the outside sources in the case"
	);

	for id in [
		"wiki-f15",
		"wiki-f14",
		"wiki-f13",
		"wiki-raptor",
		"keeptrack",
		"spaceinfo",
	] {
		let relay = document
			.sources
			.iter()
			.find(|source| source.id == id)
			.unwrap_or_else(|| panic!("missing source {id}"));
		assert!(
			relay.excerpt.as_deref().unwrap().contains("SECOND-HAND"),
			"{id} must be marked second-hand"
		);
	}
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

#[test]
fn starship_walkthrough_plays_in_time_order_with_generated_balance() {
	use plumb_shared::case::ContraryEvidence;
	use plumb_shared::case::PlaybackStep;

	let document = document();
	assert!(document.ledger.is_none() && document.precedents.is_none());

	let playback = document.walkthrough_playback().unwrap().unwrap();
	assert_eq!(playback.steps.len(), 8);
	let moments: Vec<_> = playback
		.steps
		.iter()
		.map(|stop| {
			match stop {
				PlaybackStep::Authored { step, .. } => step.moment,
				PlaybackStep::ClosingBalance(_) => {
					panic!("all sample explanations should be declared")
				}
			}
		})
		.collect();
	assert!(moments.is_sorted());

	let summaries: BTreeMap<_, _> = playback
		.steps
		.iter()
		.flat_map(PlaybackStep::balance)
		.map(|state| {
			let ids = match &state.contrary {
				ContraryEvidence::NoneRecorded => vec![],
				ContraryEvidence::Rows(rows) => rows.iter().map(|row| row.id).collect(),
			};
			(state.hypothesis.id.as_str(), ids)
		})
		.collect();
	assert_eq!(
		summaries["guidance-fault"],
		["huot-correction", "musk-engine-account"]
	);
	assert_eq!(summaries["guidance-worked"], ["huot-friday"]);
	assert!(summaries["low-fuel-boostback"].is_empty());
	assert!(summaries["engine-underperformance"].is_empty());
}
