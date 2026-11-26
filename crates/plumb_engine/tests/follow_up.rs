//! Regression tests for the defects an independent review found after the first two fixes.
//!
//! Each test names the review's case and states the rule it should have followed. Parts of the API
//! that the fixes added (the display range, groups of inputs that vary together) are reached
//! through JSON, so that these tests also compile, and fail, against the code they were written for.
#![allow(
	missing_docs,
	clippy::unreadable_literal,
	clippy::float_cmp,
	clippy::needless_pass_by_value
)]

use plumb_engine::BreakPointRequest;
use plumb_engine::EngineError;
use plumb_engine::Finding;
use plumb_engine::Inputs;
use plumb_engine::InstrumentId as I;
use plumb_engine::RobustnessRequest;
use plumb_engine::Verdict;
use plumb_engine::break_point;
use plumb_engine::break_point_search;
use plumb_engine::catalogue;
use plumb_engine::evaluate;
use plumb_engine::robustness;
use plumb_engine::vehicles;
use serde_json::Value;
use serde_json::json;

fn fact(f: &Finding, key: &str) -> f64 {
	f.fact(key)
		.unwrap_or_else(|| panic!("no fact {key} in {}", f.summary))
		.value
}

fn bp_request(instrument: &str, inputs: &Inputs, key: &str, goal: &str) -> BreakPointRequest {
	serde_json::from_value(json!({
		"instrument": instrument, "inputs": inputs, "key": key, "goal": goal
	}))
	.expect("a break-point request")
}

/// A field of a serialised answer, for the fields the fixes added.
fn at<T: serde::Serialize>(value: &T, path: &[&str]) -> Value {
	let mut v = serde_json::to_value(value).unwrap();
	for step in path {
		v = v[*step].clone();
	}
	v
}

fn robust_request(value: Value) -> RobustnessRequest {
	serde_json::from_value(value).expect("a robustness request")
}

// ---- 1. launch.ascent: only a bound orbit within tolerance is success ------------------------

fn falcon_to(payload: f64, altitude: f64) -> Inputs {
	vehicles::falcon_9_block_5()
		.inputs_for(I::LaunchAscent)
		.with("payload_mass", payload)
		.with("target_perigee_altitude", altitude)
		.with("target_apogee_altitude", altitude)
}

#[test]
fn an_escape_path_is_not_the_target_orbit() {
	// The review's case: a Falcon 9 with no payload and a 1 000 km circular target was Strained, and
	// said it "reaches at least the target orbit" on a path "from 754.8 km to unbounded".
	let f = evaluate(I::LaunchAscent, &falcon_to(0.0, 1.0e6)).unwrap();
	assert!(!f.verdict.is_consistent(), "{}", f.summary);
	assert_eq!(fact(&f, "reached_orbit"), 0.0);
	assert!(!f.summary.contains("unbounded"), "{}", f.summary);
	assert!(
		!f.summary.contains("reaches the target orbit"),
		"{}",
		f.summary
	);
	assert!(f.summary.contains("escape"), "{}", f.summary);
}

#[test]
fn the_verdict_and_the_summary_of_an_ascent_never_disagree() {
	// The review's second case: a 100 000 km circular target was Strained beside a summary that said
	// the vehicle "does not reach the target orbit". The rule: the verdict is consistent exactly when
	// the summary says the orbit was reached, and success means a bound path within tolerance.
	for (payload, altitude) in [
		(0.0, 1.0e6),
		(0.0, 1.0e8),
		(18_500.0, 200e3),
		(22_800.0, 200e3),
		(30_000.0, 200e3),
	] {
		let f = evaluate(I::LaunchAscent, &falcon_to(payload, altitude)).unwrap();
		let said_reached = f.summary.contains("reaches the target orbit");
		let said_not = f.summary.contains("does not");
		assert_eq!(
			f.verdict.is_consistent(),
			said_reached,
			"payload {payload}, target {altitude}: {:?} beside \"{}\"",
			f.verdict,
			f.summary
		);
		assert!(!(said_reached && said_not), "{}", f.summary);
		assert_eq!(
			fact(&f, "reached_orbit") == 1.0,
			said_reached,
			"{}",
			f.summary
		);
		if said_reached {
			// Success is a bound path whose two extremes are at the target's, to within 2 km.
			assert!(fact(&f, "cutoff_perigee_altitude") >= altitude - 2_000.0 - 1e-6);
			let apogee = f
				.fact("cutoff_apogee_altitude")
				.expect("a bound path has a highest point")
				.value;
			assert!(apogee >= altitude - 2_000.0 - 1e-6);
			assert!(fact(&f, "cutoff_perigee_altitude") >= 0.0);
		}
	}
}

#[test]
fn a_flight_that_misses_the_orbit_breaks_only_when_no_steering_could_save_it() {
	// A Falcon 9 with 30 t for a 200 km orbit, more than the 22.8 t it is rated for. The simple
	// steering plan does not reach the orbit, but the stack, every stage at its vacuum efficiency,
	// could give more than the least speed change energy allows (about 7.7 km/s from 28.5 degrees):
	// what failed may be the plan, so the check cannot tell.
	let f = evaluate(I::LaunchAscent, &falcon_to(30_000.0, 200e3)).unwrap();
	if fact(&f, "reached_orbit") == 0.0 {
		assert!(fact(&f, "most_delta_v") > fact(&f, "energy_floor"));
		assert_eq!(f.verdict, Verdict::CantTell, "{}", f.summary);
	}
	// With 200 t on top the stack cannot give even the energy bound: that is a Breaks no steering
	// can escape, and the summary says why in those terms.
	let f = evaluate(I::LaunchAscent, &falcon_to(200_000.0, 200e3)).unwrap();
	assert!(fact(&f, "most_delta_v") < fact(&f, "energy_floor"));
	assert_eq!(f.verdict, Verdict::Breaks, "{}", f.summary);
	assert!(f.summary.contains("Whatever the steering"), "{}", f.summary);
}

// ---- 2. booster.return: a deceleration is converted once -------------------------------------

#[test]
fn a_deceleration_is_stored_in_si_and_shown_once() {
	// The review's defect: the finding divided by standard gravity and the unit divided again, so
	// 5.56 g was shown as 0.567 g. The stored value is metres per second squared.
	let inputs = vehicles::super_heavy_block_1_2().inputs_for(I::BoosterReturn);
	let f = evaluate(I::BoosterReturn, &inputs).unwrap();
	let decel = f.fact("peak_air_deceleration").unwrap();
	assert_eq!(decel.unit, "m/s²");
	let shown = decel.display.as_ref().expect("shown in g");
	assert_eq!(shown.symbol, "g");
	let in_g = decel.value * shown.scale;
	close(in_g * 9.80665, decel.value, 1e-9, "shown once");
	// A booster falling into thick air at several hundred metres a second is slowed by several g,
	// not by a few tenths: 5 to 6 g is what the review found for a case like this.
	assert!(
		(3.0..8.0).contains(&in_g),
		"{in_g} g stored as {} m/s²",
		decel.value
	);
}

fn close(actual: f64, expected: f64, tolerance: f64, what: &str) {
	assert!(
		(actual - expected).abs() <= tolerance,
		"{what}: {actual} against {expected}"
	);
}

// ---- 3. every instrument says what it rounded ------------------------------------------------

#[test]
fn every_whole_number_input_that_was_rounded_is_declared() {
	// The review's defect: booster.return echoed a rounded engine count without saying so. The rule
	// holds for every whole-number input of every instrument.
	let mut checked = 0;
	for spec in catalogue() {
		for input in spec.inputs.iter().filter(|i| i.whole) {
			let base = input.default_value();
			let given = if base + 0.4 <= input.hard.max {
				base + 0.4
			} else {
				base - 0.4
			};
			let Ok(f) = evaluate(spec.id, &Inputs::new().with(&input.key, given)) else {
				continue;
			};
			let used = f.inputs.get(&input.key).unwrap();
			assert!((used - given).abs() > 1e-9 && used.fract() == 0.0);
			assert!(
				f.assumptions.iter().any(|a| {
					a.key.as_deref() == Some(input.key.as_str()) && a.text.contains("whole number")
				}),
				"{} rounded {} from {given} to {used} without saying so",
				spec.id,
				input.key
			);
			checked += 1;
		}
	}
	assert!(checked >= 4, "only {checked} inputs were exercised");
	// And exactly once.
	let f = evaluate(
		I::BoosterReturn,
		&Inputs::new().with("boostback_engines", 10.4),
	)
	.unwrap();
	let said = f
		.assumptions
		.iter()
		.filter(|a| a.key.as_deref() == Some("boostback_engines"))
		.count();
	assert_eq!(said, 1, "{:?}", f.assumptions);
}

// ---- 4. non-finite numbers are refused in every request ------------------------------------

#[test]
fn a_request_with_a_number_that_is_not_finite_is_refused_with_a_typed_error() {
	for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
		let mut req = bp_request("sight.horizon", &Inputs::new(), "distance", "breaks");
		req.reported = Some(bad);
		assert!(matches!(
			break_point(&req),
			Err(EngineError::NotFinite { .. })
		));
		let mut req = bp_request("sight.horizon", &Inputs::new(), "distance", "breaks");
		req.inputs = Inputs::new().with("distance", bad);
		assert!(break_point(&req).is_err());
		let mut req = bp_request("sight.horizon", &Inputs::new(), "distance", "breaks");
		req.plausible = Some(plumb_engine::Span::new(0.0, bad, 1.0));
		assert!(break_point(&req).is_err());
		let mut rob = robust_request(json!({"instrument": "sight.horizon", "samples": 10}));
		rob.ranges.insert(
			"observer_height".to_owned(),
			plumb_engine::Span::new(1.0, bad, 3.0),
		);
		assert!(robustness(&rob).is_err());
		let mut rob = robust_request(json!({"instrument": "sight.horizon", "samples": 10}));
		rob.inputs = Inputs::new().with("observer_height", bad);
		assert!(robustness(&rob).is_err());
	}
}

// ---- 5. break_point: solved exactly where it can be; else the resolution is stated -----------

#[test]
fn a_band_narrower_than_the_scan_is_found_where_the_boundary_can_be_solved() {
	// The review's case: at 3 km with a 1 000 s delay, no speed uncertainty and a 0.001 s timing
	// allowance, the claim holds only in a band 0.6 m wide near 340 294 m. A 96-point scan missed it
	// and said no value works.
	let start = Inputs::new()
		.with("distance", 3_000.0)
		.with("delay", 1_000.0)
		.with("speed_uncertainty", 0.0)
		.with("delay_timing_tolerance", 0.001);
	let found =
		break_point_search(&bp_request("sound.arrival", &start, "distance", "holds")).unwrap();
	let bp = found.break_point.clone();
	let up = bp.above.as_ref().expect("the band is found");
	let c = fact(
		&evaluate(I::SoundArrival, &start).unwrap(),
		"effective_speed",
	);
	assert!(
		(up.value - c * 1_000.0).abs() < 0.31,
		"{} against {}",
		up.value,
		c * 1_000.0
	);
	assert!(at(&found, &["above", "exact"]) == true && at(&found, &["below", "exact"]) == true);
	// It is a real crossing: Holds at the value, not Holds a hair before it.
	let at = evaluate(I::SoundArrival, &start.clone().with("distance", up.value)).unwrap();
	let before = evaluate(
		I::SoundArrival,
		&start.clone().with("distance", up.value_before),
	)
	.unwrap();
	assert_eq!(at.verdict, Verdict::Holds);
	assert_ne!(before.verdict, Verdict::Holds);
	assert!((up.value - up.value_before).abs() < 1e-6);
}

#[test]
fn an_exact_crossing_is_the_boundary_for_every_goal_and_both_inputs() {
	// The rule: for any start, input and goal, the value is where the goal is met, and the value
	// before it is where it is not, within a hair's breadth.
	let c = (1.4_f64 * 287.05 * 288.15).sqrt();
	let starts = [
		Inputs::new().with("distance", 3_000.0).with("delay", 8.7),
		Inputs::new()
			.with("distance", 20_000.0)
			.with("delay", 60.0)
			.with("speed_uncertainty", 0.05)
			.with("delay_timing_tolerance", 0.5),
		Inputs::new()
			.with("distance", c * 30.0)
			.with("delay", 30.0)
			.with("speed_uncertainty", 0.0),
	];
	let mut crossings = 0;
	for start in &starts {
		for key in ["distance", "delay"] {
			for goal in ["breaks", "strained", "holds", "any_change"] {
				let req = bp_request("sound.arrival", start, key, goal);
				let found = break_point_search(&req).unwrap();
				let bp = found.break_point.clone();
				assert!(
					at(&found, &["above", "exact"]) == true
						&& at(&found, &["below", "exact"]) == true
				);
				let base = evaluate(I::SoundArrival, start).unwrap().verdict;
				for c in [bp.below.as_ref(), bp.above.as_ref()].into_iter().flatten() {
					let at = evaluate(I::SoundArrival, &start.clone().with(key, c.value))
						.unwrap()
						.verdict;
					let before =
						evaluate(I::SoundArrival, &start.clone().with(key, c.value_before))
							.unwrap()
							.verdict;
					let met = |v: Verdict| {
						match (goal, bp.already_met) {
							("breaks", false) => v == Verdict::Breaks,
							("breaks", true) => v != Verdict::Breaks,
							("strained", false) => matches!(v, Verdict::Strained | Verdict::Breaks),
							("strained", true) | ("holds", false) => v == Verdict::Holds,
							("holds", true) => v != Verdict::Holds,
							_ => v != base,
						}
					};
					assert!(met(at), "{key} {goal}: {at:?} at {}", c.value);
					assert!(
						!met(before),
						"{key} {goal}: {before:?} before {}",
						c.value_before
					);
					crossings += 1;
				}
			}
		}
	}
	assert!(crossings >= 20, "only {crossings} crossings were checked");
}

#[test]
fn no_crossing_found_by_a_scan_says_at_this_resolution_never_none_exists() {
	// The bearing only places the source on the globe, so no value of it changes any verdict. It is
	// scanned (there is no exact solution for it), so the answer must say how coarse the scan was.
	let found = break_point_search(&bp_request(
		"sound.arrival",
		&Inputs::new(),
		"bearing_to_source",
		"breaks",
	))
	.unwrap();
	let bp = found.break_point.clone();
	assert!(bp.below.is_none() && bp.above.is_none());
	assert_eq!(at(&found, &["above", "exact"]), json!(false));
	assert!(at(&found, &["above", "probes"]).as_u64().unwrap() > 0);
	assert!(at(&found, &["above", "resolution"]).as_f64().unwrap() > 0.0);
	assert!(bp.summary.contains("at this resolution"), "{}", bp.summary);
	assert!(!bp.summary.contains("anywhere"), "{}", bp.summary);
	assert!(!bp.summary.contains("cannot move"), "{}", bp.summary);

	// Where the boundary is solved exactly, the absence of a crossing is a fact, and says so.
	let found = break_point_search(&bp_request(
		"sound.arrival",
		&Inputs::new()
			.with("distance", 3_000.0)
			.with("delay", 8.7)
			.with("speed_uncertainty", 0.0),
		"distance",
		"breaks",
	))
	.unwrap();
	let bp = found.break_point.clone();
	assert!(bp.below.is_some() || bp.above.is_some());
	// A key that never matters for the verdict but can be solved: none for delay at distance zero.
	let found = break_point_search(&bp_request(
		"sound.arrival",
		&Inputs::new().with("distance", 0.0).with("delay", 8.7),
		"delay",
		"breaks",
	))
	.unwrap();
	assert_eq!(
		at(&found, &["above", "exact"]),
		json!(false),
		"a delay with no distance has no solved boundary"
	);
}

#[test]
fn a_whole_number_dial_crosses_at_a_whole_number() {
	// 7 000 vehicles in an hour: two lanes at the best case's one vehicle a second each (7 200)
	// could pass them, one lane could not. Pushing the lane count down from 4, the check breaks at
	// 1 lane, not at "1.5".
	let inputs = Inputs::new()
		.with("kind", 1.0)
		.with("count", 7_000.0)
		.with("time_available", 3_600.0)
		.with("lanes", 4.0)
		.with("minimum_headway", 1.0);
	let found =
		break_point_search(&bp_request("flow.capacity", &inputs, "lanes", "breaks")).unwrap();
	let c = found
		.break_point
		.below
		.clone()
		.expect("fewer lanes break it");
	assert_eq!(c.value, 1.0, "{c:?}");
	assert_eq!(c.value_before, 2.0, "{c:?}");
	assert!(
		!found.break_point.summary.contains("1.5"),
		"{}",
		found.break_point.summary
	);
	// Each whole number is tried once: there are only 3 below 4.
	assert!(found.below.probes <= 3, "{:?}", found.below);
}

#[test]
fn a_crossing_found_by_a_scan_says_how_finely_it_looked() {
	// route.time has no exact solution, so the time at which a marathon breaks is found by a scan.
	let found = break_point_search(&bp_request(
		"route.time",
		&Inputs::new()
			.with("route_length", 42_195.0)
			.with("time_available", 7_235.0)
			.with("mode", 2.0)
			.with("verified_speed_limit", 7.0)
			.with("route_length_error_bound", 0.0),
		"time_available",
		"breaks",
	))
	.unwrap();
	assert!(found.break_point.below.is_some());
	assert!(found.below.resolution > 0.0);
	assert!(
		found.break_point.summary.contains("could have been missed"),
		"{}",
		found.break_point.summary
	);
}

#[test]
fn values_the_instrument_refuses_widen_the_stated_resolution() {
	// An obstruction must stand nearer than the target (30 km): every value tried beyond it is
	// refused, so nothing is known between 30 km and the end of the range, 20 000 km, and the
	// resolution must say so rather than report the gap between two refused probes.
	let found = break_point_search(&bp_request(
		"sight.obstruction",
		&Inputs::new()
			.with("distance", 30_000.0)
			.with("obstruction_distance", 10_000.0)
			.with("obstruction_height", 0.0),
		"obstruction_distance",
		"any_change",
	))
	.unwrap();
	assert!(found.break_point.above.is_none());
	assert!(
		found.above.resolution >= 2.0e7 - 30_000.0,
		"{:?}",
		found.above
	);
}

#[test]
fn a_crossing_outside_the_plausible_range_on_the_far_side_is_called_outside() {
	// The review: with plausible distances [100, 110, 120] km and a start of 30 km, the 43 km
	// crossing was called "inside the plausible range" because only the near edge was checked.
	let mut req = bp_request(
		"sight.horizon",
		&Inputs::new()
			.with("distance", 30_000.0)
			.with("refraction_upper_bound", 0.2),
		"distance",
		"breaks",
	);
	req.plausible = Some(plumb_engine::Span::new(100_000.0, 110_000.0, 120_000.0));
	let found = break_point_search(&req).unwrap();
	let bp = found.break_point.clone();
	let c = bp.above.as_ref().expect("a crossing above");
	assert!(c.value < 100_000.0);
	assert!(c.outside_plausible, "{}", bp.summary);
	assert!(c.beyond_plausible_edge > 0.0);
	assert_eq!(c.plausible_edge, 100_000.0);
	assert!(
		bp.summary.contains("below the lowest plausible"),
		"{}",
		bp.summary
	);
}

// ---- 6. robustness: the whole denominator, the independence assumption, joint draws ----------

fn sound_request(together: Value) -> Value {
	let c = (1.4_f64 * 287.05 * 288.15).sqrt();
	json!({
		"instrument": "sound.arrival",
		"inputs": {"air_temperature": 288.15, "speed_uncertainty": 0.0, "delay_timing_tolerance": 0.1},
		"vary": [],
		"ranges": {
			"distance": {"low": c * 10.0, "likely": c * 20.0, "high": c * 30.0},
			"delay": {"low": 10.0, "likely": 20.0, "high": 30.0}
		},
		"together": together,
		"samples": 10_000,
		"seed": 2026
	})
}

#[test]
fn inputs_from_one_event_can_vary_together() {
	// The review's case: distance and delay from the same sound. Sampled independently the share is
	// 1.2%; sampled jointly it is 100%, because every sample is the same sound.
	let independent = robustness(&robust_request(sound_request(json!([])))).unwrap();
	let share = independent.share_of_samples_holding.unwrap();
	assert!((share - 0.0122).abs() < 0.005, "{share}");
	assert!(
		independent.summary.contains("independently"),
		"{}",
		independent.summary
	);

	let joint = robustness(&robust_request(sound_request(json!([[
		"distance", "delay"
	]]))))
	.unwrap();
	assert_eq!(
		joint.share_of_samples_holding,
		Some(1.0),
		"{}",
		joint.summary
	);
	assert_eq!(
		at(&joint, &["varied_together"]),
		json!([["distance", "delay"]])
	);
	assert!(
		joint.summary.contains("drawn together"),
		"{}",
		joint.summary
	);

	// Bad groups are refused with a typed error.
	for bad in [
		json!([["distance"]]),
		json!([["distance", "nonsense"]]),
		json!([["distance", "delay"], ["delay", "distance"]]),
	] {
		assert!(
			robustness(&robust_request(sound_request(bad.clone()))).is_err(),
			"{bad}"
		);
	}
}

#[test]
fn the_summary_states_every_draw_in_the_denominator() {
	// The review's case: with 7 501 of 10 000 draws invalid, the headline said 97.76% and left them out.
	let request = robust_request(json!({
		"instrument": "motion.travel",
		"inputs": {"time_available": 60.0, "mode": 7.0},
		"vary": [],
		"ranges": {"time_lost": {"low": 0.0, "likely": 119.0, "high": 120.0}},
		"samples": 10_000,
		"seed": 2026
	}));
	let r = robustness(&request).unwrap();
	assert_eq!(r.counts.invalid, 7_501);
	let all = at(&r, &["share_of_all_samples_holding"]).as_f64().unwrap();
	let judged = r.share_of_samples_holding.unwrap();
	assert!((all - 0.2443).abs() < 0.001, "{all}");
	assert!((judged - 1.0).abs() < f64::EPSILON);
	assert_eq!(r.counts.cant_tell, 56);
	for needed in ["10000", "7501", "impossible", "24.43%", "100%"] {
		assert!(
			r.summary.contains(needed),
			"missing {needed}: {}",
			r.summary
		);
	}
	// Every sample is accounted for.
	let c = r.counts;
	assert_eq!(
		c.holds + c.strained + c.breaks + c.cant_tell + c.invalid + c.upstream_failed,
		r.samples
	);
	// Inputs nobody fixed and nobody varied are named as held at their default.
	let defaults = at(&r, &["held_at_default"]);
	assert!(defaults.as_array().is_some_and(|a| !a.is_empty()));
	assert!(!defaults.as_array().unwrap().contains(&json!("time_lost")));
	assert!(r.summary.contains("held at their default"), "{}", r.summary);
}

// ---- 7. launch.delta_v: a transfer is modelled, with a range, under the energy floor ---------

fn small_rocket(propellant: f64) -> Inputs {
	Inputs::new()
		.with("payload_mass", 0.0)
		.with("stage1_dry_mass", 1_000.0)
		.with("stage1_prop_mass", propellant)
		.with("stage1_isp_sl", 400.0)
		.with("stage1_isp_vac", 400.0)
		.with("stage2_dry_mass", 0.0)
		.with("stage2_prop_mass", 0.0)
		.with("stage3_dry_mass", 0.0)
		.with("stage3_prop_mass", 0.0)
		.with("gravity_loss", 0.0)
		.with("drag_loss", 0.0)
		.with("steering_loss", 0.0)
		.with("first_stage_vacuum_fraction", 1.0)
		.with("launch_latitude", 0.0)
		.with("target_inclination", 0.0)
		.with("target_perigee_altitude", 1.0e8)
		.with("target_apogee_altitude", 1.0e8)
}

#[test]
fn a_high_orbit_costs_what_a_transfer_costs_not_just_what_energy_allows() {
	// The review's case: a 100 000 km circular orbit needs about 11.5 km/s for an ideal flight (a
	// low orbit, then a burn up and a burn to circularise) and 10.55 km/s is the energy bound.
	// A rocket between the two has an inconclusive budget.
	let mut ideal = None;
	for (propellant, expected) in [
		(15_000.0, Verdict::CantTell), // Above the lossless floor, below the transfer estimate
		(17_000.0, Verdict::CantTell), // About 11.4 km/s
		(20_300.0, Verdict::Strained), // about 12.0 km/s
		(27_000.0, Verdict::Holds),    // about 13.1 km/s
	] {
		let f = evaluate(I::LaunchDeltaV, &small_rocket(propellant)).unwrap();
		let required = f.fact("required_delta_v").unwrap();
		ideal = Some(required.value);
		assert_eq!(
			f.verdict,
			expected,
			"{} m/s available: {}",
			fact(&f, "available_delta_v"),
			f.summary
		);
		assert!(
			(11_400.0..11_600.0).contains(&required.value),
			"{}",
			required.value
		);
		// An estimate with a stated range, above the guard.
		assert!(required.low.unwrap() < required.high.unwrap());
		assert!(required.value > fact(&f, "energy_floor"));
		assert!(fact(&f, "transfer_delta_v") > 3_000.0);
	}
	assert!(ideal.is_some());
}

#[test]
fn a_low_orbit_is_not_billed_for_a_parking_orbit_and_a_transfer() {
	use plumb_engine::math::MU_EARTH;
	use plumb_engine::math::R_EARTH;
	// Starship Flight 15's orbit, 276 by 278 km: an ordinary low orbit, climbed into directly. The
	// speed needed is the vis-viva speed at 276 km plus the losses less the spin, nothing more.
	let leo = |perigee: f64, apogee: f64| {
		small_rocket(20_000.0)
			.with("target_perigee_altitude", perigee)
			.with("target_apogee_altitude", apogee)
			.with("gravity_loss", 1_400.0)
			.with("drag_loss", 150.0)
			.with("steering_loss", 100.0)
	};
	let f = evaluate(I::LaunchDeltaV, &leo(276e3, 278e3)).unwrap();
	let (r_p, r_a) = (R_EARTH + 276e3, R_EARTH + 278e3);
	let v_p = (MU_EARTH * (2.0 / r_p - 2.0 / (r_p + r_a))).sqrt();
	let spin = fact(&f, "rotation_bonus");
	close(
		fact(&f, "required_delta_v"),
		v_p + 1_650.0 - spin,
		1e-6,
		"direct climb",
	);
	close(fact(&f, "transfer_delta_v"), 0.0, 0.0, "no transfer");
	close(
		fact(&f, "parking_orbit_altitude"),
		276e3,
		1e-6,
		"no parking orbit",
	);
	// Walking the perigee up from 200 km to 3 000 km, the requirement never jumps where the direct
	// climb gives way to the transfer (a jump would be about 860 m/s, the price of a parking orbit at
	// 200 km rather than 1 000 km).
	let mut last = 0.0;
	for perigee in (200..=3_000).step_by(10).map(|km| f64::from(km) * 1e3) {
		let need = fact(
			&evaluate(I::LaunchDeltaV, &leo(perigee, perigee)).unwrap(),
			"required_delta_v",
		);
		if last > 0.0 {
			assert!((need - last).abs() < 30.0, "{perigee}: {need} after {last}");
		}
		last = need;
	}
}

#[test]
fn the_requirement_is_an_estimate_and_only_the_energy_floor_can_break() {
	// A 100 000 km orbit with the losses left to the engine's defaults: 1 650 m/s likely and 1 070
	// at least. A rocket that can add more than the low end of the range but less than its middle
	// cannot be told apart from one that makes it.
	let target = |propellant: f64| {
		let mut inputs = small_rocket(propellant);
		for k in ["gravity_loss", "drag_loss", "steering_loss"] {
			inputs.0.remove(k);
		}
		inputs
	};
	let probe = evaluate(I::LaunchDeltaV, &target(20_000.0)).unwrap();
	let need = probe.fact("required_delta_v").unwrap();
	let (low, mid) = (need.low.unwrap(), need.value);
	assert!(low < mid);
	// Find propellant loads whose speed lands between low and middle, and below low.
	let available = |p: f64| {
		fact(
			&evaluate(I::LaunchDeltaV, &target(p)).unwrap(),
			"available_delta_v",
		)
	};
	let solve = |want: f64| {
		let (mut lo, mut hi) = (1.0, 1.0e6);
		for _ in 0..200 {
			let m = f64::midpoint(lo, hi);
			if available(m) < want { lo = m } else { hi = m }
		}
		hi
	};
	let between = evaluate(I::LaunchDeltaV, &target(solve(f64::midpoint(low, mid)))).unwrap();
	assert_eq!(between.verdict, Verdict::CantTell, "{}", between.summary);
	assert!(
		between.summary.contains("cannot rule out"),
		"{}",
		between.summary
	);
	let floor = fact(&probe, "energy_floor");
	let below = evaluate(I::LaunchDeltaV, &target(solve(floor - 50.0))).unwrap();
	assert_eq!(below.verdict, Verdict::Breaks, "{}", below.summary);
	// Writing the same estimates explicitly keeps their uncertainty.
	let given = |p: f64| {
		target(p)
			.with("gravity_loss", 1_400.0)
			.with("drag_loss", 150.0)
			.with("steering_loss", 100.0)
	};
	let at = solve(f64::midpoint(low, mid));
	let stated = evaluate(I::LaunchDeltaV, &given(at)).unwrap();
	assert_eq!(stated.verdict, Verdict::CantTell, "{}", stated.summary);
}

#[test]
fn the_requirement_hardly_depends_on_the_parking_orbit_chosen() {
	use plumb_engine::instruments::launch_delta_v::transfer_burns_from;
	use plumb_engine::math::R_EARTH;
	use plumb_engine::math::circular_speed;
	let r_a = R_EARTH + 1.0e8;
	let total = |altitude: f64| {
		let r0 = R_EARTH + altitude;
		let (b1, b2) = transfer_burns_from(r0, r0.min(r_a), r_a);
		circular_speed(r0) + b1 + b2
	};
	let base = total(200e3);
	for altitude in [185e3, 300e3] {
		assert!(
			(total(altitude) / base - 1.0).abs() < 0.02,
			"{altitude}: {} against {base}",
			total(altitude)
		);
	}
}

// ---- 8. vehicle data -------------------------------------------------------------------------

#[test]
fn starship_data_matches_its_cited_figures() {
	let ship = vehicles::starship_v3();
	let thrust = ship.span("stage2_thrust_vac").unwrap();
	// Worked out from the per-engine figures the note cites (Wikipedia's Raptor page): three
	// sea-level engines, scaled to vacuum by 350/330 s, and three vacuum engines.
	let tf = 9.806_65e3;
	let six = |sea: f64, vac: f64| 3.0 * sea * tf * 350.0 / 330.0 + 3.0 * vac * tf;
	let spec_2026 = six(250.0, 275.0);
	let target_2024 = six(280.0, 306.0);
	assert!(
		(thrust.likely / spec_2026 - 1.0).abs() < 0.005,
		"{thrust:?} against {spec_2026}"
	);
	assert!(
		(thrust.high / target_2024 - 1.0).abs() < 0.005,
		"{thrust:?} against {target_2024}"
	);
	assert!(thrust.low <= thrust.likely && thrust.likely <= thrust.high);
	let boostback = ship.span("boostback_engines").unwrap();
	assert!(
		boostback.high >= 32.0,
		"flight 15 relit 32 engines: {boostback:?}"
	);
}

#[test]
fn every_preset_has_its_launch_site_and_direction() {
	for p in vehicles::presets() {
		for key in ["launch_latitude", "launch_longitude", "launch_azimuth"] {
			let span = p
				.span(key)
				.unwrap_or_else(|| panic!("{} has no {key}", p.id));
			assert_eq!(
				span.low, span.high,
				"{} {key} is a choice, not a spread",
				p.id
			);
			let v = p.values.iter().find(|v| v.key == key).unwrap();
			assert!(!v.sources.is_empty(), "{} {key} has no source", p.id);
		}
	}
	// A Starship ascent starts at Starbase in Texas, not the instrument's default pad in Florida.
	let ship = vehicles::starship_v3();
	let lat = ship.span("launch_latitude").unwrap().likely.to_degrees();
	let lon = ship.span("launch_longitude").unwrap().likely.to_degrees();
	assert!((lat - 25.997).abs() < 0.01 && (lon + 97.157).abs() < 0.01);
	let flown = evaluate(I::LaunchAscent, &ship.inputs_for(I::LaunchAscent)).unwrap();
	assert!((flown.inputs.get("launch_latitude").unwrap().to_degrees() - 25.997).abs() < 0.01);
	// Falcon 9 and Saturn V leave from their own pads.
	let f9 = vehicles::falcon_9_block_5();
	assert!((f9.span("launch_latitude").unwrap().likely.to_degrees() - 28.562).abs() < 0.01);
}

#[test]
fn the_flying_200_m_record_is_current() {
	use plumb_engine::instruments::motion_travel::MODES;
	let cyclist = &MODES[2];
	let row = cyclist.ceiling.first().unwrap();
	// Matthew Richardson, 8.857 s, Konya, 15 August 2025 (UCI, as listed on Wikipedia).
	assert!((row.0 - 8.857).abs() < 1e-9);
	assert!((row.1 - 200.0 / 8.857).abs() < 1e-9);
}

// ---- 9. every input has a display range -----------------------------------------------------

#[test]
fn every_input_has_a_display_range_inside_the_hard_range_around_the_plausible_one() {
	let mut spread_checked = 0;
	for spec in serde_json::to_value(catalogue())
		.unwrap()
		.as_array()
		.unwrap()
	{
		for input in spec["inputs"].as_array().unwrap() {
			let key = input["key"].as_str().unwrap();
			let range = |name: &str| {
				let r = &input[name];
				(
					r["min"].as_f64().unwrap_or(f64::NAN),
					r["max"].as_f64().unwrap_or(f64::NAN),
				)
			};
			let (dmin, dmax) = range("display_range");
			let (hmin, hmax) = range("hard");
			let (low, high) = (
				input["plausible"]["low"].as_f64().unwrap(),
				input["plausible"]["high"].as_f64().unwrap(),
			);
			assert!(
				dmin.is_finite() && dmax.is_finite(),
				"{} {key} has no display range",
				spec["id"]
			);
			assert!(
				hmin <= dmin && dmax <= hmax,
				"{key}: wider than the hard range"
			);
			assert!(
				dmin <= low && high <= dmax,
				"{key}: does not show the plausible range"
			);
			assert!(dmin < dmax || hmin == hmax, "{key}: an empty dial");
			if high > low {
				// Room to push past the plausible range, but not by more than one width a side.
				assert!(dmax - dmin <= 3.0 * (high - low) + 1e-9, "{key}");
				if (hmax - hmin) > 10.0 * (high - low) {
					spread_checked += 1;
					assert!(
						(dmax - dmin) < 0.5 * (hmax - hmin),
						"{key}: still mostly hard range"
					);
				}
			}
		}
	}
	assert!(
		spread_checked >= 10,
		"only {spread_checked} wide inputs were checked"
	);

	// The review's example: hover time, 0 to 120 s hard against 2 to 20 s plausible.
	let booster = plumb_engine::describe(I::BoosterReturn);
	let hover = booster
		.inputs
		.iter()
		.find(|i| i.key == "hover_time")
		.unwrap();
	let v = serde_json::to_value(hover).unwrap();
	assert_eq!(v["display_range"]["min"], 0.0);
	assert_eq!(v["display_range"]["max"], 38.0);

	// A preset's own plausible range gives its own display range.
	let ship = vehicles::starship_v3().describe(I::BoosterReturn);
	let thrust = ship
		.inputs
		.iter()
		.find(|i| i.key == "engine_thrust_sl")
		.unwrap();
	let v = serde_json::to_value(thrust).unwrap();
	assert!(v["display_range"]["min"].as_f64().unwrap() <= thrust.plausible.low);
}

// ---- 9. earlier defects: a tilt from defaults, and the tile a shield is judged by ------------

#[test]
fn an_orbit_tilt_left_to_the_defaults_says_it_is_not_a_finding() {
	let assumption = |f: &Finding| {
		f.assumptions
			.iter()
			.find(|a| a.key.as_deref() == Some("heading"))
			.map(|a| a.text.clone())
			.expect("the tilt is explained")
	};
	let defaulted = evaluate(I::OrbitState, &Inputs::new()).unwrap();
	let text = assumption(&defaulted);
	assert!(text.contains("says nothing about the real orbit"), "{text}");
	assert!(text.contains("latitude and the heading"), "{text}");
	let given = evaluate(
		I::OrbitState,
		&Inputs::new()
			.with("latitude", 0.0)
			.with("heading", 2.103_121_7),
	)
	.unwrap();
	let text = assumption(&given);
	assert!(!text.contains("says nothing"), "{text}");
	// cos i = cos 0 · sin(2.1031) gives Flight 15's 30.5 degrees.
	let tilt = fact(&given, "inclination").to_degrees();
	assert!((tilt - 30.5).abs() < 0.05, "{tilt}");
}

#[test]
fn starship_tiles_are_judged_by_their_own_published_temperature() {
	// Wikipedia: Starship's silica tiles "can withstand temperatures of 1,400 °C". At an emissivity
	// of 0.85 a skin at 1 673.15 K sheds ε·σ·T⁴ = 37.8 W/cm².
	let f = evaluate(I::ReentryHeating, &Inputs::new().with("shield", 6.0)).unwrap();
	let sigma = 5.670_374_419e-8;
	close(
		fact(&f, "shield_limit"),
		0.85 * sigma * 1_673.15_f64.powi(4),
		1.0,
		"what the tiles can shed",
	);
}
