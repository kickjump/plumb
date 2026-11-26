//! Calibration: the engine must never contradict something that demonstrably happened.
//!
//! The cases themselves, with their sources, are data in [`plumb_engine::calibration`]. These
//! tests run them, check that every instrument that can answer *Breaks* has a real case it must call
//! consistent and a counterfactual it must call *Breaks*, and compare the model's numbers with the
//! published figures that the cases come from.
#![allow(missing_docs, clippy::unreadable_literal)]

use std::collections::BTreeMap;

use plumb_engine::Inputs;
use plumb_engine::InstrumentId;
use plumb_engine::RobustnessRequest;
use plumb_engine::Verdict;
use plumb_engine::analysis::UpstreamRequest;
use plumb_engine::calibration::Case;
use plumb_engine::calibration::Expectation;
use plumb_engine::calibration::cases;
use plumb_engine::calibration::cases_for;
use plumb_engine::evaluate;
use plumb_engine::robustness;
use plumb_engine::vehicles::falcon_9_rtls;
use plumb_engine::vehicles::super_heavy_block_1_2;

fn case(id: &str) -> Case {
	cases()
		.into_iter()
		.find(|c| c.id == id)
		.unwrap_or_else(|| panic!("no case {id}"))
}

fn fact(id: &str, key: &str) -> f64 {
	let c = case(id);
	c.check()
		.unwrap()
		.finding
		.fact(key)
		.unwrap_or_else(|| panic!("{id} has no fact {key}"))
		.value
}

/// Within `tolerance` (a fraction) of a published figure.
fn near(what: &str, model: f64, published: f64, tolerance: f64) {
	assert!(
		(model / published - 1.0).abs() <= tolerance,
		"{what}: the model gives {model}, the source {published} (allowed {:.0}%)",
		tolerance * 100.0
	);
}

#[test]
fn every_case_comes_out_as_expected() {
	// Every case is checked before the test fails, so one run lists every case that moved.
	let wrong: Vec<String> = cases()
		.iter()
		.filter_map(|c| {
			let done = c.check().unwrap_or_else(|e| panic!("{}: {e}", c.id));
			(!done.passed).then(|| {
				format!(
					"{} should be {} but is {}: {}",
					c.id,
					c.expect.label(),
					done.finding.verdict.label(),
					done.finding.summary
				)
			})
		})
		.collect();
	assert!(wrong.is_empty(), "{}", wrong.join("\n\n"));
}

#[test]
fn every_instrument_that_can_break_has_a_real_case_and_a_counterfactual() {
	for id in InstrumentId::ALL {
		let own = cases_for(id);
		assert!(
			own.iter().any(|c| c.expect == Expectation::Consistent),
			"{id} has no real case it must report as consistent"
		);
		assert!(
			own.iter().any(|c| c.expect == Expectation::Breaks),
			"{id} has no counterfactual it must report as Breaks"
		);
	}
}

#[test]
fn every_case_names_a_secure_source_and_says_what_is_estimated() {
	for c in cases() {
		assert!(
			c.source
				.url
				.as_deref()
				.is_some_and(|u| u.starts_with("https://")),
			"{}: {:?}",
			c.id,
			c.source
		);
		assert!(!c.note.is_empty() && !c.title.is_empty(), "{}", c.id);
	}
}

#[test]
fn a_case_the_model_cannot_decide_says_why() {
	let half = case("booster-super-heavy-half-propellant");
	let f = half.check().unwrap().finding;
	assert_eq!(f.verdict, Verdict::CantTell);
	assert!(f.summary.contains("model's own error"), "{}", f.summary);
	let m = f
		.margins
		.iter()
		.find(|m| m.best_case_required.is_some())
		.unwrap();
	assert!(m.utilisation > 1.0, "the usual reading does not fit");
	assert!(
		m.best_case_required.unwrap() <= m.available,
		"but the best case does"
	);
}

// ---- the booster return, against what was flown ---------------------------------------------

#[test]
fn super_heavy_catches_reproduce_the_published_timings() {
	let id = "booster-super-heavy-5";
	// Wikipedia's timeline for flight 5: boostback 2:45 to 3:41 (56 s), landing burn 6:30 to 6:54 (24 s),
	// 169 s from the end of the boostback to the start of the landing burn. SpaceX on flight 7: peak
	// about 90 km, more than 60 km downrange, landing burn started within 40 m of the target.
	near("peak height", fact(id, "apogee_altitude"), 90_000.0, 0.10);
	assert!(fact(id, "max_downrange") > 60_000.0);
	near("coast time", fact(id, "coast_time"), 171.0, 0.15);
	near(
		"landing burn time",
		fact(id, "landing_burn_time"),
		24.0,
		0.30,
	);
	// The model burns its engines at full thrust, so its boostback is shorter than a real, throttled one.
	let bb = fact(id, "boostback_burn_time");
	assert!(
		bb < 56.0 && bb > 56.0 * 0.6,
		"{bb} s against the published 56 s"
	);
	// The booster is near the speed of sound when the landing burn lights (timelines: transonic 5 to 22 s earlier).
	let v = fact(id, "landing_burn_speed");
	assert!((200.0..450.0).contains(&v), "{v} m/s");
	// The return comes down over the pad, within the solver's tolerance.
	assert!(fact(id, "miss_at_landing_burn_start").abs() < 100.0);
}

#[test]
fn falcon_9_return_has_the_published_shape() {
	let id = "booster-falcon-9-rtls";
	// Three engines for the boostback, a roughly 20 s entry burn of three engines, a single-engine landing.
	// A NASA data sheet and a forum thread describe a roughly 30 s boostback and a peak near 130 km; both are
	// read second-hand, so only loose bounds are held.
	let bb = fact(id, "boostback_burn_time");
	assert!((20.0..50.0).contains(&bb), "{bb} s");
	near("peak height", fact(id, "apogee_altitude"), 130_000.0, 0.25);
	near(
		"entry burn propellant",
		fact(id, "entry_burn_propellant"),
		3.0 * 845_200.0 / (9.80665 * 282.0) * 20.0,
		0.05,
	);
	assert!(fact(id, "landing_burn_time") < 40.0);
}

/// Over the ranges the sources leave open, a return that was flown must not come out as Breaks.
fn share_not_breaking(
	preset: &plumb_engine::vehicles::VehiclePreset,
	fixed: Inputs,
	samples: u32,
) -> f64 {
	let ranges = preset.ranges_for(InstrumentId::BoosterReturn);
	let r = robustness(&RobustnessRequest {
		instrument: InstrumentId::BoosterReturn,
		inputs: fixed,
		vary: None,
		ranges,
		together: Vec::new(),
		samples,
		seed: 2026,
		upstream: None,
	})
	.unwrap();
	let c = r.counts;
	let judged = c.holds + c.strained + c.cant_tell + c.breaks;
	f64::from(judged - c.breaks) / f64::from(judged)
}

#[test]
fn a_return_that_was_flown_rarely_comes_out_as_breaks_over_its_published_ranges() {
	// Samples that break can only come from combinations the sources leave open (a heavy booster with little
	// propellant left, say), and such combinations are ones the flight itself rules out. At least half of
	// the Super Heavy space and most of the Falcon 9 space must stand, and the usual values must be consistent
	// (see every_case_comes_out_as_expected). The Super Heavy ranges are the wider, because its propellant at
	// separation, staging angle and aerodynamics are all unpublished.
	let sh = super_heavy_block_1_2();
	let f9 = falcon_9_rtls();
	for (label, preset, fixed, at_least) in [
		(
			"Super Heavy",
			&sh,
			Inputs::new().with("boostback_engines", 10.0),
			0.5,
		),
		("Falcon 9", &f9, Inputs::new(), 0.7),
	] {
		let share = share_not_breaking(preset, fixed, 60);
		assert!(
			share >= at_least,
			"{label}: only {share:.2} of the samples do not break"
		);
	}
}

#[test]
fn the_ascent_and_the_return_agree_with_one_another_in_every_sample() {
	// Sampling the return after the ascent it follows: the staging conditions come from the flown ascent, so
	// the return is only asked about stagings the ascent could produce.
	let ship = plumb_engine::vehicles::starship_v3();
	let request = |upstream: Option<UpstreamRequest>| {
		RobustnessRequest {
			instrument: InstrumentId::BoosterReturn,
			inputs: Inputs::new(),
			vary: None,
			ranges: ship.ranges_for(InstrumentId::BoosterReturn),
			together: Vec::new(),
			samples: 30,
			seed: 7,
			upstream,
		}
	};
	let upstream = || {
		UpstreamRequest {
			instrument: InstrumentId::LaunchAscent,
			inputs: Inputs::new().with("payload_mass", 44_000.0),
			vary: Some(
				[
					"stage1_dry_mass",
					"stage1_thrust_vac",
					"stage1_isp_sl",
					"stage1_isp_vac",
					"propellant_at_staging",
				]
				.map(str::to_owned)
				.to_vec(),
			),
			ranges: ship.ranges_for(InstrumentId::LaunchAscent),
		}
	};
	let a = robustness(&request(Some(upstream()))).unwrap();
	let b = robustness(&request(Some(upstream()))).unwrap();
	assert_eq!(a, b, "the same seed gives the same answer");
	let c = a.counts;
	assert_eq!(
		c.holds + c.strained + c.breaks + c.cant_tell + c.invalid + c.upstream_failed,
		a.samples
	);
	// The upstream inputs are sampled and reported, together with the return's own.
	assert!(a.varied.iter().any(|v| v.key == "stage1_thrust_vac"));
	assert!(a.varied.iter().any(|v| v.key == "landing_engines_min"));
	// The independent sampler draws staging conditions that no ascent made, and says something different.
	let independent = robustness(&request(None)).unwrap();
	assert_eq!(independent.counts.upstream_failed, 0);
	assert_ne!(independent.counts, a.counts);
}

// ---- the other instruments, against their published figures ---------------------------------

#[test]
fn stardust_and_apollo_match_the_published_entry_figures() {
	// Stardust: peak deceleration 34 g (Wikipedia); peak heating 942 W/cm² computed after the flight
	// (NASA papers, read in a search summary), against 1 200 W/cm² predicted before it.
	near(
		"Stardust peak deceleration",
		fact("entry-stardust", "peak_deceleration") / 9.80665,
		34.0,
		0.15,
	);
	near(
		"Stardust peak heating",
		fact("entry-stardust", "peak_heating_rate") / 1.0e4,
		942.0,
		0.30,
	);
	// Apollo 11: peak deceleration 6.51 g in the mission report, 6.73 g in the post-flight analysis.
	near(
		"Apollo 11 peak deceleration",
		fact("entry-apollo-11", "peak_deceleration") / 9.80665,
		6.6,
		0.20,
	);
	// Shuttle: the carbon–carbon nose cap saw about 1 650 °C; a glowing skin at the model's peak heating is within 15%.
	let t = fact("entry-shuttle", "skin_temperature_at_peak") - 273.15;
	near("Shuttle nose temperature", t, 1_650.0, 0.15);
}

#[test]
fn the_baumgartner_jump_peaks_near_its_published_speed() {
	// 1 357.64 km/h (377.1 m/s), reached after about 40 s at about 30 km (Wikipedia, Red Bull Stratos).
	let peak = fact("fall-baumgartner", "peak_speed");
	near("peak speed", peak, 377.1, 0.10);
	let height = fact("fall-baumgartner", "peak_speed_height");
	near("height of the peak", height * 1.0, 30_000.0, 0.25);
}

#[test]
fn beirut_windows_break_about_where_homes_were_damaged() {
	// Homes were damaged as far as 10 km (Wikipedia); the model's window-breaking distance for 1.1 kt is 10 km.
	near(
		"window-breaking distance",
		fact("blast-beirut-windows", "windows_break_distance"),
		10_000.0,
		0.15,
	);
	// Cyprus is 240 km away; the shock takes about 12 minutes, not seconds.
	let c = case("blast-beirut-heard");
	let f = evaluate(
		InstrumentId::BlastEffects,
		&c.inputs.clone().with("distance", 240_000.0),
	)
	.unwrap();
	let t = f.fact("arrival_time").unwrap().value;
	assert!((600.0..900.0).contains(&t), "{t} s");
}

#[test]
fn nothing_is_said_in_loaded_words() {
	// The engine says consistent or inconsistent, never what is or is not so.
	let forbidden = [
		"true", "false", "fake", "hoax", "debunked", "debunk", "fraud",
	];
	for c in cases() {
		let text = format!("{} {} {}", c.title, c.note, c.source.label);
		for word in text.split(|ch: char| !ch.is_alphanumeric()) {
			assert!(
				!forbidden.contains(&word.to_lowercase().as_str()),
				"{}: {word}",
				c.id
			);
		}
		let done = c.check().unwrap();
		let json = serde_json::to_string(&done.finding).unwrap();
		for word in json.split(|ch: char| !ch.is_alphanumeric()) {
			assert!(
				!forbidden.contains(&word.to_lowercase().as_str()),
				"{}: {word}",
				c.id
			);
		}
	}
}

#[test]
fn a_map_of_cases_by_instrument_is_complete() {
	let mut counts: BTreeMap<InstrumentId, (u32, u32)> = BTreeMap::new();
	for c in cases() {
		let e = counts.entry(c.instrument).or_default();
		match c.expect {
			Expectation::Consistent | Expectation::NotBroken => e.0 += 1,
			Expectation::Breaks => e.1 += 1,
			Expectation::CantTell => {}
		}
	}
	assert_eq!(counts.len(), InstrumentId::ALL.len());
}
