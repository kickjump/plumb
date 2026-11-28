//! Regressions from the independent physics review.
use plumb_engine::BreakGoal;
use plumb_engine::BreakPointRequest;
use plumb_engine::Finding;
use plumb_engine::Inputs;
use plumb_engine::InstrumentId as I;
use plumb_engine::Verdict;
use plumb_engine::break_point_search;
use plumb_engine::calibration;
use plumb_engine::describe;
use plumb_engine::evaluate;
use plumb_engine::math;
use plumb_engine::vehicles;

fn finding(id: I, inputs: &Inputs) -> Finding {
	evaluate(id, inputs).unwrap()
}

fn fact(f: &Finding, key: &str) -> f64 {
	f.fact(key).unwrap().value
}

fn sight(height: f64, uncertainty: f64) -> Inputs {
	Inputs::new()
		.with("observer_height", 20.0)
		.with("target_height", 20.0)
		.with("distance", 2_000.0)
		.with("obstruction_distance", 1_000.0)
		.with("obstruction_height", height)
		.with("height_uncertainty", uncertainty)
		.with("refraction_coefficient", 0.0)
}

fn delta_v(budget: f64, perigee: f64, apogee: f64) -> Inputs {
	let isp = 420.0;
	Inputs::new()
		.with("payload_mass", 1_000.0)
		.with("stage1_dry_mass", 3_000.0)
		.with(
			"stage1_prop_mass",
			4_000.0 * (budget / (isp * math::G0)).exp_m1(),
		)
		.with("stage1_isp_sl", isp)
		.with("stage1_isp_vac", isp)
		.with("stage2_prop_mass", 0.0)
		.with("launch_latitude", 0.0)
		.with("target_inclination", 0.0)
		.with("target_perigee_altitude", perigee)
		.with("target_apogee_altitude", apogee)
}

fn weak_upper_stage() -> Inputs {
	Inputs::new()
		.with("launch_latitude", 0.0)
		.with("stage1_dry_mass", 100.0)
		.with("stage1_prop_mass", 10.0)
		.with("stage1_thrust_vac", 2_000_000.0)
		.with("stage1_isp_sl", 400.0)
		.with("stage1_isp_vac", 400.0)
		.with("stage2_dry_mass", 100.0)
		.with("stage2_prop_mass", 1_500.0)
		.with("stage2_thrust_vac", 1.0)
		.with("stage2_isp_sl", 400.0)
		.with("stage2_isp_vac", 400.0)
		.with("payload_mass", 0.0)
		.with("staging_delay", 0.0)
		.with("steering_search", 0.0)
}

#[test]
fn a_documented_cycle_ride_keeps_its_equipment_class() {
	// WHPVA's standing-start hour on a faired bicycle. A UCI track-bike record cannot veto it.
	let ride = Inputs::new()
		.with("mode", 3.0)
		.with("route_length", 92_430.0)
		.with("time_available", 3_600.0);
	assert_ne!(finding(I::RouteTime, &ride).verdict, Verdict::Breaks);

	// The manufacturer specifies 305 km/h for this stock car. The claim needs at least 540.
	let car = Inputs::new()
		.with("route_length", 50_000.0)
		.with("time_available", 300.0)
		.with("road_type", 1.0)
		.with("speed_evidence", 1.0)
		.with("route_length_error_bound", 0.1);
	let f = finding(I::RouteTime, &car);
	assert_eq!(f.verdict, Verdict::Breaks, "{}", f.summary);
	assert!(f.summary.contains("Porsche"), "{}", f.summary);
	assert!(f.assumptions.iter().any(|a| a.text.contains("porsche.com")));
}

#[test]
fn a_rocket_that_lifted_does_not_fail_the_pad_check() {
	let input = vehicles::falcon_9_block_5()
		.inputs_for(I::LaunchAscent)
		.with("payload_mass", 8_000.0)
		.with("stage1_thrust_vac", 5_750_000.0)
		.with("target_perigee_altitude", 250_000.0)
		.with("target_apogee_altitude", 250_000.0);
	let f = finding(I::LaunchAscent, &input);
	assert!(fact(&f, "liftoff_time") > 0.0);
	assert_eq!(f.verdict, Verdict::CantTell, "{}", f.summary);
	assert!(!f.summary.contains("cannot lift"), "{}", f.summary);
}

#[test]
fn measured_flow_survives_design_estimates_and_zero_nominal_capacity() {
	// Seyfried et al. Table 2, 20 people through 1.2 m, 2.31 people/s per metre.
	let measured = Inputs::new()
		.with("kind", 2.0)
		.with("count", 20.0)
		.with("time_available", 20.0 / (2.31 * 1.2))
		.with("width", 1.2)
		.with("crowd_density", 3.3);
	assert_ne!(finding(I::FlowCapacity, &measured).verdict, Verdict::Breaks);

	let one_lane = Inputs::new()
		.with("lanes", 1.0)
		.with("count", 2.0)
		.with("time_available", 1.0);
	assert_ne!(finding(I::FlowCapacity, &one_lane).verdict, Verdict::Breaks);

	// One certified single-file opening can admit a counted passage at each end of a 1 s
	// interval when the measured minimum headway is 1 s. A third cannot fit.
	let limited = one_lane
		.with("lane_capacity", 0.0)
		.with("minimum_headway", 1.0);
	assert_ne!(finding(I::FlowCapacity, &limited).verdict, Verdict::Breaks);
	assert_eq!(
		finding(I::FlowCapacity, &limited.with("count", 3.0)).verdict,
		Verdict::Breaks
	);
}

#[test]
fn percentile_height_accuracy_is_distinct_from_a_bound() {
	// Copernicus LE90 gives no hard exclusion of a 5 m error.
	assert_eq!(
		finding(I::SightObstruction, &sight(24.5, 4.0)).verdict,
		Verdict::CantTell
	);
	let fixed = sight(24.5, 4.0)
		.with("height_error_bound", 4.0)
		.with("refraction_upper_bound", 0.0);
	assert_eq!(
		finding(I::SightObstruction, &fixed).verdict,
		Verdict::Breaks
	);
}

#[test]
fn writing_the_default_loss_keeps_the_same_uncertainty_and_verdict() {
	let input = delta_v(8_500.0, 450_000.0, 450_000.0);
	let omitted = finding(I::LaunchDeltaV, &input);
	let explicit = finding(I::LaunchDeltaV, &input.with("gravity_loss", 1_400.0));
	assert_eq!(omitted.verdict, Verdict::CantTell);
	assert_eq!(omitted.verdict, explicit.verdict);
	assert_eq!(
		omitted.fact("required_delta_v"),
		explicit.fact("required_delta_v")
	);
	assert!(fact(&omitted, "energy_floor") < 8_500.0);
}

#[test]
fn an_inert_stage_cannot_supply_impulse_and_a_weak_stage_cannot_stop_the_fall() {
	assert!(
		evaluate(
			I::LaunchAscent,
			&weak_upper_stage().with("stage2_thrust_vac", 0.0)
		)
		.is_err()
	);
	// The first stage adds at most 23.01 m/s. With 1 N on a second-stage dry mass of 100 kg,
	// acceleration is at most 0.01 m/s², while the stack is still near the surface.
	assert_eq!(
		finding(I::LaunchAscent, &weak_upper_stage()).verdict,
		Verdict::Breaks
	);
}

#[test]
fn a_road_speed_estimate_cannot_break_a_travel_claim() {
	let f = finding(
		I::MotionTravel,
		&Inputs::new()
			.with("from_latitude", 0.0)
			.with("from_longitude", 0.0)
			.with("to_latitude", 0.0)
			.with("to_longitude", 42_000.0 / math::R_EARTH)
			.with("time_available", 720.0)
			.with("route_factor", 1.0)
			.with("mode", 4.0),
	);
	assert_eq!(f.verdict, Verdict::CantTell, "{}", f.summary);
	assert!(
		!f.summary.contains("best a car has managed"),
		"{}",
		f.summary
	);
}

#[test]
fn the_horizon_uses_plausible_height_as_well_as_refraction() {
	// Effective-radius horizon: 45.083 km at default heights, 47.324 km at their high ends.
	let f = finding(I::SightHorizon, &Inputs::new().with("distance", 46_000.0));
	assert_eq!(f.verdict, Verdict::CantTell, "{}", f.summary);
	assert!(f.fact("max_sight_distance").unwrap().high.unwrap() > 47_300.0);
	let bounded = finding(
		I::SightHorizon,
		&Inputs::new()
			.with("distance", 46_000.0)
			.with("refraction_upper_bound", 0.2),
	);
	assert_eq!(bounded.verdict, Verdict::CantTell, "{}", bounded.summary);

	let witness = finding(
		I::SightHorizon,
		&Inputs::new()
			.with("distance", 46_000.0)
			.with("observer_height", 1.9)
			.with("target_height", 110.0)
			.with("refraction_coefficient", 0.2),
	);
	assert!(witness.verdict.is_consistent());

	// A height the caller supplied is used as given. Two-metre eyes looking for a two-metre
	// target cannot reach 35 km, even though widening the target to the default's 110 m high end
	// would make the claim look plausible. Only defaulted heights may be widened.
	let explicit = finding(
		I::SightHorizon,
		&Inputs::new()
			.with("observer_height", 2.0)
			.with("target_height", 2.0)
			.with("distance", 35_000.0)
			.with("refraction_coefficient", 0.0)
			.with("refraction_upper_bound", 0.0),
	);
	assert_eq!(explicit.verdict, Verdict::Breaks, "{}", explicit.summary);
}

#[test]
fn a_shortcut_cannot_keep_the_grade_of_the_full_route() {
	// 0.99 m over 1 km qualifies for the benchmark. Over 900 m its grade is 1.10 m/km.
	let input = Inputs::new()
		.with("mode", 2.0)
		.with("route_length", 1_000.0)
		.with("time_available", 60.0)
		.with("height_lost", 0.99);
	let f = finding(I::RouteTime, &input);
	assert_ne!(f.verdict, Verdict::Breaks, "{}", f.summary);
	let grade = f.fact("favourable_course_grade").unwrap();
	assert!((grade.value - 0.0011).abs() < 1.0e-12);
}

#[test]
fn eccentric_orbit_requirements_are_continuous_at_both_edges() {
	for edge in [1_000_000.0, 2_000_000.0] {
		let estimate = |perigee| {
			finding(I::LaunchDeltaV, &delta_v(12_000.0, perigee, 35_786_000.0))
				.fact("required_delta_v")
				.unwrap()
				.clone()
		};
		let at = estimate(edge);
		for near in [estimate(edge - 1.0), estimate(edge + 1.0)] {
			assert!((at.value - near.value).abs() < 0.01);
			assert!((at.low.unwrap() - near.low.unwrap()).abs() < 0.01);
			assert!((at.high.unwrap() - near.high.unwrap()).abs() < 0.01);
		}
	}
}

#[test]
fn the_unverified_tile_rating_is_an_estimate_and_the_summary_explains_the_error() {
	let input = Inputs::new()
		.with("entry_speed", 8_000.0)
		.with("shield", 6.0)
		.with("emissivity", 0.65)
		.with("deceleration_limit", 294.0);
	let far = finding(I::ReentryHeating, &input);
	assert_eq!(far.verdict, Verdict::CantTell, "{}", far.summary);
	assert!(far.summary.contains("unverified"), "{}", far.summary);

	let near = finding(I::ReentryHeating, &input.with("nose_radius", 8.8));
	assert!(near.summary.contains("emissivity"), "{}", near.summary);
	assert!(!near.summary.contains("has survived"), "{}", near.summary);
}

#[test]
fn an_explicit_emissivity_is_not_widened_to_the_favourable_default() {
	// A caller who sets 0.3 means a dull surface. The best case may take a quarter off the
	// heating, but it must not also swap in the 0.9 a defaulted surface is widened to.
	let f = finding(I::ReentryHeating, &Inputs::new().with("emissivity", 0.3));
	let heat = f
		.margins
		.iter()
		.find(|m| m.label.starts_with("Estimated nose heating"))
		.expect("heat margin");
	let peak = fact(&f, "peak_heating_rate");
	let best = heat
		.best_case_required
		.expect("a best case for the heat margin");
	assert!(
		(best - 0.75 * peak).abs() < 1.0e-9 * peak,
		"{best} against {peak}: an explicit 0.3 was widened"
	);
}

#[test]
fn an_exact_parabolic_path_is_not_an_orbit() {
	// 400 km up, level, at exactly escape speed: the energy is zero, so the path is parabolic and
	// never closes. The speed comparison alone reads 1.00 (only strained); the unbound path must
	// break the claim instead.
	let r = math::R_EARTH + 400_000.0;
	let f = finding(
		I::OrbitState,
		&Inputs::new()
			.with("altitude", 400_000.0)
			.with("speed", math::sqrt(2.0 * math::MU_EARTH / r))
			.with("flight_path_angle", 0.0),
	);
	assert_eq!(f.verdict, Verdict::Breaks, "{}", f.summary);
	assert_eq!(fact(&f, "class"), 3.0, "the escaping class");
	assert!(f.summary.contains("at or above"), "{}", f.summary);
}

#[test]
fn a_grazing_ray_can_have_no_finite_target_height() {
	let f = finding(
		I::SightObstruction,
		&sight(5_500.0, 4.0)
			.with("observer_height", 10.0)
			.with("target_height", 10.0)
			.with("distance", 700_000.0)
			.with("obstruction_distance", 10.0)
			.with("refraction_coefficient", -0.5),
	);
	assert!(f.fact("lowest_visible_target_height").is_none());
	assert!(f.summary.contains("no finite"), "{}", f.summary);
}

#[test]
fn the_exact_sound_search_finds_the_zero_endpoint() {
	let found = break_point_search(&BreakPointRequest {
		instrument: I::SoundArrival,
		inputs: Inputs::new()
			.with("distance", 1_000.0)
			.with("delay", 3.0)
			.with("delay_timing_tolerance", 10.0)
			.with("speed_uncertainty", 0.0),
		key: "delay".to_owned(),
		goal: BreakGoal::AnyChange,
		reported: None,
		plausible: None,
	})
	.unwrap();
	assert!(found.below.exact);
	let edge = found
		.break_point
		.below
		.expect("zero omits the reported delay");
	assert!(edge.value.abs() < f64::EPSILON);
	assert_eq!(edge.verdict_there, Verdict::CantTell);
	assert!(edge.value_before > 0.0);
}

#[test]
fn calibration_exposes_untested_claims_and_uses_observed_flows() {
	let flow = calibration::cases_for(I::FlowCapacity);
	assert!(flow.iter().any(|case| {
		case.source
			.url
			.as_deref()
			.is_some_and(|url| url.contains("0702004"))
	}));
	for (instrument, word) in [
		(I::SightObstruction, "obstruction"),
		(I::TimelineOrder, "shortfall"),
	] {
		assert!(
			describe(instrument)
				.limits
				.iter()
				.any(|limit| limit.contains("not been checked") && limit.contains(word))
		);
	}
	let route = calibration::cases_for(I::RouteTime);
	assert!(route.iter().any(|case| {
		case.source
			.url
			.as_deref()
			.is_some_and(|url| url.contains("whpva"))
	}));
}

#[test]
fn starship_flight_15_verdicts_match_the_merged_case() {
	let document: serde_json::Value =
		serde_json::from_str(include_str!("../../../cases/starship-flight-15.json")).unwrap();
	let expected = [
		("reached-orbit", Verdict::Holds),
		("short-of-orbit-at-cutoff", Verdict::Breaks),
		("payload-26-satellites", Verdict::Holds),
		("booster-could-return", Verdict::Holds),
		("survived-reentry", Verdict::CantTell),
		("seen-from-brownsville", Verdict::Holds),
	];
	let claims = document["claims"].as_array().unwrap();

	for (id, verdict) in expected {
		let claim = claims.iter().find(|claim| claim["id"] == id).unwrap();
		let check = &claim["check"]["physics"];
		let instrument: I = check["instrument"].as_str().unwrap().parse().unwrap();
		let inputs: Inputs = serde_json::from_value(check["inputs"].clone()).unwrap();
		let f = finding(instrument, &inputs);
		assert_eq!(f.verdict, verdict, "{id}: {}", f.summary);
	}
}
