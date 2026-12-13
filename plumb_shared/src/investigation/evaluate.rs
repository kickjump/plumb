use std::collections::BTreeMap;

use plumb_engine::geo;
use plumb_engine::instruments::sight_horizon::horizon_distance;
use plumb_engine::math::PI;
use plumb_engine::math::R_EARTH;
use plumb_engine::math::cos;
use plumb_engine::math::rad;
use plumb_engine::math::sin;

use super::Evidence;
use super::Finding;
use super::Investigation;
use super::Kind;
use super::Place;
use super::Report;
use super::Stance;
use super::Verdict;
use super::validate::validate;

/// Validate a case and compare all scenarios, without fetching any citations.
/// Observation windows stop at zero. Input measurements and scenario bounds are
/// capped at 10⁹ in their respective units. Elapsed times and speeds start at 10⁻⁹.
///
/// # Errors
///
/// Returns a field-specific message for malformed inputs, or an explanation when
/// no finite target height could reach the observer at the stated central height.
pub fn evaluate(case: &Investigation) -> Result<Report, String> {
	validate(case).map_err(|error| error.to_string())?;
	let distance = distance_m(&case.origin, &case.destination);
	let low = (case.observed - case.tolerance).max(0.0);
	let high = case.observed + case.tolerance;
	// Multiply metres by 3.6 before dividing by km/h to get seconds.
	let travel = if case.kind == Kind::Journey {
		distance * 3.6
	} else {
		distance
	};
	let threshold = match case.kind {
		Kind::Journey | Kind::Sound => travel / case.observed,
		Kind::Horizon => target_height(distance, case.observed)?,
	};

	let mut findings = Vec::with_capacity(case.scenarios.len());
	for (index, scenario) in case.scenarios.iter().enumerate() {
		let (predicted_low, predicted_high, verdict, explanation) = match case.kind {
			Kind::Journey | Kind::Sound => {
				let earliest = travel / scenario.high;
				let latest = travel / scenario.low;
				let (verdict, explanation) = if reaches(low, earliest) && reaches(latest, high) {
					(
						Verdict::Fits,
						"The assumed speeds can account for the whole time window.",
					)
				} else if !reaches(high, earliest) {
					(
						Verdict::Conflicts,
						"Even the fastest assumed speed gives a later arrival.",
					)
				} else if !reaches(latest, low) {
					(
						Verdict::Conflicts,
						"Even the slowest assumed speed gives an earlier arrival.",
					)
				} else {
					(
						Verdict::Borderline,
						"The assumed speeds explain only part of the time window.",
					)
				};
				(earliest, latest, verdict, explanation)
			}
			Kind::Horizon => {
				let shortest = horizon_distance(low, 0.0) + horizon_distance(scenario.low, 0.0);
				let longest = horizon_distance(high, 0.0) + horizon_distance(scenario.high, 0.0);
				let (verdict, explanation) = if reaches(shortest, distance) {
					(
						Verdict::Fits,
						"Even the lowest pair of heights puts the target in geometric reach.",
					)
				} else if !reaches(longest, distance) {
					(
						Verdict::Conflicts,
						"Even at both maximum heights, Earth’s curve hides the target.",
					)
				} else {
					(
						Verdict::Borderline,
						"Only some combinations of heights clear Earth’s curve.",
					)
				};
				(shortest / 1000.0, longest / 1000.0, verdict, explanation)
			}
		};
		let (supports, challenges, mixed) = count_groups(&case.evidence, index);
		findings.push(Finding {
			verdict,
			predicted_low,
			predicted_high,
			threshold,
			supports,
			challenges,
			mixed,
			explanation: explanation.into(),
			next_test: next_test(case.kind, verdict).into(),
		});
	}

	let caveat = match case.kind {
		Kind::Journey => {
			"On a spherical Earth the great-circle distance is a lower bound. A longer route raises the average ground speed required."
		}
		Kind::Sound => {
			"This tests timing alone using a spherical Earth and one effective speed. Winds and the actual wave path can change the delay. A pressure peak does not establish audibility."
		}
		Kind::Horizon => {
			"A straight sightline over a smooth sphere excludes terrain and atmospheric refraction. Looming can lift a distant image above the geometric horizon."
		}
	};
	Ok(Report {
		distance_km: distance / 1000.0,
		findings,
		caveat: caveat.into(),
	})
}

// Inclusive endpoints can differ by a few rounding steps when a user enters
// the reported threshold back into a scenario. Scale with the quantities so a
// tiny but nonzero distance still differs from zero.
fn reaches(value: f64, bound: f64) -> bool {
	value >= bound || bound - value <= 4.0 * f64::EPSILON * bound
}

fn distance_m(a: &Place, b: &Place) -> f64 {
	// Longitudes coincide at a pole and ±180° name the same meridian.
	let delta = (a.lon - b.lon).abs();
	let separation = delta.min(360.0 - delta);
	if separation == 0.0 || a.lat.abs() == 90.0 || b.lat.abs() == 90.0 {
		return rad((a.lat - b.lat).abs()) * R_EARTH;
	}
	// Near antipodes, the haversine of the full angle rounds to one.
	// Measure the short arc to the antipode instead.
	if separation > 90.0 && a.lat * b.lat <= 0.0 {
		PI * R_EARTH - geo::distance(rad(a.lat), 0.0, rad(-b.lat), rad(180.0 - separation))
	} else {
		geo::distance(rad(a.lat), 0.0, rad(b.lat), rad(separation))
	}
}

fn target_height(distance: f64, observer: f64) -> Result<f64, String> {
	let remaining = (distance - horizon_distance(observer, 0.0)).max(0.0);
	if reaches(remaining, PI * R_EARTH / 2.0) {
		return Err(
			"No finite target height reaches this far at the stated observer height.".into(),
		);
	}
	let angle = remaining / R_EARTH;
	// R (sec θ − 1), rewritten to retain small heights when cos θ rounds to one.
	Ok(2.0 * R_EARTH * sin(angle / 2.0).powi(2) / cos(angle))
}

fn count_groups(evidence: &[Evidence], index: usize) -> (u32, u32, u32) {
	let mut groups = BTreeMap::new();
	for source in evidence {
		let key = source
			.group
			.split_whitespace()
			.collect::<Vec<_>>()
			.join(" ")
			.to_lowercase();
		let votes = groups.entry(key).or_insert((false, false));
		match source.stances[index] {
			Stance::Supports => votes.0 = true,
			Stance::Challenges => votes.1 = true,
			Stance::Neutral => {}
		}
	}
	let (mut supports, mut challenges, mut mixed) = (0, 0, 0);
	for votes in groups.into_values() {
		match votes {
			(true, false) => supports += 1,
			(false, true) => challenges += 1,
			(true, true) => mixed += 1,
			(false, false) => {}
		}
	}
	(supports, challenges, mixed)
}

fn next_test(kind: Kind, verdict: Verdict) -> &'static str {
	match (kind, verdict) {
		(Kind::Journey, Verdict::Fits) => {
			"Check the recorded route length and divide it by elapsed hours to test the average speed."
		}
		(Kind::Journey, Verdict::Borderline) => {
			"Check which events started and stopped the clock, then narrow the timing window."
		}
		(Kind::Journey, Verdict::Conflicts) => {
			"Compare the required ground speed with a track log, including any stops and detours."
		}
		(Kind::Sound, Verdict::Fits) => {
			"Compare arrival times at a second station using its distance from the same source."
		}
		(Kind::Sound, Verdict::Borderline) => {
			"Synchronize the clocks and compare the same feature of the signal at each station."
		}
		(Kind::Sound, Verdict::Conflicts) => {
			"Check the onset time and estimate how wind along the path would change the delay."
		}
		(Kind::Horizon, Verdict::Fits) => {
			"Check the terrain profile for obstacles between the two points."
		}
		(Kind::Horizon, Verdict::Borderline) => {
			"Measure both heights from the same surface and compare the target top with the required height."
		}
		(Kind::Horizon, Verdict::Conflicts) => {
			"Check both elevations and look for temperature inversions that could bend the light."
		}
	}
}
