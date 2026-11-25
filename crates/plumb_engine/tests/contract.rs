//! The contract with callers: typed errors instead of panics, finite output, JSON round trips,
//! schemas, and plain-English text.
#![allow(missing_docs, clippy::unreadable_literal)]

use std::str::FromStr;

use plumb_engine::BreakGoal;
use plumb_engine::BreakPointRequest;
use plumb_engine::EngineError;
use plumb_engine::Finding;
use plumb_engine::Inputs;
use plumb_engine::InstrumentId;
use plumb_engine::InstrumentSpec;
use plumb_engine::RobustnessRequest;
use plumb_engine::break_point;
use plumb_engine::catalogue;
use plumb_engine::describe;
use plumb_engine::evaluate;
use plumb_engine::rng::Sampler;
use plumb_engine::robustness;
use plumb_engine::vehicles::presets;
use serde_json::Value;

fn strings(v: &Value, out: &mut Vec<String>) {
	match v {
		Value::String(s) => out.push(s.clone()),
		Value::Array(a) => a.iter().for_each(|x| strings(x, out)),
		Value::Object(o) => o.values().for_each(|x| strings(x, out)),
		_ => {}
	}
}

/// Words the engine must never write: it says "consistent" or "inconsistent", never what is
/// or is not so, and it does not name the people who doubt.
const FORBIDDEN: [&str; 7] = [
	"true", "false", "fake", "hoax", "debunked", "debunk", "fraud",
];

fn assert_plain(label: &str, v: &Value) {
	let mut all = Vec::new();
	strings(v, &mut all);
	for s in all {
		for word in s.split(|c: char| !c.is_alphanumeric()) {
			let lower = word.to_lowercase();
			assert!(
				!FORBIDDEN.contains(&lower.as_str()),
				"{label}: the word \"{word}\" appears in: {s}"
			);
		}
	}
}

fn numbers_are_finite(f: &Finding) {
	for m in &f.margins {
		assert!(
			m.required.is_finite() && m.available.is_finite() && m.utilisation.is_finite(),
			"{}: {m:?}",
			f.instrument
		);
	}
	for x in &f.facts {
		assert!(
			x.value.is_finite()
				&& x.low.is_none_or(f64::is_finite)
				&& x.high.is_none_or(f64::is_finite),
			"{}: {x:?}",
			f.instrument
		);
	}
	for d in &f.difficulties {
		assert!(d.weight.is_finite() && (0.0..=1.0).contains(&d.weight));
	}
	let total: f64 = f.difficulties.iter().map(|d| d.weight).sum();
	assert!(
		f.difficulties.is_empty() || (total - 1.0).abs() < 1e-9 || total == 0.0,
		"weights add to {total}"
	);
	for p in f
		.geometry
		.paths
		.iter()
		.flat_map(|p| &p.points)
		.chain(f.geometry.rings.iter().flat_map(|r| &r.points))
		.chain(f.geometry.points.iter().map(|m| &m.at))
	{
		assert!(
			p.lat_deg.is_finite()
				&& p.lon_deg.is_finite()
				&& p.alt_m.is_finite()
				&& p.t_s.is_finite()
		);
		assert!(
			(-90.0..=90.0).contains(&p.lat_deg) && (-180.0..=180.0).contains(&p.lon_deg),
			"{p:?}"
		);
	}
}

#[test]
fn every_instrument_has_a_complete_spec() {
	let specs = catalogue();
	assert_eq!(specs.len(), 11);
	for s in &specs {
		assert!(
			!s.title.is_empty() && !s.question.is_empty() && !s.claim.is_empty(),
			"{}",
			s.id
		);
		assert!(
			!s.limits.is_empty(),
			"{} must state what its model leaves out",
			s.id
		);
		assert!(!s.formulas.is_empty(), "{} must cite its formulas", s.id);
		for f in &s.formulas {
			assert!(
				f.source
					.url
					.as_deref()
					.is_some_and(|u| u.starts_with("https://")),
				"{}: {f:?}",
				s.id
			);
		}
		for i in &s.inputs {
			assert!(
				!i.help.is_empty(),
				"{}.{} needs a plain explanation",
				s.id,
				i.key
			);
			assert!(!i.label.is_empty() && !i.unit.is_empty());
			assert!(
				i.plausible.is_ordered(),
				"{}.{}: {:?}",
				s.id,
				i.key,
				i.plausible
			);
			assert!(
				i.hard.min <= i.plausible.low && i.plausible.high <= i.hard.max,
				"{}.{}: plausible range outside the hard range",
				s.id,
				i.key
			);
			assert!(!i.sources.is_empty(), "{}.{} needs a source", s.id, i.key);
		}
		// Keys are unique.
		let mut keys: Vec<_> = s.inputs.iter().map(|i| i.key.as_str()).collect();
		keys.sort_unstable();
		keys.dedup();
		assert_eq!(keys.len(), s.inputs.len(), "{} has duplicate keys", s.id);
	}
}

#[test]
fn defaults_run_and_serialise_to_json_that_reads_back() {
	for id in InstrumentId::ALL {
		let f = evaluate(id, &Inputs::new()).unwrap_or_else(|e| panic!("{id}: {e}"));
		numbers_are_finite(&f);
		assert!(
			!f.summary.is_empty() || f.verdict == plumb_engine::Verdict::CantTell,
			"{id}"
		);
		let json = serde_json::to_string(&f).unwrap();
		let back: Finding = serde_json::from_str(&json).unwrap();
		assert_eq!(f, back, "{id} does not survive a JSON round trip");
		// The id is the dotted string.
		let value: Value = serde_json::from_str(&json).unwrap();
		assert_eq!(value["instrument"], id.as_str());
		assert!(
			["holds", "strained", "breaks", "cant_tell"]
				.contains(&value["verdict"].as_str().unwrap())
		);
	}
}

#[test]
fn everything_the_engine_writes_is_plain_and_avoids_loaded_words() {
	for s in catalogue() {
		assert_plain(
			&format!("spec {}", s.id),
			&serde_json::to_value(&s).unwrap(),
		);
	}
	for id in InstrumentId::ALL {
		let f = evaluate(id, &Inputs::new()).unwrap();
		assert_plain(&format!("finding {id}"), &serde_json::to_value(&f).unwrap());
	}
	for p in presets() {
		assert_plain(
			&format!("preset {}", p.id),
			&serde_json::to_value(&p).unwrap(),
		);
		for id in [
			InstrumentId::LaunchDeltaV,
			InstrumentId::LaunchAscent,
			InstrumentId::BoosterReturn,
		] {
			let f = evaluate(id, &p.inputs_for(id));
			if let Ok(f) = f {
				assert_plain(
					&format!("{} on {id}", p.id),
					&serde_json::to_value(&f).unwrap(),
				);
			}
		}
	}
	let bp = break_point(&BreakPointRequest {
		instrument: InstrumentId::SoundArrival,
		inputs: Inputs::new(),
		key: "air_temperature".to_owned(),
		goal: BreakGoal::Breaks,
		reported: None,
		plausible: None,
	})
	.unwrap();
	assert_plain("break point", &serde_json::to_value(&bp).unwrap());
	let r = robustness(&RobustnessRequest {
		instrument: InstrumentId::SoundArrival,
		inputs: Inputs::new(),
		vary: None,
		ranges: std::collections::BTreeMap::default(),
		together: Vec::new(),
		samples: 50,
		seed: 1,
		upstream: None,
	})
	.unwrap();
	assert_plain("robustness", &serde_json::to_value(&r).unwrap());
	for e in [
		EngineError::UnknownInstrument { id: "x".into() },
		EngineError::NotFinite { key: "x".into() },
		EngineError::OutOfRange {
			key: "x".into(),
			value: 1.0,
			min: 2.0,
			max: 3.0,
		},
	] {
		assert_plain("error", &serde_json::to_value(&e).unwrap());
		assert_plain("error text", &Value::String(e.to_string()));
	}
}

#[test]
fn bad_input_is_a_typed_error_not_a_panic() {
	let id = InstrumentId::LaunchDeltaV;
	assert!(matches!(
		evaluate(id, &Inputs::new().with("payload_mass", f64::NAN)),
		Err(EngineError::NotFinite { .. })
	));
	assert!(matches!(
		evaluate(id, &Inputs::new().with("payload_mass", f64::INFINITY)),
		Err(EngineError::NotFinite { .. })
	));
	assert!(matches!(
		evaluate(id, &Inputs::new().with("payload_mass", -1.0)),
		Err(EngineError::OutOfRange { .. })
	));
	assert!(matches!(
		evaluate(id, &Inputs::new().with("warp_drive", 1.0)),
		Err(EngineError::UnknownInput { .. })
	));
	assert!(matches!(
		evaluate(
			id,
			&Inputs::new()
				.with("target_perigee_altitude", 500_000.0)
				.with("target_apogee_altitude", 300_000.0)
		),
		Err(EngineError::Inconsistent { .. })
	));
	assert!(matches!(
		evaluate(
			id,
			&Inputs::new()
				.with("stage1_prop_mass", 0.0)
				.with("stage2_prop_mass", 0.0)
		),
		Err(EngineError::Inconsistent { .. })
	));
	assert!(matches!(
		InstrumentId::from_str("nope"),
		Err(EngineError::UnknownInstrument { .. })
	));
	assert_eq!(
		InstrumentId::from_str("launch.ascent").unwrap(),
		InstrumentId::LaunchAscent
	);
	let e = evaluate(id, &Inputs::new().with("payload_mass", -1.0)).unwrap_err();
	assert!(e.to_string().contains("payload_mass"), "{e}");
	// Errors serialise too.
	let v: Value = serde_json::to_value(&e).unwrap();
	assert_eq!(v["kind"], "out_of_range");
}

#[test]
fn random_inputs_never_panic_and_always_give_finite_findings() {
	let mut rng = Sampler::new(2026);
	for id in InstrumentId::ALL {
		let spec = describe(id);
		let draws = match id {
			InstrumentId::LaunchAscent => 40,
			InstrumentId::BoosterReturn => 25,
			InstrumentId::ReentryHeating | InstrumentId::FallBallistic => 60,
			_ => 300,
		};
		let mut ok = 0;
		for n in 0..draws {
			let mut inputs = Inputs::new();
			for i in &spec.inputs {
				// Alternate between values inside the plausible range and anywhere the hard range allows.
				let (lo, hi) = if n % 2 == 0 {
					(i.plausible.low, i.plausible.high)
				} else {
					(i.hard.min, i.hard.max)
				};
				// Keep absurd hard ranges (up to 1e9) in play but log-spread so small values appear too.
				let x = if n % 4 == 3 && lo >= 0.0 && hi > lo {
					lo + (hi - lo) * rng.next_f64().powi(4)
				} else {
					lo + (hi - lo) * rng.next_f64()
				};
				inputs.set(&i.key, x);
			}
			if let Ok(f) = evaluate(id, &inputs) {
				ok += 1;
				numbers_are_finite(&f);
				serde_json::to_string(&f).unwrap();
			}
		}
		assert!(
			ok > draws / 10,
			"{id}: only {ok} of {draws} random draws were valid"
		);
	}
}

#[test]
fn extreme_edges_of_every_hard_range_do_not_panic() {
	for id in InstrumentId::ALL {
		let spec = describe(id);
		for i in &spec.inputs {
			for x in [
				i.hard.min,
				i.hard.max,
				f64::midpoint(i.hard.min, i.hard.max),
			] {
				let r = evaluate(id, &Inputs::new().with(&i.key, x));
				if let Ok(f) = r {
					numbers_are_finite(&f);
				}
			}
		}
	}
}

#[test]
fn schemas_exist_for_every_public_type() {
	fn schema<T: schemars::JsonSchema>() -> Value {
		serde_json::to_value(schemars::schema_for!(T)).unwrap()
	}
	for v in [
		schema::<Finding>(),
		schema::<InstrumentSpec>(),
		schema::<Inputs>(),
		schema::<BreakPointRequest>(),
		schema::<plumb_engine::BreakPoint>(),
		schema::<RobustnessRequest>(),
		schema::<plumb_engine::Robustness>(),
		schema::<EngineError>(),
		schema::<plumb_engine::vehicles::VehiclePreset>(),
		schema::<plumb_engine::Verdict>(),
	] {
		assert!(v.is_object());
	}
	let v = schema::<InstrumentId>();
	let text = v.to_string();
	assert!(
		text.contains("orbit.state")
			&& text.contains("launch.delta_v")
			&& text.contains("motion.travel"),
		"{text}"
	);
}

#[test]
fn presets_fill_in_instrument_inputs_and_carry_sources() {
	let ps = presets();
	assert_eq!(ps.len(), 8);
	for p in &ps {
		assert!(!p.confidence.is_empty() && !p.version.is_empty());
		for v in &p.values {
			assert!(v.span.is_ordered(), "{}.{}: {:?}", p.id, v.key, v.span);
			assert!(
				!v.sources.is_empty() && !v.note.is_empty(),
				"{}.{}",
				p.id,
				v.key
			);
		}
		for id in [InstrumentId::LaunchDeltaV, InstrumentId::LaunchAscent] {
			let spec = describe(id);
			let described = p.describe(id);
			for v in &p.values {
				if let Some(i) = described.inputs.iter().find(|i| i.key == v.key) {
					assert_eq!(i.plausible, v.span);
					let hard = spec.inputs.iter().find(|i| i.key == v.key).unwrap().hard;
					assert!(
						hard.min <= v.span.low && v.span.high <= hard.max,
						"{}.{} outside the hard range",
						p.id,
						v.key
					);
				}
			}
			assert!(evaluate(id, &p.inputs_for(id)).is_ok(), "{} on {id}", p.id);
		}
	}
	// Every number that links to the web does so over https, and the Starship preset says it is uncertain.
	let ship = plumb_engine::vehicles::preset("starship_v3").unwrap();
	assert!(ship.confidence.contains("wide"));
	for v in ps.iter().flat_map(|p| &p.values) {
		for s in &v.sources {
			assert!(
				s.url.as_deref().is_none_or(|u| u.starts_with("https://")),
				"{s:?}"
			);
		}
	}
}

#[test]
fn ascent_staging_conditions_feed_the_booster_return() {
	let ship = plumb_engine::vehicles::starship_v3();
	let ascent = evaluate(
		InstrumentId::LaunchAscent,
		&ship.inputs_for(InstrumentId::LaunchAscent),
	)
	.unwrap();
	let carried = ascent.carry_over(InstrumentId::BoosterReturn);
	for key in [
		"staging_altitude",
		"staging_speed",
		"staging_flight_path_angle",
		"staging_downrange",
		"propellant_at_staging",
	] {
		assert!(carried.get(key).is_some(), "{key} should carry over");
	}
	let back = evaluate(
		InstrumentId::BoosterReturn,
		&ship
			.inputs_for(InstrumentId::BoosterReturn)
			.merged(&carried),
	)
	.unwrap();
	assert!(back.facts.iter().any(|f| f.key == "boostback_delta_v"));
	numbers_are_finite(&back);
}

#[test]
fn booster_return_physics_is_consistent() {
	let ship = plumb_engine::vehicles::starship_v3();
	let base = ship.inputs_for(InstrumentId::BoosterReturn);
	let fact = |f: &Finding, k: &str| f.fact(k).unwrap().value;
	let f = evaluate(InstrumentId::BoosterReturn, &base).unwrap();
	// The coast ends over the pad, to within the solver's tolerance and the drift to the landing burn.
	assert!(
		fact(&f, "miss_at_landing_burn_start").abs() < 100.0,
		"{}",
		fact(&f, "miss_at_landing_burn_start")
	);
	// The boostback speed change is at least the speed it has to cancel and the burn it needs is under a few minutes.
	let v_h = f.inputs.get("staging_speed").unwrap()
		* f.inputs.get("staging_flight_path_angle").unwrap().cos();
	assert!(fact(&f, "boostback_delta_v") > v_h);
	assert!((5.0..200.0).contains(&fact(&f, "boostback_burn_time")));
	// More propellant left makes it easier, never harder.
	let rich = evaluate(
		InstrumentId::BoosterReturn,
		&base.clone().with("propellant_at_staging", 700_000.0),
	)
	.unwrap();
	assert!(
		rich.margins
			.iter()
			.find(|m| m.label.starts_with("Propellant"))
			.unwrap()
			.utilisation
			< f.margins
				.iter()
				.find(|m| m.label.starts_with("Propellant"))
				.unwrap()
				.utilisation
	);
	// A lighter booster needs less propellant to come home.
	let light = evaluate(
		InstrumentId::BoosterReturn,
		&base.clone().with("stage1_dry_mass", 200_000.0),
	)
	.unwrap();
	assert!(fact(&light, "boostback_propellant") < fact(&f, "boostback_propellant"));
	// A smaller miss and a wider catch make the accuracy margin easier.
	let sharp = evaluate(
		InstrumentId::BoosterReturn,
		&base.clone().with("position_error", 0.05),
	)
	.unwrap();
	assert!(
		sharp
			.margins
			.iter()
			.find(|m| m.label.contains("miss"))
			.unwrap()
			.status
			.is_consistent()
	);
}
