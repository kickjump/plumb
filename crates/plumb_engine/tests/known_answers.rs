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
	// Geometry: from height h the horizon lies at the angle θ = arccos(R / (R + h)) from the
	// observer, so it is R·θ = 2 221 km away along the ground for h = 408 km. The straight line from
	// the eye down to it, √(2Rh + h²), is 2 316 km. The instrument reports the distance along the
	// ground, which is what a claimed distance is; the two agree closely only for a low eye. Light
	// bends only in the lowest few kilometres, so it adds well under 1% at that height.
	let f = evaluate(
		InstrumentId::SightHorizon,
		&Inputs::new().with("observer_height", 408_000.0),
	)
	.unwrap();
	let d = fact(&f, "horizon_distance") / 1_000.0;
	assert!((d - 2_221.0).abs() < 15.0, "{d}");
	let plain = fact(&f, "horizon_distance_without_bending") / 1_000.0;
	assert!((plain - 2_221.0).abs() < 1.0, "{plain}");
}

#[test]
fn an_object_beyond_both_horizons_breaks_the_claim() {
	// A 100 m tower seen from a 1.7 m eye: at most ~43 km with typical refraction.
	let seen = |km: f64| {
		evaluate(
			InstrumentId::SightHorizon,
			&Inputs::new()
				.with("distance", km * 1_000.0)
				.with("refraction_upper_bound", 0.2),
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
fn falcon_9_published_payload_is_feasible_and_lossless_bound_can_rule_out_a_heavy_payload() {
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
	let heavy = evaluate(
		InstrumentId::LaunchDeltaV,
		&base.with("payload_mass", 228_000.0),
	)
	.unwrap();
	assert_eq!(heavy.verdict, Verdict::Breaks, "{}", heavy.summary);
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

	// A tenth of the thrust cannot lift the stack even after using its first-stage propellant.
	let weak = evaluate(
		InstrumentId::LaunchAscent,
		&base
			.clone()
			.with("stage1_thrust_vac", 8_227_000.0 / 10.0)
			.with("stage2_thrust_vac", 934_000.0 / 10.0),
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
	let heavy = evaluate(
		InstrumentId::LaunchAscent,
		&p.inputs_for(InstrumentId::LaunchAscent)
			.with("payload_mass", 228_000.0),
	)
	.unwrap();
	assert_eq!(heavy.verdict, Verdict::Breaks);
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

// ---- reentry.heating ------------------------------------------------------------------------

fn entry(overrides: &[(&str, f64)]) -> plumb_engine::Finding {
	// A mid-sized capsule from low orbit with a heavy ablator.
	let mut i = Inputs::new();
	for (k, v) in overrides {
		i.set(k, *v);
	}
	evaluate(InstrumentId::ReentryHeating, &i).unwrap()
}

#[test]
fn faster_entries_heat_more_and_blunter_noses_heat_less() {
	let q = |f: &plumb_engine::Finding| fact(f, "peak_heating_rate");
	// Steeper than the default, so that a body at lunar-return speed (above the speed of a circular orbit,
	// where a shallow path curves back up) still comes down.
	let base = entry(&[("entry_angle", 0.1)]);
	let faster = entry(&[("entry_speed", 11_000.0), ("entry_angle", 0.1)]);
	assert!(
		q(&faster) > 1.3 * q(&base),
		"{} against {}",
		q(&faster),
		q(&base)
	);
	// Heating falls as the square root of the nose radius: four times the radius, half the heating.
	let blunt = entry(&[("entry_angle", 0.1), ("nose_radius", 4.0 * 2.2)]);
	let ratio = q(&blunt) / q(&base);
	assert!((ratio - 0.5).abs() < 0.08, "{ratio}");
	// The slowing of a ballistic body does not depend on how rounded its nose is.
	assert!(
		(fact(&blunt, "peak_deceleration") / fact(&base, "peak_deceleration") - 1.0).abs() < 1e-9
	);
}

#[test]
fn lift_lowers_the_load_and_too_much_lift_at_speed_skips_out() {
	let ballistic = entry(&[("entry_angle", 0.1)]);
	let lifting = entry(&[("entry_angle", 0.1), ("lift_to_drag", 0.4)]);
	assert!(
		fact(&lifting, "peak_deceleration") < fact(&ballistic, "peak_deceleration"),
		"lift should lower the load"
	);
	// A body at lunar-return speed with a lot of lift, coming in shallow, goes back out into space.
	let skip = entry(&[
		("entry_speed", 11_000.0),
		("entry_angle", 0.03),
		("lift_to_drag", 1.5),
	]);
	assert_eq!(fact(&skip, "skipped_out"), 1.0, "{}", skip.summary);
	assert_eq!(skip.verdict, Verdict::Breaks);
}

#[test]
fn a_steep_ballistic_entry_is_crushing_and_a_shallow_one_is_gentle() {
	let steep = entry(&[("entry_angle", 0.35)]);
	let shallow = entry(&[("entry_angle", 0.02)]);
	assert!(
		fact(&steep, "peak_deceleration") > 15.0 * 9.80665,
		"{}",
		steep.summary
	);
	assert_eq!(steep.verdict, Verdict::Breaks, "{}", steep.summary);
	assert!(
		fact(&shallow, "peak_deceleration") < 10.0 * 9.80665,
		"{}",
		shallow.summary
	);
	assert!(fact(&shallow, "peak_deceleration") < 0.5 * fact(&steep, "peak_deceleration"));
}

#[test]
fn the_shield_decides_whether_the_same_entry_is_survived() {
	for (code, ok) in [
		(1.0, false),
		(2.0, false),
		(3.0, false),
		(4.0, true),
		(5.0, true),
	] {
		let f = entry(&[("shield", code), ("entry_angle", 0.03)]);
		assert_eq!(
			f.verdict.is_consistent(),
			ok,
			"shield {code}: {}",
			f.summary
		);
	}
}

// ---- fall.ballistic -------------------------------------------------------------------------

fn fall(overrides: &[(&str, f64)]) -> plumb_engine::Finding {
	let mut i = Inputs::new();
	for (k, v) in overrides {
		i.set(k, *v);
	}
	evaluate(InstrumentId::FallBallistic, &i).unwrap()
}

#[test]
fn no_object_falls_faster_than_gravity_allows() {
	// Dropped from 50 m a body needs at least sqrt(2h/g) = 3.19 s in a vacuum, whatever its shape.
	let vacuum = (2.0_f64 * 50.0 / 9.80665).sqrt();
	let drop = |claim: f64| {
		fall(&[
			("release_height", 50.0),
			("mass", 1_000.0),
			("frontal_area", 0.05),
			("claimed_fall_time", claim),
		])
	};
	assert_eq!(drop(2.0).verdict, Verdict::Breaks);
	assert!(drop(vacuum + 0.05).verdict.is_consistent());
	assert!(
		drop(vacuum + 0.05)
			.fact("free_fall_time_without_air")
			.unwrap()
			.value
			> 3.1
	);
}

#[test]
fn a_light_wide_object_falls_at_its_terminal_speed() {
	// 1 kg with a drag area of 0.5 m² (Cd 1, A 0.5) has a terminal speed of sqrt(2·1·9.81 / (1.225·0.5)) = 5.66 m/s.
	let f = fall(&[
		("release_height", 2_000.0),
		("mass", 1.0),
		("frontal_area", 0.5),
		("drag_coefficient", 1.0),
		("ballistic_uncertainty", 0.0),
	]);
	let v_t = (2.0_f64 * 9.80665 / (1.225 * 0.5)).sqrt();
	assert!(
		(fact(&f, "impact_speed") / v_t - 1.0).abs() < 0.05,
		"{} against {v_t}",
		fact(&f, "impact_speed")
	);
	assert!((fact(&f, "terminal_speed_at_end") / v_t - 1.0).abs() < 0.01);
	// And the fall takes about the height over that speed, much longer than in a vacuum.
	assert!(fact(&f, "fall_time") > 5.0 * fact(&f, "free_fall_time_without_air"));
}

#[test]
fn how_far_debris_can_land_follows_the_launch_angle_and_the_drag() {
	let throw = |search: f64, mass: f64| {
		fall(&[
			("release_height", 0.0),
			("release_speed", 100.0),
			("release_angle", std::f64::consts::FRAC_PI_4),
			("angle_search", search),
			("mass", mass),
			("frontal_area", 0.05),
			("ballistic_uncertainty", 0.0),
		])
	};
	// A dense projectile at 45 degrees goes v²/g = 1 020 m in a vacuum; the air shortens it a little.
	let dense = throw(0.0, 1.0e5);
	assert!((fact(&dense, "distance_travelled") / 1_019.7 - 1.0).abs() < 0.02);
	// A light one is slowed by the air and lands much closer.
	let light = throw(0.0, 0.5);
	assert!(fact(&light, "distance_travelled") < 0.5 * fact(&dense, "distance_travelled"));
	// The search finds an angle at least as good as 45 degrees, and draws the landing area as a ring.
	let best = throw(1.0, 0.5);
	assert!(fact(&best, "farthest_landing") >= fact(&light, "distance_travelled") * 0.999);
	assert_eq!(best.geometry.rings.len(), 1);
	assert_eq!(best.geometry.paths.len(), 1);
}

#[test]
fn a_claimed_range_beyond_the_farthest_landing_breaks() {
	let claim = |m: f64| {
		fall(&[
			("release_height", 100.0),
			("release_speed", 50.0),
			("release_angle", 0.4),
			("angle_search", 1.0),
			("mass", 5.0),
			("frontal_area", 0.05),
			("claimed_range", m),
		])
	};
	let farthest = fact(&claim(100.0), "farthest_landing");
	assert!(claim(farthest * 0.5).verdict.is_consistent());
	assert_eq!(claim(farthest * 1.5).verdict, Verdict::Breaks);
}

// ---- blast.effects --------------------------------------------------------------------------

fn blast(overrides: &[(&str, f64)]) -> plumb_engine::Finding {
	let mut i = Inputs::new();
	for (k, v) in overrides {
		i.set(k, *v);
	}
	evaluate(InstrumentId::BlastEffects, &i).unwrap()
}

#[test]
fn a_kiloton_is_4184_gigajoules_and_blast_distances_scale_with_the_cube_root() {
	let kt = blast(&[("tnt_mass", 1.0e6), ("on_the_ground", 0.0)]);
	assert!((fact(&kt, "energy") / 4.184e12 - 1.0).abs() < 1e-12);
	// Eight times the explosive reaches twice as far.
	let eight = blast(&[("tnt_mass", 8.0e6), ("on_the_ground", 0.0)]);
	let ratio = fact(&eight, "windows_break_distance") / fact(&kt, "windows_break_distance");
	assert!((ratio - 2.0).abs() < 1e-6, "{ratio}");
	// The same push at the same scaled distance.
	let near = blast(&[
		("tnt_mass", 1.0e6),
		("on_the_ground", 0.0),
		("distance", 1_000.0),
	]);
	let far = blast(&[
		("tnt_mass", 8.0e6),
		("on_the_ground", 0.0),
		("distance", 2_000.0),
	]);
	assert!(
		(fact(&near, "overpressure_at_distance") / fact(&far, "overpressure_at_distance") - 1.0)
			.abs()
			< 1e-9
	);
}

#[test]
fn the_effects_run_from_far_to_near_and_a_ground_burst_reaches_farther() {
	let f = blast(&[("tnt_mass", 1_000.0)]);
	let d = |key: &str| fact(&f, key);
	assert!(d("windows_break_distance") > d("windows_shatter_distance"));
	assert!(d("windows_shatter_distance") > d("eardrums_rupture_distance"));
	assert!(d("eardrums_rupture_distance") > d("lungs_damaged_distance"));
	assert!(d("people_knocked_down_distance") < d("windows_break_distance"));
	let air = blast(&[("tnt_mass", 1_000.0), ("on_the_ground", 0.0)]);
	assert!(d("windows_break_distance") > fact(&air, "windows_break_distance"));
	// Every effect carries a spread, because the pressures behind them are ranges.
	let k = f.fact("people_knocked_down_distance").unwrap();
	assert!(k.low.unwrap() < k.value && k.value < k.high.unwrap());
	// Rings are drawn for the effects.
	assert!(f.geometry.rings.len() >= 4);
}

#[test]
fn only_part_of_a_rocket_propellant_load_counts_and_the_answer_says_how_much() {
	// A thousand tonnes of liquid oxygen and kerosene: 1% to 20% of its mass acts as TNT, 10% most likely.
	let f = blast(&[("propellant_type", 1.0), ("propellant_mass", 1.0e6)]);
	let m = f.fact("tnt_equivalent_mass").unwrap();
	assert!((m.value - 1.0e5).abs() < 1.0);
	assert!((m.low.unwrap() - 1.0e4).abs() < 1.0 && (m.high.unwrap() - 2.0e5).abs() < 1.0);
	let e = f.fact("energy").unwrap();
	assert!((e.value / (1.0e5 * 4.184e6) - 1.0).abs() < 1e-12);
	// A share given by the person replaces the range.
	let fixed = blast(&[
		("propellant_type", 1.0),
		("propellant_mass", 1.0e6),
		("yield_fraction", 0.05),
	]);
	let m = fixed.fact("tnt_equivalent_mass").unwrap();
	assert!((m.value - 5.0e4).abs() < 1.0 && m.low == m.high.map(|_| m.value).or(m.low));
}

#[test]
fn only_the_top_of_the_yield_range_could_do_it_is_cant_tell_not_breaks() {
	// With windows claimed at a distance only the highest yield reaches, the model cannot separate.
	let reach = |tnt: f64| blast(&[("tnt_mass", tnt)]);
	let _ = reach;
	let f = blast(&[("propellant_type", 1.0), ("propellant_mass", 1.0e5)]);
	let farthest = f.fact("windows_break_distance").unwrap();
	let (central, high) = (farthest.value, farthest.high.unwrap());
	let at = |d: f64| {
		blast(&[
			("propellant_type", 1.0),
			("propellant_mass", 1.0e5),
			("claimed_window_distance", d),
		])
		.verdict
	};
	assert!(at(0.8 * central).is_consistent());
	assert_eq!(at(f64::midpoint(central, high)), Verdict::CantTell);
	assert_eq!(at(1.5 * high), Verdict::Breaks);
}

#[test]
fn the_shock_arrives_with_the_speed_of_sound_far_away_and_faster_near() {
	let f = blast(&[
		("tnt_mass", 1_000.0),
		("distance", 50_000.0),
		("air_temperature", 293.15),
	]);
	let t = fact(&f, "arrival_time");
	assert!((t / (50_000.0 / 343.2) - 1.0).abs() < 0.02, "{t}");
	let near = blast(&[
		("tnt_mass", 1_000_000.0),
		("distance", 100.0),
		("air_temperature", 293.15),
	]);
	assert!(fact(&near, "arrival_time") < 100.0 / 343.2);
}

#[test]
fn the_blast_instrument_says_nothing_about_making_an_explosive() {
	let spec = plumb_engine::describe(InstrumentId::BlastEffects);
	let text = serde_json::to_string(&spec).unwrap().to_lowercase();
	for word in [
		"synthes",
		"detonator",
		"formulation",
		"improve the",
		"enhance",
		"recipe",
		"manufactur",
	] {
		assert!(!text.contains(word), "the blast instrument mentions {word}");
	}
}
