//! Known-answer tests: every expected value below comes from a published source named beside it,
//! not from running this engine.
#![allow(missing_docs, clippy::unreadable_literal)]

use plumb_engine::Inputs;
use plumb_engine::InstrumentId;
use plumb_engine::Verdict;
use plumb_engine::evaluate;
use plumb_engine::instruments::orbit_state::geostationary_radius;
use plumb_engine::instruments::sun_shadow::epoch_seconds;
use plumb_engine::instruments::sun_shadow::sun_position;
use plumb_engine::math::R_EARTH;
use plumb_engine::math::deg;
use plumb_engine::math::rad;
use plumb_engine::vehicles::falcon_9_block_5;
use plumb_engine::vehicles::saturn_v;

fn fact(f: &plumb_engine::Finding, key: &str) -> f64 {
	f.fact(key).unwrap_or_else(|| panic!("no fact {key}")).value
}

// ---- orbit.state ---------------------------------------------------------------------------

#[test]
fn iss_speed_and_period() {
	// NASA, "International Space Station Facts and Figures": about 408 km up, 7.66 km/s (27 600 km/h),
	// one lap in about 92.9 minutes. The engine's sphere gives a period a third of a percent shorter.
	let v_circ = (plumb_engine::math::MU_EARTH / (R_EARTH + 408_000.0)).sqrt();
	let f = evaluate(
		InstrumentId::OrbitState,
		&Inputs::new()
			.with("altitude", 408_000.0)
			.with("speed", v_circ)
			.with("flight_path_angle", 0.0),
	)
	.unwrap();
	assert_eq!(f.verdict, Verdict::Holds);
	assert!(
		(fact(&f, "speed_inertial") - 7_660.0).abs() < 20.0,
		"{}",
		fact(&f, "speed_inertial")
	);
	let period_min = fact(&f, "period") / 60.0;
	assert!((period_min - 92.9).abs() < 0.5, "{period_min}");
	assert!(fact(&f, "eccentricity") < 1e-6);
}

#[test]
fn geostationary_radius_and_sidereal_period() {
	// Wikipedia, "Geostationary orbit": radius 42 164 km, period one sidereal day (86 164 s).
	assert!((geostationary_radius() / 1_000.0 - 42_164.0).abs() < 1.0);
	let r = geostationary_radius();
	let v = (plumb_engine::math::MU_EARTH / r).sqrt();
	let f = evaluate(
		InstrumentId::OrbitState,
		&Inputs::new()
			.with("altitude", r - R_EARTH)
			.with("speed", v)
			.with("flight_path_angle", 0.0),
	)
	.unwrap();
	assert!(
		(fact(&f, "period") - 86_164.1).abs() < 15.0,
		"{}",
		fact(&f, "period")
	);
	assert!((v - 3_074.7).abs() < 0.5, "GEO speed {v}");
}

#[test]
fn just_short_of_orbit_is_near_orbital_with_the_speed_gap() {
	// A Starship-style flight: about 195 km up at about 7.6 km/s and level, so the low point is
	// under the ground. Wikipedia (Starship flight 15) reports a later 92 m/s burn that made it orbital.
	let f = evaluate(
		InstrumentId::OrbitState,
		&Inputs::new()
			.with("altitude", 195_000.0)
			.with("speed", 7_570.0)
			.with("flight_path_angle", 0.0),
	)
	.unwrap();
	assert_eq!(f.verdict, Verdict::Breaks);
	assert_eq!(fact(&f, "class"), 1.0, "near-orbital: {}", f.summary);
	assert!(fact(&f, "perigee_altitude") < 0.0);
	let dv = fact(&f, "speed_shortfall");
	assert!((50.0..400.0).contains(&dv), "{dv}");
	assert!(f.summary.contains("just short of an orbit"));
}

#[test]
fn a_vertical_arc_is_suborbital_and_escape_speed_escapes() {
	let up = evaluate(
		InstrumentId::OrbitState,
		&Inputs::new()
			.with("altitude", 100_000.0)
			.with("speed", 1_500.0)
			.with("flight_path_angle", rad(90.0)),
	)
	.unwrap();
	assert_eq!(up.verdict, Verdict::Breaks);
	assert_eq!(fact(&up, "class"), 0.0);
	let esc = evaluate(
		InstrumentId::OrbitState,
		&Inputs::new()
			.with("altitude", 300_000.0)
			.with("speed", 11_000.0),
	)
	.unwrap();
	assert_eq!(fact(&esc, "class"), 3.0);
	assert_eq!(esc.verdict, Verdict::Breaks);
}

#[test]
fn ground_relative_speed_adds_the_earths_spin() {
	// A craft at the equator heading east at 7 200 m/s over the ground moves at 7 200 + 465 m/s
	// against the stars (equatorial surface speed 465.1 m/s; here at 6 371 km radius: 463.9 m/s).
	let f = evaluate(
		InstrumentId::OrbitState,
		&Inputs::new()
			.with("altitude", 0.0)
			.with("speed", 7_200.0)
			.with("speed_frame", 0.0)
			.with("heading", rad(90.0)),
	)
	.unwrap();
	assert!(
		(fact(&f, "speed_inertial") - 7_663.9).abs() < 1.0,
		"{}",
		fact(&f, "speed_inertial")
	);
}

// ---- sight.horizon --------------------------------------------------------------------------

#[test]
fn horizon_for_an_eye_at_1_7_metres() {
	// d = sqrt(2 R h): 4.65 km without refraction (Wikipedia, "Horizon": 3.57 * sqrt(h) km),
	// 5.03 km with refraction coefficient 1/7 (3.86 * sqrt(h) km).
	let plain = evaluate(
		InstrumentId::SightHorizon,
		&Inputs::new()
			.with("observer_height", 1.7)
			.with("refraction_coefficient", 0.0),
	)
	.unwrap();
	assert!(
		(fact(&plain, "horizon_distance") / 1_000.0 - 4.65).abs() < 0.02,
		"{}",
		fact(&plain, "horizon_distance")
	);
	let bent = evaluate(
		InstrumentId::SightHorizon,
		&Inputs::new()
			.with("observer_height", 1.7)
			.with("refraction_coefficient", 1.0 / 7.0),
	)
	.unwrap();
	assert!(
		(fact(&bent, "horizon_distance") / 1_000.0 - 5.03).abs() < 0.05,
		"{}",
		fact(&bent, "horizon_distance")
	);
}

#[test]
fn horizon_for_the_iss() {
	// Geometry: sqrt(2 R h + h^2) for h = 408 km is 2 316 km. Light bends only in the lowest few
	// kilometres, so it adds well under 1% at that height.
	let f = evaluate(
		InstrumentId::SightHorizon,
		&Inputs::new().with("observer_height", 408_000.0),
	)
	.unwrap();
	let d = fact(&f, "horizon_distance") / 1_000.0;
	assert!((d - 2_316.0).abs() < 15.0, "{d}");
	let plain = fact(&f, "horizon_distance_without_bending") / 1_000.0;
	assert!((plain - 2_316.0).abs() < 1.0);
}

#[test]
fn an_object_beyond_both_horizons_breaks_the_claim() {
	// A 100 m tower seen from a 1.7 m eye: at most ~43 km with typical refraction.
	let seen = |km: f64| {
		evaluate(
			InstrumentId::SightHorizon,
			&Inputs::new().with("distance", km * 1_000.0),
		)
		.unwrap()
		.verdict
	};
	assert_eq!(seen(20.0), Verdict::Holds);
	assert_eq!(seen(42.0), Verdict::Strained);
	assert_eq!(seen(60.0), Verdict::Breaks);
}

// ---- sound.arrival --------------------------------------------------------------------------

#[test]
fn speed_of_sound_at_20_celsius() {
	// NPL: 343.2 m/s in dry air at 20 degrees Celsius.
	let f = evaluate(
		InstrumentId::SoundArrival,
		&Inputs::new().with("air_temperature", 293.15),
	)
	.unwrap();
	assert!((fact(&f, "speed_of_sound") - 343.2).abs() < 0.1);
}

#[test]
fn delay_to_distance_and_back() {
	// A flash seen 10 s before the bang, in 20 degree air with no wind, means 3 432 m.
	let f = evaluate(
		InstrumentId::SoundArrival,
		&Inputs::new()
			.with("air_temperature", 293.15)
			.with("delay", 10.0)
			.with("distance", 0.0),
	)
	.unwrap();
	assert!((fact(&f, "implied_distance") - 3_432.0).abs() < 1.0);
	assert_eq!(
		f.verdict,
		Verdict::CantTell,
		"nothing was claimed to compare against"
	);
	let g = evaluate(
		InstrumentId::SoundArrival,
		&Inputs::new()
			.with("air_temperature", 293.15)
			.with("delay", 10.0)
			.with("distance", 3_432.0),
	)
	.unwrap();
	assert_eq!(g.verdict, Verdict::Holds);
	let wrong = evaluate(
		InstrumentId::SoundArrival,
		&Inputs::new()
			.with("air_temperature", 293.15)
			.with("delay", 10.0)
			.with("distance", 6_000.0),
	)
	.unwrap();
	assert_eq!(wrong.verdict, Verdict::Breaks);
}

// ---- sun.shadow -----------------------------------------------------------------------------

#[test]
fn sun_declination_at_the_solstices_and_equinox() {
	// Astronomical Almanac / timeanddate: June solstice 2026-06-21 08:24 UTC, December solstice
	// 2026-12-21 20:50 UTC, March equinox 2026-03-20 14:46 UTC. Obliquity is 23.44 degrees.
	let june = sun_position(epoch_seconds(2026, 6, 21, 8, 24, 0), 0.0, 0.0);
	assert!(
		(deg(june.declination) - 23.44).abs() < 0.03,
		"{}",
		deg(june.declination)
	);
	let dec = sun_position(epoch_seconds(2026, 12, 21, 20, 50, 0), 0.0, 0.0);
	assert!(
		(deg(dec.declination) + 23.44).abs() < 0.03,
		"{}",
		deg(dec.declination)
	);
	let march = sun_position(epoch_seconds(2026, 3, 20, 14, 46, 0), 0.0, 0.0);
	assert!(
		deg(march.declination).abs() < 0.05,
		"{}",
		deg(march.declination)
	);
}

#[test]
fn sun_overhead_at_the_subsolar_point() {
	let t = epoch_seconds(2026, 6, 21, 8, 24, 0);
	let s = sun_position(t, 0.0, 0.0);
	let at = sun_position(t, s.declination, s.subsolar_longitude);
	assert!(deg(at.elevation) > 89.99, "{}", deg(at.elevation));
}

#[test]
fn sun_position_against_the_nrel_worked_example() {
	// Reda & Andreas (2004), "Solar position algorithm for solar radiation applications", NREL/TP-560-34302,
	// worked example: 2003-10-17 12:30:30 at UTC-7 (19:30:30 UTC), latitude 39.742476, longitude
	// -105.1786. Published topocentric azimuth 194.34024 degrees and zenith 50.11162 degrees. The
	// published figure includes about 0.02 degrees of refraction that this engine leaves out.
	let t = epoch_seconds(2003, 10, 17, 19, 30, 30);
	let s = sun_position(t, rad(39.742476), rad(-105.1786));
	assert!(
		(deg(s.azimuth) - 194.34024).abs() < 0.1,
		"azimuth {}",
		deg(s.azimuth)
	);
	assert!(
		(deg(s.elevation) - (90.0 - 50.11162)).abs() < 0.1,
		"elevation {}",
		deg(s.elevation)
	);
}

#[test]
fn shadow_length_and_the_times_that_fit() {
	// A 1 m post at the equator on the equinox at local solar noon casts almost no shadow;
	// at 45 degrees of sun elevation the shadow is as long as the post is tall.
	let t = epoch_seconds(2026, 3, 20, 12, 0, 0);
	let f = evaluate(
		InstrumentId::SunShadow,
		&Inputs::new()
			.with("time", t)
			.with("latitude", 0.0)
			.with("longitude", 0.0),
	)
	.unwrap();
	assert!(fact(&f, "shadow_length") < 0.2);
	// An observed 1.0 m shadow of the 1 m post pointing west (270 degrees): the sun is 45 degrees up
	// in the east, which happens about three hours before solar noon (09:07 UTC here, allowing for the
	// equation of time of about -7 minutes in March).
	let obs = Inputs::new()
		.with("time", epoch_seconds(2026, 3, 20, 9, 7, 0))
		.with("latitude", 0.0)
		.with("longitude", 0.0)
		.with("observed_shadow_length", 1.0)
		.with("observed_shadow_bearing", rad(270.0))
		.with("bearing_tolerance", rad(10.0));
	let g = evaluate(InstrumentId::SunShadow, &obs).unwrap();
	assert!(!g.windows.is_empty(), "{}", g.summary);
	assert!(
		g.windows
			.iter()
			.all(|w| w.end_s < epoch_seconds(2026, 3, 20, 12, 0, 0)),
		"west-pointing shadows are morning shadows"
	);
	assert_eq!(g.verdict, Verdict::Holds, "{}", g.summary);
	let mismatch = evaluate(
		InstrumentId::SunShadow,
		&obs.clone()
			.with("time", epoch_seconds(2026, 3, 20, 15, 0, 0)),
	)
	.unwrap();
	assert_eq!(mismatch.verdict, Verdict::Breaks);
	let night = evaluate(
		InstrumentId::SunShadow,
		&obs.with("time", epoch_seconds(2026, 3, 20, 0, 0, 0)),
	)
	.unwrap();
	assert_eq!(night.verdict, Verdict::Breaks);
	assert!(night.summary.contains("below the horizon"));
}

// ---- launch.delta_v -------------------------------------------------------------------------

#[test]
fn falcon_9_published_payload_is_feasible_and_double_is_not() {
	// Wikipedia, "Falcon 9 Block 5": 22 800 kg expendable to low Earth orbit.
	let p = falcon_9_block_5();
	let base = p.inputs_for(InstrumentId::LaunchDeltaV);
	let published = evaluate(
		InstrumentId::LaunchDeltaV,
		&base.clone().with("payload_mass", 22_800.0),
	)
	.unwrap();
	assert!(published.verdict.is_consistent(), "{}", published.summary);
	// It is the published maximum, so it should not be comfortable.
	assert_eq!(
		published.verdict,
		Verdict::Strained,
		"{}",
		published.summary
	);
	let double = evaluate(
		InstrumentId::LaunchDeltaV,
		&base.with("payload_mass", 45_600.0),
	)
	.unwrap();
	assert_eq!(double.verdict, Verdict::Breaks, "{}", double.summary);
}

#[test]
fn saturn_v_total_velocity_change_from_its_stage_data() {
	// Stage data (Wikipedia, "Saturn V", from NASA): S-IC 137 t dry / 2 077 t propellant, S-II 43 t / 427 t,
	// S-IVB 15.2 t / 105.3 t; payload to the Moon 43.5 t; specific impulse 263/304 s, 424 s, 424 s.
	// Rocket equation worked out in this test with the first stage 60% of the way to vacuum efficiency.
	// The total sits within the "about 12.5 km/s" usually quoted for LEO insertion (about 9.4) plus
	// translunar injection (about 3.1).
	let p = saturn_v();
	let f = evaluate(
		InstrumentId::LaunchDeltaV,
		&p.inputs_for(InstrumentId::LaunchDeltaV)
			.with("stage1_isp_sl", 263.0)
			.with("stage1_isp_vac", 304.0)
			.with("stage2_isp_vac", 424.0)
			.with("stage3_isp_vac", 424.0),
	)
	.unwrap();
	let total = fact(&f, "available_delta_v");
	let by_hand = |isp: f64, m0: f64, burned: f64| isp * 9.80665 * (m0 / (m0 - burned)).ln();
	// Mass above the second stage and above the third stage, with the 43.5 t payload.
	let above2 = 43_000.0 + 427_000.0 + 15_200.0 + 105_300.0 + 43_500.0;
	let above3 = 15_200.0 + 105_300.0 + 43_500.0;
	let expected = by_hand(
		263.0 + 0.6 * 41.0,
		137_000.0 + 2_077_000.0 + above2,
		2_077_000.0,
	) + by_hand(424.0, above2, 427_000.0)
		+ by_hand(424.0, above3, 105_300.0);
	assert!((total - expected).abs() < 1.0, "{total} against {expected}");
	assert!((12_000.0..13_000.0).contains(&total));
	assert_eq!(f.verdict, Verdict::Holds, "{}", f.summary);
}

#[test]
fn max_payload_closes_the_budget() {
	let p = falcon_9_block_5();
	let f = evaluate(
		InstrumentId::LaunchDeltaV,
		&p.inputs_for(InstrumentId::LaunchDeltaV),
	)
	.unwrap();
	let cap = fact(&f, "max_payload");
	let at_cap = evaluate(
		InstrumentId::LaunchDeltaV,
		&p.inputs_for(InstrumentId::LaunchDeltaV)
			.with("payload_mass", cap),
	)
	.unwrap();
	let u = at_cap.margins[0].utilisation;
	assert!((u - 1.0).abs() < 1e-6, "{u}");
}

#[test]
fn a_launch_cannot_reach_an_orbit_tilted_less_than_its_latitude() {
	let err = evaluate(
		InstrumentId::LaunchDeltaV,
		&falcon_9_block_5()
			.inputs_for(InstrumentId::LaunchDeltaV)
			.with("target_inclination", rad(10.0)),
	)
	.unwrap_err();
	assert!(err.to_string().contains("tilt"), "{err}");
}

// ---- launch.ascent --------------------------------------------------------------------------

#[test]
fn falcon_9_like_ascent_reaches_orbital_speed_and_fails_with_less_thrust() {
	let p = falcon_9_block_5();
	let base = p
		.inputs_for(InstrumentId::LaunchAscent)
		.with("payload_mass", 15_000.0);
	let f = evaluate(InstrumentId::LaunchAscent, &base).unwrap();
	assert_eq!(fact(&f, "reached_orbit"), 1.0, "{}", f.summary);
	let speed = fact(&f, "cutoff_speed_inertial");
	let circular = fact(&f, "circular_speed_at_cutoff");
	assert!(speed >= circular * 0.999, "{speed} against {circular}");
	assert!((7_700.0..8_300.0).contains(&speed), "{speed}");
	assert!(fact(&f, "cutoff_perigee_altitude") >= 199_000.0);
	// Typical Falcon 9 ascent: max Q of 30 to 45 kPa about a minute in, first stage burn-out near 2.5 minutes.
	assert!(
		(25_000.0..55_000.0).contains(&fact(&f, "max_q")),
		"{}",
		fact(&f, "max_q")
	);
	assert!((45.0..90.0).contains(&fact(&f, "max_q_time")));
	assert!(
		(130.0..175.0).contains(&fact(&f, "staging_time")),
		"{}",
		fact(&f, "staging_time")
	);

	// Half the thrust: the rocket cannot even leave the pad at first.
	let weak = evaluate(
		InstrumentId::LaunchAscent,
		&base
			.clone()
			.with("stage1_thrust_vac", 8_227_000.0 / 2.0)
			.with("stage2_thrust_vac", 934_000.0 / 2.0),
	)
	.unwrap();
	assert_eq!(weak.verdict, Verdict::Breaks);
	assert_eq!(fact(&weak, "reached_orbit"), 0.0);
	assert!(fact(&weak, "liftoff_thrust_to_weight") < 1.0);
	assert!(fact(&weak, "cutoff_speed_inertial") < 0.6 * circular);
	// A quarter less thrust: the fixed steering plan tuned for the full thrust fails, but a vehicle
	// with a plan re-made for these numbers only just gets there (it burns 99% of its last stage),
	// which is what a break point should measure.
	let weaker = base
		.with("stage1_thrust_vac", 8_227_000.0 * 0.75)
		.with("stage2_thrust_vac", 934_000.0 * 0.75);
	let fixed = evaluate(
		InstrumentId::LaunchAscent,
		&weaker.clone().with("steering_search", 0.0),
	)
	.unwrap();
	assert_eq!(fact(&fixed, "reached_orbit"), 0.0, "{}", fixed.summary);
	let replanned = evaluate(InstrumentId::LaunchAscent, &weaker).unwrap();
	assert_eq!(
		fact(&replanned, "reached_orbit"),
		1.0,
		"{}",
		replanned.summary
	);
	assert_eq!(
		replanned.verdict,
		Verdict::Strained,
		"{}",
		replanned.summary
	);
	// A third less fails whatever the plan.
	let much_weaker = evaluate(
		InstrumentId::LaunchAscent,
		&weaker
			.with("stage1_thrust_vac", 8_227_000.0 * 0.6)
			.with("stage2_thrust_vac", 934_000.0 * 0.6),
	)
	.unwrap();
	assert_eq!(
		fact(&much_weaker, "reached_orbit"),
		0.0,
		"{}",
		much_weaker.summary
	);
}

#[test]
fn falcon_9_published_maximum_payload_is_strained_in_the_ascent_too() {
	let p = falcon_9_block_5();
	let max = evaluate(
		InstrumentId::LaunchAscent,
		&p.inputs_for(InstrumentId::LaunchAscent)
			.with("payload_mass", 22_800.0),
	)
	.unwrap();
	assert!(max.verdict.is_consistent(), "{}", max.summary);
	assert_eq!(max.verdict, Verdict::Strained);
	let double = evaluate(
		InstrumentId::LaunchAscent,
		&p.inputs_for(InstrumentId::LaunchAscent)
			.with("payload_mass", 45_600.0),
	)
	.unwrap();
	assert_eq!(double.verdict, Verdict::Breaks);
}

#[test]
fn saturn_v_reaches_low_earth_orbit_with_its_moon_payload() {
	let p = saturn_v();
	let f = evaluate(
		InstrumentId::LaunchAscent,
		&p.inputs_for(InstrumentId::LaunchAscent)
			.with("target_perigee_altitude", 185_000.0)
			.with("target_apogee_altitude", 185_000.0),
	)
	.unwrap();
	assert_eq!(fact(&f, "reached_orbit"), 1.0, "{}", f.summary);
	// Apollo: first stage burn-out about 2 min 40 s at 61 km and 2.4 km/s (Apollo 11 flight journal).
	assert!(
		(140.0..180.0).contains(&fact(&f, "staging_time")),
		"{}",
		fact(&f, "staging_time")
	);
	assert!(
		(50_000.0..80_000.0).contains(&fact(&f, "staging_altitude")),
		"{}",
		fact(&f, "staging_altitude")
	);
	assert!(
		(2_000.0..3_000.0).contains(&fact(&f, "staging_speed")),
		"{}",
		fact(&f, "staging_speed")
	);
}
