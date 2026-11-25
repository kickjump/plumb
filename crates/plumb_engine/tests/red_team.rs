//! Regression tests for the wrong verdicts an independent physics review found in the engine.
//!
//! Each test opens with the review's exact case, then checks the rule that case exposed. Every
//! expected value is worked out here from first principles or from a published figure named
//! beside it, never by running the engine.
// The letters follow the review's notation (r, v, a, ε, μ, k, τ).
#![allow(
	missing_docs,
	clippy::unreadable_literal,
	clippy::many_single_char_names
)]

use std::collections::BTreeMap;
use std::f64::consts::FRAC_PI_2;

use plumb_engine::BreakGoal;
use plumb_engine::BreakPointRequest;
use plumb_engine::EngineError;
use plumb_engine::Finding;
use plumb_engine::Inputs;
use plumb_engine::InstrumentId as I;
use plumb_engine::Margin;
use plumb_engine::RobustnessRequest;
use plumb_engine::Span;
use plumb_engine::Verdict;
use plumb_engine::break_point;
use plumb_engine::describe;
use plumb_engine::evaluate;
use plumb_engine::instruments::motion_travel::MODES;
use plumb_engine::instruments::motion_travel::RECORD_HEADROOM;
use plumb_engine::instruments::sight_horizon::hidden_height;
use plumb_engine::instruments::sight_horizon::horizon_distance;
use plumb_engine::instruments::sun_shadow::LOW_SUN_ELEVATION;
use plumb_engine::instruments::sun_shadow::epoch_seconds;
use plumb_engine::instruments::sun_shadow::sun_position;
use plumb_engine::math::G0;
use plumb_engine::math::MU_EARTH;
use plumb_engine::math::OMEGA_EARTH;
use plumb_engine::math::R_EARTH;
use plumb_engine::math::deg;
use plumb_engine::math::rad;
use plumb_engine::robustness;
use plumb_engine::vehicles::falcon_9_block_5;
use plumb_engine::vehicles::starship_v3;

fn input(values: &[(&str, f64)]) -> Inputs {
	values
		.iter()
		.fold(Inputs::new(), |all, &(key, value)| all.with(key, value))
}

fn fact(finding: &Finding, key: &str) -> f64 {
	finding
		.fact(key)
		.unwrap_or_else(|| panic!("no fact \"{key}\""))
		.value
}

fn margin<'a>(finding: &'a Finding, starting: &str) -> &'a Margin {
	finding
		.margins
		.iter()
		.find(|m| m.label.starts_with(starting))
		.unwrap_or_else(|| panic!("no margin starting \"{starting}\" in {:?}", finding.margins))
}

/// `actual` within `tolerance` of `expected`. A tolerance of zero asks for equality.
fn close(actual: f64, expected: f64, tolerance: f64, what: &str) {
	assert!(
		(actual - expected).abs() <= tolerance,
		"{what}: {actual} against {expected}"
	);
}

// ---- 1. launch.delta_v ----------------------------------------------------------------------

/// Energy's floor on the speed change from the ground to an orbit: the speed of that orbit at
/// ground level from the vis-viva equation, less the launch site's own motion with the Earth.
/// The review's proof: for a craft in flight `w = √(v² + 2μ(1/R − 1/r))` is never below `v` and
/// grows at most as fast as the engines push, so the total speed change is at least `w` at the
/// end minus `w` at the start.
fn energy_bound(perigee: f64, apogee: f64, latitude: f64) -> f64 {
	let a = R_EARTH + f64::midpoint(perigee, apogee);
	(MU_EARTH * (2.0 / R_EARTH - 1.0 / a)).sqrt() - OMEGA_EARTH * R_EARTH * latitude.cos()
}

/// The speed change of the route the instrument models, worked out here independently of it: climb
/// straight into the target if its lowest point is up to 1 000 km high; otherwise climb into a
/// circular parking orbit (200 km from a lowest point of 2 000 km up, and in a straight line from
/// 1 000 km down to 200 km between the two), burn to the target's highest point, and burn there to
/// lift the lowest point.
fn two_burn(perigee: f64, apogee: f64, latitude: f64, losses: f64) -> f64 {
	let (r_p, r_a) = (R_EARTH + perigee, R_EARTH + apogee);
	let h0 = if perigee <= 1_000e3 {
		perigee
	} else if perigee >= 2_000e3 {
		200e3
	} else {
		1_000e3 - (perigee - 1_000e3) * 0.8
	};
	let r0 = R_EARTH + h0;
	let (a_t, a) = (f64::midpoint(r0, r_a), f64::midpoint(r_p, r_a));
	let v = |r: f64, a: f64| (MU_EARTH * (2.0 / r - 1.0 / a)).sqrt();
	let v_c = (MU_EARTH / r0).sqrt();
	let bonus = OMEGA_EARTH * R_EARTH * latitude.cos();
	v_c - bonus + losses + (v(r0, a_t) - v_c) + (v(r_a, a) - v(r_a, a_t))
}

/// The review's vehicle: one stage of 1 000 kg dry and 1 000 kg of propellant at 400 s, launched
/// from the equator into an orbit with no tilt.
fn small_single_stage() -> Inputs {
	input(&[
		("stage1_dry_mass", 1_000.0),
		("stage1_prop_mass", 1_000.0),
		("stage1_isp_sl", 400.0),
		("stage1_isp_vac", 400.0),
		("stage2_prop_mass", 0.0),
		("payload_mass", 0.0),
		("launch_latitude", 0.0),
		("target_inclination", 0.0),
	])
}

#[test]
fn an_orbit_never_costs_less_speed_than_energy_allows() {
	// The review's case: a circular orbit 100 000 km up, straight to it from the equator, with
	// no losses. It used to hold, at 1.471 km/s "needed" against 2.719 km/s available.
	let f = evaluate(
		I::LaunchDeltaV,
		&small_single_stage()
			.with("target_perigee_altitude", 100.0e6)
			.with("target_apogee_altitude", 100.0e6)
			.with("gravity_loss", 0.0)
			.with("drag_loss", 0.0)
			.with("steering_loss", 0.0),
	)
	.unwrap();
	assert_eq!(f.verdict, Verdict::Breaks, "{}", f.summary);
	close(
		fact(&f, "available_delta_v"),
		400.0 * G0 * 2.0_f64.ln(),
		1e-9,
		"the rocket equation for a mass ratio of 2",
	);
	// The review's own figure for an ideal flight (a low orbit, then a transfer, with no losses)
	// is "about 11.5 km/s"; the requirement is that estimate, above the 10.55 km/s energy floor.
	close(
		fact(&f, "required_delta_v"),
		two_burn(100.0e6, 100.0e6, 0.0, 0.0),
		1e-6,
		"the requirement",
	);
	assert!(
		(11_400.0..11_600.0).contains(&fact(&f, "required_delta_v")),
		"{}",
		fact(&f, "required_delta_v")
	);
	assert!(fact(&f, "required_delta_v") > fact(&f, "energy_floor"));
	assert!(
		f.fact("required_delta_v").unwrap().high.unwrap()
			> f.fact("required_delta_v").unwrap().low.unwrap(),
		"the requirement is an estimate with a stated range"
	);
	close(
		fact(&f, "energy_floor"),
		energy_bound(100.0e6, 100.0e6, 0.0),
		1e-9,
		"the bound the engine reports",
	);
	close(
		fact(&f, "max_payload"),
		0.0,
		0.0,
		"no payload at all gets there",
	);
	// The summary names the route and the losses it counts: a climb to the parking orbit, the two
	// burns, and the (zero) losses entered.
	assert!(f.summary.contains("parking orbit"), "{}", f.summary);
	assert!(f.summary.contains("two burns"), "{}", f.summary);
	assert!(f.summary.contains("0 km/s of losses"), "{}", f.summary);

	// The rule: whatever losses are entered, the requirement is the larger of the two-burn estimate
	// and the energy bound, so it is never below the bound. (This rocket's 2.7 km/s reaches none of
	// these orbits, with or without losses.)
	for (perigee, apogee) in [
		(200e3, 200e3),
		(2.0e6, 2.0e6),
		(35_786e3, 35_786e3),
		(500e3, 50.0e6),
		(100e6, 100e6),
	] {
		for (gravity, drag, steering) in [
			(0.0, 0.0, 0.0),
			(1_000.0, 150.0, 100.0),
			(6_000.0, 3_000.0, 3_000.0),
		] {
			let f = evaluate(
				I::LaunchDeltaV,
				&small_single_stage()
					.with("target_perigee_altitude", perigee)
					.with("target_apogee_altitude", apogee)
					.with("gravity_loss", gravity)
					.with("drag_loss", drag)
					.with("steering_loss", steering),
			)
			.unwrap();
			let budget = two_burn(perigee, apogee, 0.0, gravity + drag + steering);
			close(
				fact(&f, "required_delta_v"),
				budget.max(energy_bound(perigee, apogee, 0.0)),
				1e-6,
				"the larger of the two-burn estimate and the bound",
			);
			assert!(fact(&f, "required_delta_v") >= energy_bound(perigee, apogee, 0.0) - 1e-6);
			assert_eq!(f.verdict, Verdict::Breaks, "{}", f.summary);
		}
	}
}

#[test]
fn the_loss_budget_still_governs_a_low_orbit_and_the_launch_site_counts() {
	// Falcon 9 to low Earth orbit: its budget of 9.03 km/s is far above the 7.62 km/s that energy
	// alone demands from its site, so for a low orbit nothing has changed.
	let f = evaluate(
		I::LaunchDeltaV,
		&falcon_9_block_5().inputs_for(I::LaunchDeltaV),
	)
	.unwrap();
	let orbit_speed = (MU_EARTH / (R_EARTH + 200e3)).sqrt();
	// The preset's pad is Cape Canaveral SLC-40, 28.562 degrees north.
	let latitude = rad(28.562);
	let bonus = OMEGA_EARTH * R_EARTH * latitude.cos();
	close(
		fact(&f, "required_delta_v"),
		orbit_speed + 1_650.0 - bonus,
		1e-6,
		"orbital speed and 1.65 km/s of losses, less the Earth's spin",
	);
	close(
		fact(&f, "energy_floor"),
		energy_bound(200e3, 200e3, latitude),
		1e-9,
		"the bound from a site at 28.562° of latitude",
	);
	assert_eq!(f.verdict, Verdict::Strained, "{}", f.summary);
	assert!(f.summary.contains("of losses"), "{}", f.summary);

	// A site that is not on the equator turns more slowly, so its bound is that much higher.
	let f = evaluate(
		I::LaunchDeltaV,
		&small_single_stage()
			.with("launch_latitude", rad(28.5))
			.with("target_inclination", rad(51.6))
			.with("target_perigee_altitude", 100.0e6)
			.with("target_apogee_altitude", 100.0e6),
	)
	.unwrap();
	close(
		fact(&f, "required_delta_v"),
		two_burn(100.0e6, 100.0e6, rad(28.5), 1_650.0) + OMEGA_EARTH * R_EARTH * rad(28.5).cos()
			- OMEGA_EARTH * R_EARTH * rad(51.6).cos(),
		1e-6,
		"the two-burn estimate with the site's own speed taken off",
	);
}

// ---- 2. orbit.state ------------------------------------------------------------------------

#[test]
fn a_path_that_meets_the_ground_is_no_orbit_whatever_the_floor() {
	// The review's case: 400 km up, at rest, with the floor set to the ground itself. It used to
	// hold, with a low point 6 371 km underground and an unbounded high point.
	let f = evaluate(
		I::OrbitState,
		&input(&[("altitude", 400e3), ("speed", 0.0), ("orbit_floor", 0.0)]),
	)
	.unwrap();
	assert_eq!(f.verdict, Verdict::Breaks, "{}", f.summary);
	close(fact(&f, "class"), 0.0, 0.0, "suborbital");
	// From rest, the highest point is where the craft already is.
	close(fact(&f, "apogee_altitude"), 400_000.0, 1e-6, "apogee");
	assert!(!f.summary.contains("unbounded"), "{}", f.summary);

	// The rule: a path whose lowest point is underground is never an orbit, whatever the floor says.
	for (speed, climb, kind) in [
		(2_400.0, 0.0, "level"),
		(7_000.0, 0.0, "level"),
		(3_000.0, 30.0, "climbing"),
		(500.0, -45.0, "descending"),
	] {
		for floor in [0.0, 1.0, 150e3] {
			let f = evaluate(
				I::OrbitState,
				&input(&[
					("altitude", 400e3),
					("speed", speed),
					("flight_path_angle", rad(climb)),
					("orbit_floor", floor),
				]),
			)
			.unwrap();
			assert!(fact(&f, "perigee_altitude") < 0.0, "{kind} at {speed} m/s");
			assert_eq!(
				f.verdict,
				Verdict::Breaks,
				"{kind} at {speed} m/s, floor {floor}: {}",
				f.summary
			);
			assert_ne!(fact(&f, "class"), 2.0, "never the orbital class");
			assert_eq!(
				margin(&f, "Keeping the lowest point").status,
				Verdict::Breaks
			);
		}
	}

	// The floor is still the person's to set: a path that clears the ground is an orbit when they
	// say the ground is the line.
	let f = evaluate(
		I::OrbitState,
		&input(&[
			("altitude", 400e3),
			("speed", (MU_EARTH / (R_EARTH + 400e3)).sqrt()),
			("orbit_floor", 0.0),
		]),
	)
	.unwrap();
	assert_eq!(f.verdict, Verdict::Holds, "{}", f.summary);
}

#[test]
fn a_straight_up_or_down_path_has_its_highest_point_from_energy() {
	// The review's case: climbing straight up at 1 000 m/s from 400 km. Its high point used to be
	// reported as unbounded.
	let straight = |altitude: f64, speed: f64| {
		evaluate(
			I::OrbitState,
			&input(&[
				("altitude", altitude),
				("speed", speed),
				("flight_path_angle", FRAC_PI_2),
			]),
		)
		.unwrap()
	};
	let f = straight(400e3, 1_000.0);
	assert_eq!(f.verdict, Verdict::Breaks, "{}", f.summary);
	// Energy: 1/r_a = 1/r − v²/(2μ). The craft reaches about 458 km and falls back.
	let r = R_EARTH + 400e3;
	let highest = 1.0 / (1.0 / r - 1_000.0_f64.powi(2) / (2.0 * MU_EARTH)) - R_EARTH;
	close(highest, 458_000.0, 500.0, "about 458 km");
	close(fact(&f, "apogee_altitude"), highest, 1e-6, "apogee");
	assert!(!f.summary.contains("unbounded"), "{}", f.summary);
	assert!(f.summary.contains("straight"), "{}", f.summary);
	// A straight line has no plane to tilt and does not go round.
	assert!(
		f.fact("inclination").is_none(),
		"no tilt for a straight line"
	);
	assert!(f.fact("period").is_none(), "no lap for a straight line");

	// The rule for any path without sideways motion: while it is bound, its highest point is the
	// radius at which all its speed has turned to height, r = −μ/ε; past escape speed it has none.
	for altitude in [100e3, 400e3, 1_000e3, 36e6] {
		let r = R_EARTH + altitude;
		for speed in [0.0, 1.0, 100.0, 1_000.0, 5_000.0] {
			let f = straight(altitude, speed);
			let energy = 0.5 * speed * speed - MU_EARTH / r;
			if energy < 0.0 {
				close(
					fact(&f, "apogee_altitude"),
					-MU_EARTH / energy - R_EARTH,
					1e-6,
					"highest point from energy alone",
				);
				assert!(f.fact("inclination").is_none());
			} else {
				assert!(f.fact("apogee_altitude").is_none(), "it does not come back");
			}
		}
	}
}

#[test]
fn a_straight_fall_faster_than_escape_speed_is_a_fall_not_an_escape() {
	// The review's third case: 400 km up, straight down, at escape speed plus 500 m/s. It used to
	// be called an escape.
	let r = R_EARTH + 400e3;
	let f = evaluate(
		I::OrbitState,
		&input(&[
			("altitude", 400e3),
			("speed", (2.0 * MU_EARTH / r).sqrt() + 500.0),
			("flight_path_angle", -FRAC_PI_2),
		]),
	)
	.unwrap();
	assert_eq!(f.verdict, Verdict::Breaks, "{}", f.summary);
	assert_ne!(fact(&f, "class"), 3.0, "not the escaping class");
	assert!(!f.summary.contains("never closes"), "{}", f.summary);
	assert!(f.summary.contains("meets the ground"), "{}", f.summary);
}

// ---- 3. motion.travel ----------------------------------------------------------------------

/// A journey of exactly `metres` along the equator in `seconds`, by the kind of traveller `mode`.
fn straight_run(metres: f64, seconds: f64, mode: u8) -> Finding {
	evaluate(
		I::MotionTravel,
		&input(&[
			("from_latitude", 0.0),
			("from_longitude", 0.0),
			("to_latitude", 0.0),
			("to_longitude", metres / R_EARTH),
			("time_available", seconds),
			("route_factor", 1.0),
			("mode", f64::from(mode)),
		]),
	)
	.unwrap()
}

#[test]
fn a_record_is_never_faster_than_the_ceiling_taken_from_it() {
	// The review's two: El Guerrouj's 1 500 m in 3:26.00 and a marathon at the record (2:00:35 when
	// reviewed, 1:59:30 since Sawe's run in London in April 2026; World Athletics). Both used to
	// break against ceilings of 7.28 and 5.83 m/s.
	for (metres, seconds) in [(1_500.0, 206.0), (42_195.0, 7_170.0)] {
		let f = straight_run(metres, seconds, 2);
		assert_eq!(f.verdict, Verdict::Strained, "{}", f.summary);
		close(
			fact(&f, "speed_ceiling"),
			metres / seconds * RECORD_HEADROOM,
			1e-12,
			"the ceiling is the record's own speed, plus the allowance for records falling",
		);
	}
	// The record this replaced is 65 seconds slower, so it is still consistent (and still strained).
	let old = straight_run(42_195.0, 7_235.0, 2);
	assert!(old.verdict.is_consistent(), "{}", old.summary);

	// The rule, for every row of the tables that comes from a record: the ceiling is that
	// record's distance over its own time at full precision, and the record is consistent with it.
	let tables: [(usize, &[(f64, f64)]); 3] = [
		(
			1,
			&[
				(9.58, 100.0),
				(19.19, 200.0),
				(43.03, 400.0),
				(100.91, 800.0),
				(206.0, 1_500.0),
				(755.36, 5_000.0),
				(1571.0, 10_000.0),
				(7_170.0, 42_195.0),
				(21_935.0, 100_000.0),
				(86_400.0, 319_614.0),
			],
		),
		(0, &[(4_570.0, 20_000.0), (12_753.0, 50_000.0)]),
		(
			2,
			&[
				(8.857, 200.0),
				(55.433, 1_000.0),
				(238.85, 4_000.0),
				(3_600.0, 56_792.0),
			],
		),
	];
	for (table, rows) in tables {
		let mode = &MODES[table];
		for &(seconds, metres) in rows {
			let row = mode
				.ceiling
				.iter()
				.find(|&&(at, _)| (at - seconds).abs() < 1e-12)
				.unwrap_or_else(|| panic!("no {} row at {seconds} s", mode.name));
			close(
				row.1,
				metres / seconds,
				0.0,
				&format!("{} at {seconds} s", mode.name),
			);
			close(
				mode.ceiling_at(seconds),
				metres / seconds * RECORD_HEADROOM,
				1e-12,
				&format!("{}: the ceiling at {seconds} s", mode.name),
			);
			let f = straight_run(metres, seconds, mode.code);
			assert!(
				f.verdict.is_consistent(),
				"{metres} m in {seconds} s by {}: {}",
				mode.name,
				f.summary
			);
		}
	}

	// Beyond the allowance, faster than the record breaks: 1 500 m in 202 s is 2 % up on the
	// record, and the marathon in 7 000 s is 3 % up.
	assert_eq!(straight_run(1_500.0, 202.0, 2).verdict, Verdict::Breaks);
	assert_eq!(straight_run(42_195.0, 7_000.0, 2).verdict, Verdict::Breaks);
	assert_eq!(straight_run(1_500.0, 240.0, 2).verdict, Verdict::Holds);
}

// ---- 4. sound.arrival ----------------------------------------------------------------------

/// Speed of sound in dry air: √(γ·R·T) with γ = 1.4 and R = 287.05287 J/(kg·K).
fn sound_speed(celsius: f64) -> f64 {
	(1.4 * 287.052_87 * (celsius + 273.15)).sqrt()
}

#[test]
fn a_delay_is_judged_against_the_exact_interval_the_speed_of_sound_allows() {
	// The review's case: 34 029.399 m, 15 °C, no wind, the speed of sound known only to half
	// either way, the delay timed exactly. The delays sound needs run from 66.67 s to 200 s.
	let case = |delay: f64, uncertainty: f64, timing: f64| {
		evaluate(
			I::SoundArrival,
			&input(&[
				("distance", 34_029.399),
				("delay", delay),
				("air_temperature", 288.15),
				("wind_along_path", 0.0),
				("speed_uncertainty", uncertainty),
				("delay_timing_tolerance", timing),
			]),
		)
		.unwrap()
	};
	let c = sound_speed(15.0);
	let f = case(190.0, 0.5, 0.0);
	let expected = f.fact("expected_delay").unwrap();
	close(expected.value, 100.0, 1e-5, "the nominal delay");
	close(
		expected.low.unwrap(),
		34_029.399 / (1.5 * c),
		1e-9,
		"the early end",
	);
	close(
		expected.high.unwrap(),
		34_029.399 / (0.5 * c),
		1e-9,
		"the late end",
	);
	assert_eq!(f.verdict, Verdict::Holds, "{}", f.summary);
	let g = case(60.0, 0.5, 0.0);
	assert_eq!(g.verdict, Verdict::Breaks, "{}", g.summary);
	// Each side of the nominal delay has its own room: t / (1 + u) early, t / (1 − u) late.
	close(
		margin(&g, "Gap").available,
		expected.value / 3.0,
		1e-9,
		"the early side's allowance",
	);
	close(
		margin(&f, "Gap").available,
		expected.value,
		1e-9,
		"the late side's allowance",
	);

	// Near the ends at the default 3 %: a delay the old single allowance kept out, and one it let in.
	assert!(case(103.05, 0.03, 0.0).verdict.is_consistent());
	assert_eq!(case(97.05, 0.03, 0.0).verdict, Verdict::Breaks);
	assert!(case(103.15, 0.03, 0.1).verdict.is_consistent());
	assert_eq!(case(96.95, 0.03, 0.1).verdict, Verdict::Breaks);

	// The rule: a delay fits exactly when it lies in d / (c(1 + u)) − τ to d / (c(1 − u)) + τ.
	for uncertainty in [0.0, 0.03, 0.1, 0.5] {
		for timing in [0.0, 0.1, 2.0] {
			let t = expected.value;
			let low = t / (1.0 + uncertainty) - timing;
			let high = t / (1.0 - uncertainty) + timing;
			for step in 30..=300 {
				let delay = t * f64::from(step) / 100.0;
				if (delay - low).abs() < 1e-6 || (delay - high).abs() < 1e-6 {
					continue;
				}
				let f = case(delay, uncertainty, timing);
				assert_ne!(f.verdict, Verdict::CantTell);
				assert_eq!(
					f.verdict.is_consistent(),
					(low..=high).contains(&delay),
					"delay {delay} s, speed known to {uncertainty}, timed to {timing} s: {}",
					f.summary
				);
			}
		}
	}
}

#[test]
fn the_distances_a_delay_allows_are_the_ones_the_verdict_accepts() {
	// A delay of 100 s timed to 10 s either way, with the speed of sound known to 30 % either way.
	let c = sound_speed(15.0);
	let sight = |distance: f64| {
		evaluate(
			I::SoundArrival,
			&input(&[
				("distance", distance),
				("delay", 100.0),
				("air_temperature", 288.15),
				("wind_along_path", 0.0),
				("speed_uncertainty", 0.3),
				("delay_timing_tolerance", 10.0),
			]),
		)
		.unwrap()
	};
	let f = sight(0.0);
	let (nearest, farthest) = (c * 0.7 * 90.0, c * 1.3 * 110.0);
	let ring = |starting: &str| {
		f.geometry
			.rings
			.iter()
			.find(|r| r.label.starts_with(starting))
			.unwrap_or_else(|| panic!("no ring starting \"{starting}\""))
			.radius_m
	};
	close(ring("Nearest"), nearest, 1e-6, "the nearest ring");
	close(ring("Farthest"), farthest, 1e-6, "the farthest ring");
	let implied = f.fact("implied_distance").unwrap();
	close(implied.low.unwrap(), nearest, 1e-6, "the nearest distance");
	close(
		implied.high.unwrap(),
		farthest,
		1e-6,
		"the farthest distance",
	);
	for (distance, fits) in [
		(nearest * 0.999, false),
		(nearest * 1.001, true),
		(farthest * 0.999, true),
		(farthest * 1.001, false),
	] {
		assert_eq!(
			sight(distance).verdict.is_consistent(),
			fits,
			"distance {distance} m"
		);
	}
}

// ---- 5. sight.horizon ----------------------------------------------------------------------

/// Ground distance from height `h` to the horizon over a sphere of radius `R`, with straight rays.
fn horizon_arc(h: f64) -> f64 {
	R_EARTH * (R_EARTH / (R_EARTH + h)).acos()
}

fn sight_from(eye: f64, top: f64, k: f64, distance: f64) -> Finding {
	evaluate(
		I::SightHorizon,
		&input(&[
			("observer_height", eye),
			("target_height", top),
			("distance", distance),
			("refraction_coefficient", k),
		]),
	)
	.unwrap()
}

#[test]
fn a_sight_distance_is_measured_along_the_ground() {
	// The review's case: 40 000 km up, a target at sea level, said to be 10 000 km away along the
	// ground, no bending of light. It used to hold against a 45 931 km limit, which is the straight
	// line from the eye to the horizon; along the ground the limit is R·arccos(R / (R + h)).
	let f = sight_from(40.0e6, 0.0, 0.0, 10.0e6);
	assert_eq!(f.verdict, Verdict::Breaks, "{}", f.summary);
	close(
		fact(&f, "max_sight_distance"),
		9_129e3,
		1e3,
		"about 9 129 km",
	);
	close(
		fact(&f, "max_sight_distance"),
		horizon_arc(40.0e6),
		1e-6,
		"R·arccos(R / (R + h))",
	);
	close(
		margin(&f, "Distance claimed").available,
		horizon_arc(40.0e6),
		1e-6,
		"the verdict uses that limit",
	);
	close(
		(2.0 * R_EARTH * 40.0e6 + 40.0e6 * 40.0e6).sqrt(),
		45_931e3,
		1e3,
		"the straight line, for contrast",
	);
	close(
		fact(&f, "visible_fraction"),
		0.0,
		1e-12,
		"nothing of a target at sea level shows",
	);

	// From 400 km the limit is about 2 201 km, so 2 250 km is out of sight.
	let f = sight_from(400e3, 0.0, 0.0, 2.25e6);
	assert_eq!(f.verdict, Verdict::Breaks, "{}", f.summary);
	close(
		fact(&f, "max_sight_distance"),
		horizon_arc(400e3),
		1e-6,
		"R·arccos(R / (R + h))",
	);
	close(
		fact(&f, "max_sight_distance"),
		2_201e3,
		1e3,
		"about 2 201 km",
	);

	// For a low eye the two measures agree closely, which is why the old numbers looked right:
	// 3.57·√h km without bending and 3.86·√h km with a refraction coefficient of 1/7.
	close(
		horizon_distance(1.7, 0.0),
		3.57 * 1.7_f64.sqrt() * 1_000.0,
		20.0,
		"a 1.7 m eye, straight rays",
	);
	close(
		horizon_distance(1.7, 1.0 / 7.0),
		3.86 * 1.7_f64.sqrt() * 1_000.0,
		50.0,
		"a 1.7 m eye, bent rays",
	);
}

/// The rings on the globe for one observer, object and refraction, with the limits they must
/// match: the farthest the top could be seen, and the observer's own horizon.
fn check_sight_rings(eye: f64, top: f64, k: f64) -> (f64, f64) {
	let what = format!("eye {eye} m, top {top} m, refraction {k}");
	let f = sight_from(eye, top, k, 0.0);
	let (limit, own) = (fact(&f, "max_sight_distance"), fact(&f, "horizon_distance"));
	// The rings drawn on the globe are the limits the verdict uses.
	let ring = |starting: &str| {
		f.geometry
			.rings
			.iter()
			.find(|r| r.label.starts_with(starting))
			.unwrap_or_else(|| panic!("no ring starting \"{starting}\""))
			.radius_m
	};
	close(
		ring("Farthest"),
		limit,
		1e-9,
		&format!("{what}: the farthest ring"),
	);
	close(
		ring("Observer"),
		own,
		1e-9,
		&format!("{what}: the horizon ring"),
	);
	if k == 0.0 {
		close(own, horizon_arc(eye), 1e-6, &format!("{what}: own horizon"));
		close(
			limit,
			horizon_arc(eye) + horizon_arc(top),
			1e-6,
			&format!("{what}: both horizons"),
		);
	} else {
		// Bending light downward only ever lets one see farther.
		let straight = fact(&sight_from(eye, top, 0.0, 0.0), "max_sight_distance");
		assert!(
			limit > straight || straight <= 0.0,
			"{what}: bending shortened the sight"
		);
	}
	(limit, own)
}

/// The hidden height and the verdict for one observer, object and refraction, given those limits.
fn check_sight_hidden(eye: f64, top: f64, k: f64, limit: f64, own: f64) {
	let what = format!("eye {eye} m, top {top} m, refraction {k}");
	if limit <= 0.0 {
		return;
	}
	// Up to the observer's own horizon nothing is hidden.
	if own > 0.0 {
		let clear = sight_from(eye, top, k, 0.5 * own);
		close(
			fact(&clear, "hidden_height"),
			0.0,
			0.0,
			&format!("{what}: clear"),
		);
	}
	// Beyond the limit no ray reaches the top, so nothing of it shows. The verdict only breaks
	// once the claim is past the reach at the strongest plausible bending of light as well.
	let beyond = sight_from(eye, top, k, limit * (1.0 + 1e-6));
	assert!(
		!beyond.verdict.is_consistent(),
		"{what}: {}",
		beyond.summary
	);
	let strongest = horizon_distance(eye, 0.2) + horizon_distance(top, 0.2);
	let out_of_sight = sight_from(eye, top, k, strongest * (1.0 + 1e-6));
	assert_eq!(
		out_of_sight.verdict,
		Verdict::Breaks,
		"{what}: {}",
		out_of_sight.summary
	);
	close(
		fact(&beyond, "visible_fraction"),
		0.0,
		1e-12,
		&format!("{what}: nothing beyond the limit"),
	);
	close(
		fact(&beyond, "hidden_height"),
		top,
		1e-9 * top.max(1.0),
		&format!("{what}: all of it hidden"),
	);
	if top <= 0.0 {
		// Something at ground level is in sight up to the observer's own horizon, no farther.
		close(limit, own, 1e-9, &format!("{what}: ground-level limit"));
		let inside = sight_from(eye, top, k, own * (1.0 - 1e-6));
		assert!(inside.verdict.is_consistent(), "{what}: {}", inside.summary);
		close(
			fact(&inside, "visible_fraction"),
			1.0,
			0.0,
			&format!("{what}: in sight inside the horizon"),
		);
		return;
	}
	// Half way between the observer's horizon and the limit some of the object is hidden, and the
	// share that shows is the rest.
	let halfway = sight_from(eye, top, k, own + 0.5 * (limit - own));
	assert!(
		halfway.verdict.is_consistent(),
		"{what}: {}",
		halfway.summary
	);
	let hidden = fact(&halfway, "hidden_height");
	assert!(
		(0.0..top).contains(&hidden),
		"{what}: {hidden} of {top} hidden"
	);
	close(
		fact(&halfway, "visible_fraction"),
		1.0 - hidden / top,
		1e-12,
		&format!("{what}: the share that shows"),
	);
	// A hair inside the limit a sliver shows.
	let edge = sight_from(eye, top, k, own + (limit - own) * (1.0 - 1e-6));
	assert!(edge.verdict.is_consistent(), "{what}: {}", edge.summary);
	close(
		fact(&edge, "visible_fraction"),
		0.0,
		1e-5,
		&format!("{what}: a sliver at the limit"),
	);
}

#[test]
fn the_verdict_the_hidden_height_and_the_rings_tell_one_story() {
	// The rule: with and without refraction, with the observer and the object at any heights.
	for eye in [0.0, 1.7, 30.0, 2_820.0, 100e3, 400e3, 40.0e6] {
		for top in [0.0, 100.0, 3_867.0, 400e3] {
			for k in [0.0, 0.13, 0.2] {
				let (limit, own) = check_sight_rings(eye, top, k);
				check_sight_hidden(eye, top, k, limit, own);
			}
		}
	}
}

#[test]
fn the_hidden_height_follows_the_curve_past_the_horizon() {
	// With straight rays, a line of sight that grazes the ground at the observer's horizon is
	// R·(1 / cos β − 1) above the surface at an angle β beyond it.
	for (eye, top) in [(1.7, 100.0), (2_820.0, 3_867.0), (0.0, 400e3)] {
		for beyond in [50e3, 200e3, 1.0e6] {
			let expected = R_EARTH * ((beyond / R_EARTH).cos().recip() - 1.0);
			close(
				hidden_height(eye, top, horizon_arc(eye) + beyond, 0.0),
				expected,
				1e-9 * expected.max(1.0),
				&format!("eye {eye} m, {beyond} m past the horizon"),
			);
		}
		close(
			hidden_height(eye, top, horizon_arc(eye), 0.0),
			0.0,
			1e-9,
			&format!("eye {eye} m, at its horizon"),
		);
	}
}

// ---- 6. sun.shadow -------------------------------------------------------------------------

/// The sun's height above the horizon by the US Naval Observatory's approximate method
/// (`aa.usno.navy.mil/faq/sun_approx`), the review's independent check.
fn usno_sun_elevation(epoch: f64, latitude: f64, longitude: f64) -> f64 {
	let d = epoch / 86_400.0 + 2_440_587.5 - 2_451_545.0;
	let mean_anomaly = rad(357.529 + 0.985_600_28 * d);
	let mean_longitude = 280.459 + 0.985_647_36 * d;
	let ecliptic_longitude =
		rad(mean_longitude + 1.915 * mean_anomaly.sin() + 0.020 * (2.0 * mean_anomaly).sin());
	let obliquity = rad(23.439 - 0.000_000_36 * d);
	let declination = (obliquity.sin() * ecliptic_longitude.sin()).asin();
	let right_ascention =
		(obliquity.cos() * ecliptic_longitude.sin()).atan2(ecliptic_longitude.cos());
	let hour_angle = rad(280.460_618_37 + 360.985_647_366_29 * d) + longitude - right_ascention;
	(latitude.sin() * declination.sin() + latitude.cos() * declination.cos() * hour_angle.cos())
		.asin()
}

#[test]
fn a_sun_above_the_horizon_casts_a_shadow_however_low_it_is() {
	// The review's case: the equator on the Greenwich meridian, 20 March 2024 at 06:09 UTC, a
	// 1 m post, a shadow of about 142 m. It used to break, with the sun said to be below the
	// horizon while the finding's own number put it at +0.409°.
	let t = epoch_seconds(2024, 3, 20, 6, 9, 0);
	let f = evaluate(
		I::SunShadow,
		&input(&[
			("time", t),
			("latitude", 0.0),
			("longitude", 0.0),
			("object_height", 1.0),
			("observed_shadow_length", 142.0),
		]),
	)
	.unwrap();
	let elevation = fact(&f, "sun_elevation");
	assert!(elevation > 0.0, "the sun is above the horizon");
	close(
		deg(elevation),
		0.409,
		0.001,
		"the engine's own height of the sun",
	);
	close(
		deg(usno_sun_elevation(t, 0.0, 0.0)),
		deg(elevation),
		0.01,
		"USNO's method agrees to a hundredth of a degree",
	);
	close(
		1.0 / rad(0.403).tan(),
		142.0,
		0.5,
		"the shadow a 1 m post casts with the sun 0.403° up",
	);
	assert_ne!(f.verdict, Verdict::Breaks, "{}", f.summary);
	assert_eq!(f.verdict, Verdict::CantTell, "{}", f.summary);
	assert!(!f.summary.contains("below the horizon"), "{}", f.summary);
	assert!(f.summary.contains("above the horizon"), "{}", f.summary);
	assert!(f.summary.contains("cannot say"), "{}", f.summary);
}

/// The equator on the Greenwich meridian on 20 March 2024, with an observed shadow.
fn shadow_observed(seconds_after_midnight: f64, observed: f64) -> Finding {
	evaluate(
		I::SunShadow,
		&input(&[
			(
				"time",
				epoch_seconds(2024, 3, 20, 0, 0, 0) + seconds_after_midnight,
			),
			("latitude", 0.0),
			("longitude", 0.0),
			("object_height", 1.0),
			("observed_shadow_length", observed),
			("length_tolerance", 1e-6),
		]),
	)
	.unwrap()
}

#[test]
fn one_sun_height_decides_for_the_verdict_the_summary_and_the_times_of_day() {
	// The same equatorial morning, a minute either side of the threshold, observing exactly the
	// shadow the sun would cast.
	let matching = |seconds: f64| {
		let t = epoch_seconds(2024, 3, 20, 0, 0, 0) + seconds;
		shadow_observed(seconds, 1.0 / sun_position(t, 0.0, 0.0).elevation.tan())
	};
	let height = |seconds: f64| {
		deg(sun_position(epoch_seconds(2024, 3, 20, 0, 0, 0) + seconds, 0.0, 0.0).elevation)
	};
	let (below, above) = (22_260.0, 22_320.0);
	assert!(
		(0.0..deg(LOW_SUN_ELEVATION)).contains(&height(below)),
		"{}",
		height(below)
	);
	assert!(height(above) >= deg(LOW_SUN_ELEVATION), "{}", height(above));

	// Under the threshold: "can't tell", said plainly, and no time of day offered.
	let f = matching(below);
	assert_eq!(f.verdict, Verdict::CantTell, "{}", f.summary);
	assert!(f.windows.is_empty(), "{:?}", f.windows);
	assert!(f.summary.contains("cannot say"), "{}", f.summary);
	assert!(!f.summary.contains("below the horizon"), "{}", f.summary);
	// Over it: the shadow is judged, and that very time is among those that fit.
	let f = matching(above);
	assert_eq!(f.verdict, Verdict::Holds, "{}", f.summary);
	let t = epoch_seconds(2024, 3, 20, 0, 0, 0) + above;
	assert!(
		f.windows.iter().any(|w| w.start_s <= t && t <= w.end_s),
		"{:?}",
		f.windows
	);
}

#[test]
fn all_day_the_verdict_and_the_times_of_day_follow_the_same_sun_height() {
	// The rule, every ten minutes of the day. By day the observed shadow is exactly the one the sun
	// would cast; by night, when there is none, a shadow of 142 m is claimed.
	for minutes in (0..1440).step_by(10) {
		let seconds = f64::from(minutes) * 60.0;
		let t = epoch_seconds(2024, 3, 20, 0, 0, 0) + seconds;
		let e = deg(sun_position(t, 0.0, 0.0).elevation);
		let observed = if e > 0.0 { 1.0 / rad(e).tan() } else { 142.0 };
		let f = shadow_observed(seconds, observed);
		if e >= deg(LOW_SUN_ELEVATION) {
			// At or above the threshold the shadow is judged, and the time is listed as one that fits.
			assert!(
				matches!(f.verdict, Verdict::Holds | Verdict::Strained),
				"{e}°: {}",
				f.summary
			);
			assert!(
				f.windows.iter().any(|w| w.start_s <= t && t <= w.end_s),
				"{e}°: {:?}",
				f.windows
			);
		} else if e > -deg(LOW_SUN_ELEVATION) {
			// Within the threshold of the horizon, above it or below: "can't tell", never "breaks".
			assert_eq!(f.verdict, Verdict::CantTell, "{e}°: {}", f.summary);
			assert!(f.windows.is_empty(), "{e}°: {:?}", f.windows);
		} else {
			// Clearly below the horizon there is no sun shadow.
			assert_eq!(f.verdict, Verdict::Breaks, "{e}°: {}", f.summary);
			assert!(f.summary.contains("below the horizon"), "{}", f.summary);
		}
	}

	// Just after the sun has gone below the horizon its light, bent by the air, may still reach
	// the ground, so a shadow then is "can't tell" rather than a break.
	let just_set = 21_900.0;
	let e = deg(sun_position(epoch_seconds(2024, 3, 20, 0, 0, 0) + just_set, 0.0, 0.0).elevation);
	assert!((-deg(LOW_SUN_ELEVATION)..0.0).contains(&e), "{e}");
	let f = shadow_observed(just_set, 142.0);
	assert_eq!(f.verdict, Verdict::CantTell, "{}", f.summary);
	assert!(f.summary.contains("below the horizon"), "{}", f.summary);
	assert!(f.summary.contains("cannot say"), "{}", f.summary);
}

// ---- 7. Accepted inputs --------------------------------------------------------------------

#[test]
fn a_whole_number_given_as_a_fraction_is_rounded_in_the_open_and_echoed_as_used() {
	// The review's case: a travel mode of 0.4, which the calculation read as 0 ("any kind") while
	// the finding still showed 0.4. The same happened to a fraction of an engine.
	let journey = input(&[
		("from_latitude", 0.0),
		("from_longitude", 0.0),
		("to_latitude", 0.0),
		("to_longitude", rad(10.0)),
		("time_available", 86_400.0),
		("route_factor", 1.0),
	]);
	let f = evaluate(I::MotionTravel, &journey.clone().with("mode", 0.4)).unwrap();
	assert_eq!(
		f.inputs.get("mode"),
		Some(0.0),
		"the finding shows the value used"
	);
	let note = f
		.assumptions
		.iter()
		.find(|a| a.key.as_deref() == Some("mode"))
		.expect("the rounding is stated");
	assert!(
		note.text.contains("0.4")
			&& note.text.contains("whole number")
			&& note.text.contains("0 was used"),
		"{}",
		note.text
	);
	// It is the same journey as if 0 had been entered, and a whole number needs no explanation.
	let same = evaluate(I::MotionTravel, &journey.clone().with("mode", 0.0)).unwrap();
	assert_eq!(f.summary, same.summary);
	assert!(
		same.assumptions
			.iter()
			.all(|a| a.key.as_deref() != Some("mode"))
	);
	// To the nearest whole number. The range is checked on the value given, so nothing outside it
	// is rounded back in.
	let rounded = evaluate(I::MotionTravel, &journey.clone().with("mode", 1.6)).unwrap();
	assert_eq!(rounded.inputs.get("mode"), Some(2.0));
	for outside in [7.4, 7.6, -0.4] {
		assert!(matches!(
			evaluate(I::MotionTravel, &journey.clone().with("mode", outside)),
			Err(EngineError::OutOfRange { .. })
		));
	}
	// The speed switch of orbit.state, and a count of engines in an instrument this change did
	// not otherwise touch, are echoed as used too.
	let orbit = evaluate(I::OrbitState, &input(&[("speed_frame", 0.4)])).unwrap();
	assert_eq!(orbit.inputs.get("speed_frame"), Some(0.0));
	assert!(
		orbit
			.assumptions
			.iter()
			.any(|a| a.key.as_deref() == Some("speed_frame"))
	);
	let engines = evaluate(
		I::BoosterReturn,
		&starship_v3()
			.inputs_for(I::BoosterReturn)
			.with("boostback_engines", 13.6),
	)
	.unwrap();
	assert_eq!(engines.inputs.get("boostback_engines"), Some(14.0));
}

#[test]
fn a_number_that_is_not_finite_is_refused_before_it_can_be_used() {
	// Every input of every instrument.
	for id in I::ALL {
		let keys: Vec<String> = describe(id).inputs.iter().map(|i| i.key.clone()).collect();
		for key in &keys {
			for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
				let err = evaluate(id, &Inputs::new().with(key, bad)).unwrap_err();
				assert!(
					matches!(err, EngineError::NotFinite { .. }),
					"{id} {key}: {err:?}"
				);
			}
		}
	}
	// The requests that carry inputs or ranges.
	for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
		let request = BreakPointRequest {
			instrument: I::SoundArrival,
			inputs: Inputs::new().with("distance", bad),
			key: "delay".to_owned(),
			goal: BreakGoal::Breaks,
			reported: None,
			plausible: None,
		};
		assert!(matches!(
			break_point(&request),
			Err(EngineError::NotFinite { .. })
		));
		let untidy = BreakPointRequest {
			inputs: Inputs::new(),
			plausible: Some(Span::new(bad, 1.0, 2.0)),
			..request.clone()
		};
		assert!(matches!(
			break_point(&untidy),
			Err(EngineError::InvalidRequest { .. })
		));
		let sampling = RobustnessRequest {
			instrument: I::SoundArrival,
			inputs: Inputs::new().with("distance", bad),
			vary: None,
			ranges: BTreeMap::new(),
			together: Vec::new(),
			samples: 10,
			seed: 1,
			upstream: None,
		};
		assert!(matches!(
			robustness(&sampling),
			Err(EngineError::NotFinite { .. })
		));
		let mut ranges = BTreeMap::new();
		ranges.insert("delay".to_owned(), Span::new(bad, 1.0, 2.0));
		let untidy = RobustnessRequest {
			inputs: Inputs::new(),
			ranges,
			..sampling
		};
		assert!(matches!(
			robustness(&untidy),
			Err(EngineError::InvalidRequest { .. })
		));
	}
}

#[test]
fn a_break_point_refuses_a_reported_value_that_is_not_finite() {
	// The review's case: reported = NaN is accepted and written to JSON as null, which does not
	// read back.
	for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
		let result = break_point(&BreakPointRequest {
			instrument: I::SightHorizon,
			inputs: Inputs::new(),
			key: "distance".to_owned(),
			goal: BreakGoal::Breaks,
			reported: Some(bad),
			plausible: None,
		});
		assert!(
			matches!(
				result,
				Err(EngineError::NotFinite { .. } | EngineError::InvalidRequest { .. })
			),
			"reported = {bad} must be refused, not carried into the answer"
		);
	}
}
