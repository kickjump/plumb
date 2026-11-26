//! Break points and robustness: the properties that make "try to break it" trustworthy.
#![allow(missing_docs, clippy::unreadable_literal)]

use std::collections::BTreeMap;

use plumb_engine::BreakGoal;
use plumb_engine::BreakPointRequest;
use plumb_engine::EngineError;
use plumb_engine::Inputs;
use plumb_engine::InstrumentId;
use plumb_engine::RobustnessRequest;
use plumb_engine::Span;
use plumb_engine::Verdict;
use plumb_engine::break_point;
use plumb_engine::evaluate;
use plumb_engine::robustness;
use plumb_engine::vehicles::falcon_9_block_5;

fn f9_delta_v(payload: f64) -> Inputs {
	falcon_9_block_5()
		.inputs_for(InstrumentId::LaunchDeltaV)
		.with("payload_mass", payload)
}

fn verdict_at(id: InstrumentId, inputs: &Inputs, key: &str, value: f64) -> Verdict {
	evaluate(id, &inputs.clone().with(key, value))
		.unwrap()
		.verdict
}

#[test]
fn a_break_point_really_flips_the_verdict() {
	let base = f9_delta_v(15_000.0);
	let bp = break_point(&BreakPointRequest {
		instrument: InstrumentId::LaunchDeltaV,
		inputs: base.clone(),
		key: "payload_mass".to_owned(),
		goal: BreakGoal::Breaks,
		reported: Some(22_800.0),
		plausible: None,
	})
	.unwrap();
	assert!(!bp.already_met);
	assert_ne!(bp.start_verdict, Verdict::Breaks);
	let up = bp
		.above
		.expect("more payload must eventually break the budget");
	assert!(bp.below.is_none(), "less payload never breaks it");
	assert_eq!(up.verdict_there, Verdict::Breaks);
	assert_eq!(
		verdict_at(InstrumentId::LaunchDeltaV, &base, "payload_mass", up.value),
		Verdict::Breaks
	);
	assert_ne!(
		verdict_at(
			InstrumentId::LaunchDeltaV,
			&base,
			"payload_mass",
			up.value_before
		),
		Verdict::Breaks
	);
	assert!(
		(up.value - up.value_before).abs() < 1.0,
		"bracket is {} kg wide",
		(up.value - up.value_before).abs()
	);
	// The break point follows the lossless energy floor under the most favourable efficiency: the "max payload, best case" fact, beyond the usual one.
	let finding = evaluate(InstrumentId::LaunchDeltaV, &base).unwrap();
	let cap = finding.fact("max_payload_best_case").unwrap().value;
	assert!(cap > finding.fact("max_payload").unwrap().value);
	assert!((up.value - cap).abs() < 5.0, "{} against {cap}", up.value);
	// Distances from the reported value (22.8 t) and from the plausible edge (22.8 t, from the preset spec).
	assert!((up.change_from_reported - (up.value - 22_800.0)).abs() < 1e-9);
	let frac = up.change_from_reported_fraction.unwrap();
	assert!((frac - (up.value - 22_800.0) / 22_800.0).abs() < 1e-12);
	assert_eq!(up.outside_plausible, up.beyond_plausible_edge > 0.0);
	assert_eq!(bp.nearest, Some(plumb_engine::analysis::Direction::Above));
	assert!(bp.summary.contains("Payload mass"), "{}", bp.summary);
}

#[test]
fn break_point_beyond_the_plausible_range_says_so() {
	// How weak could the first-stage engines' efficiency be before the budget fails?
	let base = f9_delta_v(15_000.0);
	let bp = break_point(&BreakPointRequest {
		instrument: InstrumentId::LaunchDeltaV,
		inputs: base.clone(),
		key: "stage2_isp_vac".to_owned(),
		goal: BreakGoal::Breaks,
		reported: None,
		plausible: Some(Span::new(345.0, 348.0, 350.0)),
	})
	.unwrap();
	let low = bp.below.expect("lower efficiency eventually breaks it");
	assert!(low.value < 345.0, "{}", low.value);
	assert!(low.outside_plausible, "{}", bp.summary);
	assert_eq!(low.plausible_edge, 345.0);
	let frac = low.beyond_plausible_edge_fraction.unwrap();
	assert!((frac - (345.0 - low.value) / 345.0).abs() < 1e-12);
	assert!(
		bp.summary.contains("below the lowest plausible value"),
		"{}",
		bp.summary
	);
	assert_eq!(
		verdict_at(
			InstrumentId::LaunchDeltaV,
			&base,
			"stage2_isp_vac",
			low.value
		),
		Verdict::Breaks
	);
}

#[test]
fn break_point_works_for_a_numerical_ascent() {
	let base = falcon_9_block_5()
		.inputs_for(InstrumentId::LaunchAscent)
		.with("payload_mass", 15_000.0);
	let bp = break_point(&BreakPointRequest {
		instrument: InstrumentId::LaunchAscent,
		inputs: base.clone(),
		key: "stage1_thrust_vac".to_owned(),
		goal: BreakGoal::Breaks,
		reported: Some(8_227_000.0),
		plausible: Some(Span::new(8_000_000.0, 8_227_000.0, 8_300_000.0)),
	})
	.unwrap();
	let low = bp
		.below
		.expect("a weak enough first stage cannot reach orbit");
	assert!(
		low.value < 2_000_000.0 && low.value > 1_000_000.0,
		"{}",
		low.value
	);
	assert_eq!(
		verdict_at(
			InstrumentId::LaunchAscent,
			&base,
			"stage1_thrust_vac",
			low.value
		),
		Verdict::Breaks
	);
	assert_ne!(
		verdict_at(
			InstrumentId::LaunchAscent,
			&base,
			"stage1_thrust_vac",
			low.value_before
		),
		Verdict::Breaks
	);
}

#[test]
fn break_point_when_already_broken_finds_where_it_recovers() {
	let base = f9_delta_v(228_000.0);
	let bp = break_point(&BreakPointRequest {
		instrument: InstrumentId::LaunchDeltaV,
		inputs: base.clone(),
		key: "payload_mass".to_owned(),
		goal: BreakGoal::Breaks,
		reported: None,
		plausible: None,
	})
	.unwrap();
	assert!(bp.already_met);
	let down = bp.below.expect("less payload makes it stop breaking");
	assert_ne!(
		verdict_at(
			InstrumentId::LaunchDeltaV,
			&base,
			"payload_mass",
			down.value
		),
		Verdict::Breaks
	);
	assert_eq!(
		verdict_at(
			InstrumentId::LaunchDeltaV,
			&base,
			"payload_mass",
			down.value_before
		),
		Verdict::Breaks
	);
	assert!(bp.summary.contains("stop breaking"));
}

#[test]
fn an_input_that_cannot_move_the_verdict_has_no_break_point() {
	let bp = break_point(&BreakPointRequest {
		instrument: InstrumentId::SoundArrival,
		inputs: Inputs::new(),
		key: "bearing_to_source".to_owned(),
		goal: BreakGoal::Breaks,
		reported: None,
		plausible: None,
	})
	.unwrap();
	assert!(bp.below.is_none() && bp.above.is_none() && bp.nearest.is_none());
	assert!(bp.summary.starts_with("No value of"), "{}", bp.summary);
}

#[test]
fn break_point_rejects_unknown_keys_and_bad_ranges() {
	let req = |key: &str, plausible: Option<Span>| {
		BreakPointRequest {
			instrument: InstrumentId::SoundArrival,
			inputs: Inputs::new(),
			key: key.to_owned(),
			goal: BreakGoal::Breaks,
			reported: None,
			plausible,
		}
	};
	assert!(matches!(
		break_point(&req("nonsense", None)),
		Err(EngineError::UnknownInput { .. })
	));
	assert!(matches!(
		break_point(&req("delay", Some(Span::new(3.0, 2.0, 1.0)))),
		Err(EngineError::InvalidRequest { .. })
	));
}

fn request(seed: u64, ranges: BTreeMap<String, Span>) -> RobustnessRequest {
	RobustnessRequest {
		instrument: InstrumentId::LaunchDeltaV,
		inputs: Inputs::new().with("payload_mass", 22_800.0),
		vary: None,
		ranges,
		together: Vec::new(),
		samples: 2_000,
		seed,
		upstream: None,
	}
}

#[test]
fn robustness_is_identical_for_the_same_seed() {
	let a = robustness(&request(42, BTreeMap::new())).unwrap();
	let b = robustness(&request(42, BTreeMap::new())).unwrap();
	assert_eq!(a, b);
	assert_eq!(serde_json_string(&a), serde_json_string(&b));
	let c = robustness(&request(43, BTreeMap::new())).unwrap();
	assert_ne!(
		a.counts, c.counts,
		"a different seed should draw different samples"
	);
	let (sa, sc) = (
		a.share_of_samples_holding.unwrap(),
		c.share_of_samples_holding.unwrap(),
	);
	assert!((sa - sc).abs() < 0.05, "{sa} against {sc}");
}

fn serde_json_string(r: &plumb_engine::Robustness) -> String {
	serde_json::to_string(r).unwrap()
}

#[test]
fn robustness_counts_add_up_and_it_is_not_a_probability_of_the_event() {
	let r = robustness(&request(7, BTreeMap::new())).unwrap();
	let c = r.counts;
	assert_eq!(
		c.holds + c.strained + c.breaks + c.cant_tell + c.invalid,
		r.samples
	);
	let share = r.share_of_all_samples_holding;
	assert!((0.0..=1.0).contains(&share));
	assert!(
		share > 0.05 && share < 0.999,
		"the example is not trivially certain either way: {share}"
	);
	assert!(
		r.meaning
			.contains("not the probability that the event happened")
	);
	assert!(r.held_fixed.contains(&"payload_mass".to_owned()));
	assert!(r.varied.iter().any(|v| v.key == "gravity_loss"));
	assert!(
		!r.varied.iter().any(|v| v.key == "launch_latitude"),
		"settings are not sampled"
	);
}

#[test]
fn robustness_moves_the_right_way_when_a_range_is_tightened() {
	let share = |ranges: BTreeMap<String, Span>| {
		robustness(&request(5, ranges))
			.unwrap()
			.share_of_all_samples_holding
	};
	let loss = |lo: f64, mid: f64, hi: f64| {
		let mut m = BTreeMap::new();
		m.insert("gravity_loss".to_owned(), Span::new(lo, mid, hi));
		m
	};
	let wide = share(loss(1_000.0, 1_400.0, 1_900.0));
	let cut_off_the_bad_end = share(loss(1_000.0, 1_200.0, 1_400.0));
	let cut_off_the_good_end = share(loss(1_600.0, 1_750.0, 1_900.0));
	assert!(
		cut_off_the_bad_end > wide,
		"{cut_off_the_bad_end} should beat {wide}"
	);
	assert!(
		cut_off_the_good_end < wide,
		"{cut_off_the_good_end} should trail {wide}"
	);
	// Pinning the loss to a single value gives all-or-nothing for that input.
	let pinned_low = share(loss(1_000.0, 1_000.0, 1_000.0));
	assert!(pinned_low > cut_off_the_bad_end - 0.2);
}

#[test]
fn robustness_reports_where_physical_failures_tend_to_happen() {
	let ranges = BTreeMap::from([("stage2_isp_vac".to_owned(), Span::new(80.0, 220.0, 350.0))]);
	let r = robustness(&request(9, ranges)).unwrap();
	let isp = r.varied.iter().find(|v| v.key == "stage2_isp_vac").unwrap();
	assert!(
		isp.percentile_when_breaking.unwrap() < 0.49,
		"failures cluster at low efficiency"
	);
}

#[test]
fn robustness_validates_its_request() {
	let mut bad = request(1, BTreeMap::new());
	bad.samples = 0;
	assert!(matches!(
		robustness(&bad),
		Err(EngineError::InvalidRequest { .. })
	));
	bad.samples = 100_001;
	assert!(matches!(
		robustness(&bad),
		Err(EngineError::InvalidRequest { .. })
	));
	let mut r = BTreeMap::new();
	r.insert("gravity_loss".to_owned(), Span::new(5.0, 1.0, 2.0));
	assert!(matches!(
		robustness(&request(1, r)),
		Err(EngineError::InvalidRequest { .. })
	));
	let mut r = BTreeMap::new();
	r.insert("gravity_loss".to_owned(), Span::new(-5.0, 1.0, 2.0));
	assert!(matches!(
		robustness(&request(1, r)),
		Err(EngineError::OutOfRange { .. })
	));
	let mut r = BTreeMap::new();
	r.insert("flux_capacitor".to_owned(), Span::new(1.0, 1.0, 2.0));
	assert!(matches!(
		robustness(&request(1, r)),
		Err(EngineError::UnknownInput { .. })
	));
}

#[test]
fn robustness_can_sample_a_numerical_instrument() {
	// Few samples keep this quick; the point is that a seeded run is repeatable end to end.
	let req = RobustnessRequest {
		instrument: InstrumentId::LaunchAscent,
		inputs: falcon_9_block_5()
			.inputs_for(InstrumentId::LaunchAscent)
			.with("payload_mass", 15_000.0),
		vary: Some(vec![
			"stage1_thrust_vac".to_owned(),
			"stage2_isp_vac".to_owned(),
			"drag_coefficient".to_owned(),
		]),
		ranges: falcon_9_block_5().ranges_for(InstrumentId::LaunchAscent),
		together: Vec::new(),
		samples: 40,
		seed: 3,
		upstream: None,
	};
	let a = robustness(&req).unwrap();
	assert_eq!(a, robustness(&req).unwrap());
	assert_eq!(
		a.varied.len(),
		a.varied.iter().filter(|v| v.range.is_ordered()).count()
	);
}

// ---- re-planned steering ---------------------------------------------------------------------

#[test]
fn a_weak_first_stage_breaks_only_where_it_cannot_leave_the_pad_whatever_the_steering() {
	// Thrust changes how much speed gravity takes, but no steering plan can prove that loss, so a
	// missed orbit with enough propellant energy is Can't tell. The one thing thrust alone settles is
	// liftoff: even the lightest first-stage stack must have thrust above its weight.
	let ship = plumb_engine::vehicles::starship_v3();
	let base = ship.inputs_for(InstrumentId::LaunchAscent);
	let find = |search: f64| {
		break_point(&BreakPointRequest {
			instrument: InstrumentId::LaunchAscent,
			inputs: base.clone().with("steering_search", search),
			key: "stage1_thrust_vac".to_owned(),
			goal: BreakGoal::Breaks,
			reported: None,
			plausible: ship.span("stage1_thrust_vac"),
		})
		.unwrap()
		.below
		.expect("a weak enough first stage cannot lift off")
	};
	let fixed = find(0.0);
	let replanned = find(1.0);
	assert!(
		(replanned.value / fixed.value - 1.0).abs() < 0.01,
		"re-planned {} N against fixed {} N",
		replanned.value,
		fixed.value
	);
	let at = |thrust: f64| {
		evaluate(
			InstrumentId::LaunchAscent,
			&base
				.clone()
				.with("steering_search", 1.0)
				.with("stage1_thrust_vac", thrust),
		)
		.unwrap()
	};
	let broken = at(replanned.value);
	assert_eq!(broken.verdict, Verdict::Breaks, "{}", broken.summary);
	let tw = broken.fact("liftoff_thrust_to_weight").unwrap().value;
	let mass = broken.fact("liftoff_mass").unwrap().value;
	let reserve = base.get("propellant_at_staging").unwrap_or_default();
	let propellant = base.get("stage1_prop_mass").unwrap();
	let expected = (mass - propellant + reserve) / mass;
	assert!(
		(tw - expected).abs() < 1e-8,
		"initial ratio {tw}, expected {expected}"
	);
	assert!(
		broken.summary.contains("cannot lift itself off the pad"),
		"{}",
		broken.summary
	);
	assert_ne!(at(replanned.value_before).verdict, Verdict::Breaks);
}

#[test]
fn re_planning_never_does_worse_than_the_plan_it_starts_from() {
	let mut rng = plumb_engine::rng::Sampler::new(5);
	for p in [
		plumb_engine::vehicles::falcon_9_block_5(),
		plumb_engine::vehicles::starship_v3(),
	] {
		let mut base = p.inputs_for(InstrumentId::LaunchAscent);
		if p.id == "falcon_9_block_5" {
			base.set("payload_mass", 15_000.0);
		}
		for _ in 0..4 {
			let scale = 0.8 + 0.4 * rng.next_f64();
			let perturbed = base.clone().with(
				"stage1_thrust_vac",
				base.get("stage1_thrust_vac").unwrap() * scale,
			);
			let flight = |search: f64| {
				evaluate(
					InstrumentId::LaunchAscent,
					&perturbed.clone().with("steering_search", search),
				)
				.unwrap()
			};
			let fixed = flight(0.0);
			let replanned = flight(1.0);
			if fixed.verdict.is_consistent() {
				assert!(
					replanned.verdict.is_consistent(),
					"{} at thrust x{scale}: {}",
					p.id,
					replanned.summary
				);
				assert!(
					replanned.margins[0].utilisation <= fixed.margins[0].utilisation + 0.005,
					"{} at thrust x{scale}",
					p.id
				);
			}
		}
	}
}

#[test]
fn one_ascent_evaluation_is_fast_enough_to_run_while_a_dial_moves() {
	// About 30 ms in a release build (it runs live as a person moves a dial). Debug builds are far slower, so
	// the bound is only enforced when optimisation is on.
	let ship = plumb_engine::vehicles::saturn_v();
	let inputs = ship.inputs_for(InstrumentId::LaunchAscent);
	let runs = 5;
	let start = std::time::Instant::now();
	for _ in 0..runs {
		evaluate(InstrumentId::LaunchAscent, &inputs).unwrap();
	}
	let each = start.elapsed() / runs;
	if !cfg!(debug_assertions) {
		assert!(each.as_millis() <= 45, "{each:?} per run");
	}
}
