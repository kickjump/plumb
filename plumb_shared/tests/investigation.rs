//! Exercise the same public contract used by the editor, RPCs and agent tools.

use std::f64::consts::PI;

use plumb_shared::investigation::Investigation;
use plumb_shared::investigation::Kind;
use plumb_shared::investigation::Report;
use plumb_shared::investigation::Stance;
use plumb_shared::investigation::Verdict;
use plumb_shared::investigation::evaluate;
use plumb_shared::investigation::examples;
use serde_json::json;

fn case_at(kind: Kind, longitude: f64) -> Investigation {
	let mut case = examples().remove(0);
	case.kind = kind;
	case.origin.lat = 0.0;
	case.origin.lon = 0.0;
	case.destination.lat = 0.0;
	case.destination.lon = longitude;
	case.scenarios.truncate(1);
	case.evidence.clear();
	case.tolerance = 0.0;
	case
}

fn near(actual: f64, expected: f64, error: f64) {
	assert!(
		(actual - expected).abs() <= error,
		"got {actual}, expected {expected} ± {error}"
	);
}

#[test]
fn sourced_examples_keep_assumptions_separate_from_evidence() {
	let cases = examples();
	assert_eq!(cases.len(), 3);
	for (case, (kind, km, threshold, first)) in cases.iter().zip([
		(Kind::Journey, 5540.0, 1922.0, Verdict::Fits),
		(Kind::Sound, 9785.3, 302.0, Verdict::Fits),
		(Kind::Horizon, 89.5, 384.0, Verdict::Borderline),
	]) {
		assert_eq!(case.kind, kind);
		let report = evaluate(case).unwrap();
		near(report.distance_km, km, 1.0);
		assert_eq!(report.findings.len(), 2);
		assert_eq!(report.findings[0].verdict, first);
		assert_eq!(report.findings[1].verdict, Verdict::Conflicts);
		assert!(!report.caveat.is_empty());
		for finding in &report.findings {
			near(finding.threshold, threshold, 1.0);
			assert!(finding.predicted_low <= finding.predicted_high);
			assert!(!finding.explanation.is_empty() && !finding.next_test.is_empty());
		}
		assert!(case.evidence.len() >= 2);
		assert!(
			case.evidence
				.iter()
				.all(|item| item.url.starts_with("https://"))
		);
	}
	let flight = &cases[0];
	assert_eq!(flight.observed, 10_379.0);
	assert_eq!(flight.tolerance, 1.0);
	assert!(
		flight
			.evidence
			.iter()
			.any(|item| item.note.contains("6,035"))
	);
	let report = evaluate(flight).unwrap();
	assert!(report.caveat.contains("lower bound"));
	assert_eq!(report.findings[0].supports, 1);
	assert_eq!(report.findings[1].challenges, 1);
	assert!(evaluate(&cases[1]).unwrap().caveat.contains("audibility"));
	assert!(evaluate(&cases[2]).unwrap().caveat.contains("refraction"));
}

#[test]
fn wire_fields_and_enums_are_plain_snake_case_and_round_trip() {
	for case in examples() {
		let report = evaluate(&case).unwrap();
		let encoded = serde_json::to_string(&case).unwrap();
		assert_eq!(
			serde_json::from_str::<Investigation>(&encoded).unwrap(),
			case
		);
		let encoded = serde_json::to_string(&report).unwrap();
		assert_eq!(serde_json::from_str::<Report>(&encoded).unwrap(), report);
	}
	let mut value = json!(examples()[0]);
	assert_eq!(value["kind"], "journey");
	assert_eq!(
		value["evidence"][0]["stances"],
		json!(["supports", "neutral"])
	);
	let report = json!(evaluate(&examples()[0]).unwrap());
	assert_eq!(report["findings"][1]["verdict"], "conflicts");
	assert!(report["findings"][1]["predicted_high"].is_number());
	value["scenarios"][0]["unknown"] = json!(1);
	assert!(serde_json::from_value::<Investigation>(value).is_err());
	assert!(serde_json::from_str::<Kind>("\"Journey\"").is_err());
}

#[test]
fn speed_units_and_inclusive_time_window_edges() {
	for (kind, unit) in [(Kind::Journey, 3.6), (Kind::Sound, 1.0)] {
		let mut case = case_at(kind, 1.0);
		let metres = 6_371_000.0 * PI / 180.0;
		case.scenarios[0].low = 100.0 * unit;
		case.scenarios[0].high = 200.0 * unit;
		case.observed = 800.0;
		case.tolerance = 100.0;
		let finding = evaluate(&case).unwrap().findings.remove(0);
		near(finding.predicted_low, metres / 200.0, 1e-10);
		near(finding.predicted_high, metres / 100.0, 1e-10);
		near(finding.threshold, metres * unit / 800.0, 1e-10);
		assert_eq!(finding.verdict, Verdict::Fits);
		for (centre, tolerance, expected) in [
			(finding.predicted_low, 0.0, Verdict::Fits),
			(finding.predicted_high, 0.0, Verdict::Fits),
			(finding.predicted_high + 1.0, 1.0, Verdict::Borderline),
			(finding.predicted_low - 1.0, 1.0, Verdict::Borderline),
			(finding.predicted_high + 1.001, 1.0, Verdict::Conflicts),
			(finding.predicted_low - 1.001, 1.0, Verdict::Conflicts),
			(800.0, 1000.0, Verdict::Borderline),
		] {
			case.observed = centre;
			case.tolerance = tolerance;
			assert_eq!(evaluate(&case).unwrap().findings[0].verdict, expected);
		}
	}
}

#[test]
fn spherical_distance_handles_seams_poles_and_antipodes() {
	let mut case = case_at(Kind::Journey, 180.0);
	case.origin.lat = 35.0;
	case.destination.lat = -35.0;
	near(evaluate(&case).unwrap().distance_km, 6371.0 * PI, 1e-10);
	case.destination.lon -= 1e-6;
	assert!(evaluate(&case).unwrap().distance_km < 6371.0 * PI);
	for (lat, from, to) in [(0.0, 1.0, 1.0), (12.0, -180.0, 180.0), (90.0, 0.0, 120.0)] {
		case.origin.lat = lat;
		case.destination.lat = lat;
		case.origin.lon = from;
		case.destination.lon = to;
		let report = evaluate(&case).unwrap();
		assert_eq!(report.distance_km, 0.0);
		assert_eq!(report.findings[0].threshold, 0.0);
		assert_eq!(report.findings[0].verdict, Verdict::Conflicts);
	}
}

#[test]
fn horizon_uses_arcs_for_both_endpoints_and_inverts_the_central_height() {
	let mut case = case_at(Kind::Horizon, 0.2);
	case.observed = 4.0;
	case.tolerance = 1.0;
	case.scenarios[0].low = 10.0;
	case.scenarios[0].high = 30.0;
	let report = evaluate(&case).unwrap();
	let result = &report.findings[0];
	let arc = |h: f64| 6371.0 * (6_371_000.0 / (6_371_000.0 + h)).acos();
	near(result.predicted_low, arc(3.0) + arc(10.0), 1e-8);
	near(result.predicted_high, arc(5.0) + arc(30.0), 1e-8);
	near(arc(4.0) + arc(result.threshold), report.distance_km, 1e-8);
	assert_eq!(result.verdict, Verdict::Borderline);
	case.tolerance = 0.0;
	for (delta, verdict) in [
		(-0.0001, Verdict::Conflicts),
		(0.0, Verdict::Fits),
		(0.0001, Verdict::Fits),
	] {
		case.scenarios[0].low = result.threshold + delta;
		case.scenarios[0].high = result.threshold + delta;
		assert_eq!(evaluate(&case).unwrap().findings[0].verdict, verdict);
	}
	case.observed = 100.0;
	assert_eq!(evaluate(&case).unwrap().findings[0].threshold, 0.0);
}

#[test]
fn zero_tiny_and_unreachable_horizons() {
	let mut case = case_at(Kind::Horizon, 0.0);
	case.observed = 0.0;
	case.tolerance = 1.0;
	case.scenarios[0].low = 0.0;
	case.scenarios[0].high = 0.0;
	let report = evaluate(&case).unwrap();
	assert_eq!(report.findings[0].threshold, 0.0);
	assert_eq!(report.findings[0].predicted_low, 0.0);
	assert_eq!(report.findings[0].verdict, Verdict::Fits);
	case.destination.lon = 1e-9;
	let report = evaluate(&case).unwrap();
	let metres = report.distance_km * 1000.0;
	assert!(metres > 0.0);
	near(
		report.findings[0].threshold,
		metres.powi(2) / (2.0 * 6_371_000.0),
		1e-25,
	);
	assert_eq!(report.findings[0].verdict, Verdict::Borderline);
	for lon in [90.0, 120.0, 180.0] {
		case.destination.lon = lon;
		assert!(
			evaluate(&case)
				.unwrap_err()
				.contains("No finite target height")
		);
	}
}

#[test]
fn groups_deduplicate_and_keep_mixed_and_neutral_separate_per_scenario() {
	use Stance::Challenges;
	use Stance::Neutral;
	use Stance::Supports;

	let mut case = examples().remove(0);
	let original = evaluate(&case).unwrap();
	let template = case.evidence.remove(0);
	case.evidence = [
		("Common record", [Supports, Challenges]),
		(" COMMON   record ", [Supports, Neutral]),
		("common record", [Challenges, Challenges]),
		("unrelated", [Supports, Neutral]),
		("other", [Challenges, Supports]),
		("other", [Challenges, Supports]),
		("context", [Neutral, Neutral]),
	]
	.into_iter()
	.map(|(group, stances)| {
		let mut row = template.clone();
		row.group = group.into();
		row.stances = stances.into();
		row
	})
	.collect();
	let report = evaluate(&case).unwrap();
	for ((finding, before), counts) in report
		.findings
		.iter()
		.zip(&original.findings)
		.zip([(1, 1, 1), (1, 1, 0)])
	{
		assert_eq!(
			(finding.supports, finding.challenges, finding.mixed),
			counts
		);
		assert_eq!(finding.verdict, before.verdict);
		assert_eq!(finding.threshold, before.threshold);
	}
	case.evidence.reverse();
	assert_eq!(evaluate(&case).unwrap(), report);
}

#[test]
fn sizes_cardinality_and_field_errors() {
	let mut case = examples().remove(0);
	case.evidence.resize(32, case.evidence[0].clone());
	case.scenarios.resize(6, case.scenarios[0].clone());
	for source in &mut case.evidence {
		source.stances.resize(6, Stance::Neutral);
	}
	assert_eq!(evaluate(&case).unwrap().findings.len(), 6);
	case.evidence.push(case.evidence[0].clone());
	assert!(evaluate(&case).unwrap_err().contains("evidence"));
	case.evidence.pop();
	case.evidence[3].stances.pop();
	assert!(evaluate(&case).unwrap_err().contains("evidence[3].stances"));
	case.evidence.clear();
	case.scenarios.push(case.scenarios[0].clone());
	assert!(evaluate(&case).unwrap_err().contains("scenarios"));
	case.scenarios.clear();
	assert!(evaluate(&case).unwrap_err().contains("scenarios"));

	let base = examples().remove(0);
	for (field, bad) in [
		("/title", "x".repeat(161)),
		("/question", "  ".into()),
		("/destination/name", "a\0b".into()),
		("/origin/name", "a".repeat(121)),
		("/scenarios/0/name", "".into()),
		("/scenarios/0/assumption", "x".repeat(1001)),
		("/evidence/0/group", "  ".into()),
		("/evidence/0/note", "x".repeat(2001)),
		("/evidence/0/source", "x".repeat(161)),
		(
			"/evidence/0/url",
			format!("https://example.com/{}", "x".repeat(2048)),
		),
	] {
		let mut value = json!(base);
		*value.pointer_mut(field).unwrap() = json!(bad);
		let case = serde_json::from_value(value).unwrap();
		assert!(evaluate(&case).is_err(), "{field}");
	}
}

#[test]
fn urls_require_https_public_names_and_no_credentials() {
	let mut case = examples().remove(0);
	for bad in [
		"http://example.com",
		"javascript:alert(1)",
		"//example.com",
		"https://user:secret@example.org",
		"https://@example.org",
		"https:///example.org",
		"https://example.org\\@localhost",
		"https://example.org/\n",
		"https://invalid..org",
		"https://localhost",
		"https://foo.LOCALHOST",
		"https://a.local.",
		"https://intranet",
		"https://printer.lan",
		"https://a.internal",
		"https://127.1",
		"https://0x7f000001",
		"https://2130706433",
		"https://[::1]",
		"https://[::ffff:127.0.0.1]",
		"https://169.254.169.254",
		"https://192.168.0.1",
		"https://10.10.10.1",
	] {
		case.evidence[0].url = bad.into();
		assert!(
			evaluate(&case).unwrap_err().contains("evidence[0].url"),
			"{bad}"
		);
	}
	for valid in [
		"",
		"https://example.com/a?q=1#part",
		"https://example.org/@topic",
	] {
		case.evidence[0].url = valid.into();
		evaluate(&case).unwrap();
	}
}

#[test]
fn reject_invalid_coordinates_speeds_heights_times_and_tolerances() {
	for mut case in examples() {
		for invalid in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, f64::MAX, -1.0] {
			let mut changed = case.clone();
			changed.observed = invalid;
			assert!(evaluate(&changed).unwrap_err().contains("observed"));
			let mut changed = case.clone();
			changed.tolerance = invalid;
			assert!(evaluate(&changed).unwrap_err().contains("tolerance"));
			let mut changed = case.clone();
			changed.scenarios[0].low = invalid;
			assert!(evaluate(&changed).unwrap_err().contains("scenarios[0].low"));
			let mut changed = case.clone();
			changed.scenarios[0].high = invalid;
			assert!(
				evaluate(&changed)
					.unwrap_err()
					.contains("scenarios[0].high")
			);
		}
		for invalid in [f64::NAN, f64::INFINITY, -180.01, 180.01] {
			let mut changed = case.clone();
			changed.origin.lon = invalid;
			assert!(evaluate(&changed).unwrap_err().contains("origin.lon"));
			let mut changed = case.clone();
			changed.destination.lat = invalid / 2.0;
			assert!(evaluate(&changed).unwrap_err().contains("destination.lat"));
		}
		case.scenarios[0].high = case.scenarios[0].low - 1.0;
		assert!(evaluate(&case).unwrap_err().contains("scenarios[0].high"));
		if case.kind != Kind::Horizon {
			for tiny in [0.0, f64::MIN_POSITIVE] {
				case.scenarios[0].low = tiny;
				assert!(evaluate(&case).unwrap_err().contains("scenarios[0].low"));
				case.observed = tiny;
				assert!(evaluate(&case).unwrap_err().contains("observed"));
				case.observed = 1.0;
			}
		}
	}
}
