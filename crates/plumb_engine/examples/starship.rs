//! A worked example: the Starship flight 15 claims, run through the instruments.
//!
//! Run it with `cargo run --release -p plumb_engine --example starship`.
//!
//! Every number comes from [`plumb_engine::vehicles::starship_v3`], whose ranges carry their
//! sources, or from the sources named beside it here. Nothing in this program says whether the
//! flight happened; it shows what the physics leaves room for under stated assumptions.
#![allow(clippy::print_stdout, clippy::too_many_lines)]

use std::time::Instant;

use plumb_engine::BreakGoal;
use plumb_engine::BreakPointRequest;
use plumb_engine::Finding;
use plumb_engine::Inputs;
use plumb_engine::InstrumentId;
use plumb_engine::RobustnessRequest;
use plumb_engine::analysis::UpstreamRequest;
use plumb_engine::break_point;
use plumb_engine::evaluate;
use plumb_engine::geo::distance;
use plumb_engine::instruments::sun_shadow::epoch_seconds;
use plumb_engine::math::rad;
use plumb_engine::robustness;
use plumb_engine::vehicles::starship_v3;

fn show(f: &Finding) {
	println!("{} -> {}", f.instrument, f.verdict.label());
	println!("  {}", f.summary);
	if let Some(m) = f.margins.first() {
		println!(
			"  tightest margin: {} ({} needed, {} available)",
			m.label, m.required_text, m.available_text
		);
	}
}

fn main() {
	let ship = starship_v3();
	println!("# {} ({})\n{}\n", ship.name, ship.version, ship.confidence);

	println!("## Inputs and where they come from");
	for v in &ship.values {
		let src = v
			.sources
			.iter()
			.map(|s| s.url.clone().unwrap_or_else(|| s.label.clone()))
			.collect::<Vec<_>>()
			.join("; ");
		println!(
			"  {:<26} {:>14.4e} .. {:>14.4e} .. {:>14.4e}   {src}",
			v.key, v.span.low, v.span.likely, v.span.high
		);
	}

	println!("\n## Claim: it reached orbit (about 276 by 278 km at 30.5 degrees)");
	// Flight 15 at the end of its first burn was suborbital; a 92 m/s burn at T+26 min made it orbital
	// (Jonathan McDowell via Wikipedia, "Starship flight 15").
	let orbit = evaluate(
		InstrumentId::OrbitState,
		&Inputs::new()
			.with("altitude", 277_000.0)
			.with("speed", 7_749.0)
			.with("flight_path_angle", 0.0)
			.with("heading", rad(60.0)),
	)
	.expect("orbit.state");
	show(&orbit);
	let short = evaluate(
		InstrumentId::OrbitState,
		&Inputs::new()
			.with("altitude", 195_000.0)
			.with("speed", 7_570.0)
			.with("flight_path_angle", 0.0),
	)
	.expect("orbit.state");
	println!("  and just short of orbit (about 195 km, 7.57 km/s, level):");
	show(&short);

	println!("\n## Claim: the vehicle can put 44 t into that orbit");
	let budget = evaluate(
		InstrumentId::LaunchDeltaV,
		&ship.inputs_for(InstrumentId::LaunchDeltaV),
	)
	.expect("delta_v");
	show(&budget);

	println!("\n## Claim: flown with a simple steering plan, it reaches orbit");
	let ascent_inputs = ship.inputs_for(InstrumentId::LaunchAscent);
	let ascent = evaluate(InstrumentId::LaunchAscent, &ascent_inputs).expect("ascent");
	show(&ascent);
	let runs = 50;
	let start = Instant::now();
	for _ in 0..runs {
		evaluate(InstrumentId::LaunchAscent, &ascent_inputs).expect("ascent");
	}
	println!(
		"  launch.ascent takes {:?} per run on this machine",
		start.elapsed() / runs
	);

	println!(
		"\n## Try to break it: how weak could the booster's engines be before the ascent fails?"
	);
	let weak = break_point(&BreakPointRequest {
		instrument: InstrumentId::LaunchAscent,
		inputs: ascent_inputs.clone(),
		key: "stage1_thrust_vac".to_owned(),
		goal: BreakGoal::Breaks,
		reported: None,
		plausible: ship.span("stage1_thrust_vac"),
	})
	.expect("break point");
	println!("  {}", weak.summary);

	println!(
		"\n## Claim: the booster flew back and could be caught (inputs carried over from the ascent)"
	);
	let back_inputs = ship
		.inputs_for(InstrumentId::BoosterReturn)
		.merged(&ascent.carry_over(InstrumentId::BoosterReturn));
	let back = evaluate(InstrumentId::BoosterReturn, &back_inputs).expect("booster.return");
	show(&back);

	println!(
		"\n## Try to break it: how little propellant could the booster have left at staging before the return breaks?"
	);
	let bp = break_point(&BreakPointRequest {
		instrument: InstrumentId::BoosterReturn,
		inputs: back_inputs.clone(),
		key: "propellant_at_staging".to_owned(),
		goal: BreakGoal::Breaks,
		reported: None,
		plausible: ship.span("propellant_at_staging"),
	})
	.expect("break point");
	println!("  {}", bp.summary);

	println!(
		"\n## How much room does the physics leave? (booster return after a sampled ascent, 400 samples, seed 2026)"
	);
	// Each sample flies the ascent first and carries its staging conditions, and the booster it
	// shares with the return, forward, so the return is never asked about a staging that the
	// ascent could not have produced.
	let room = robustness(&RobustnessRequest {
		instrument: InstrumentId::BoosterReturn,
		inputs: Inputs::new(),
		vary: None,
		ranges: ship.ranges_for(InstrumentId::BoosterReturn),
		together: Vec::new(),
		samples: 400,
		seed: 2026,
		upstream: Some(UpstreamRequest {
			instrument: InstrumentId::LaunchAscent,
			inputs: Inputs::new().with("payload_mass", 44_000.0),
			vary: Some(
				[
					"stage1_dry_mass",
					"stage1_thrust_vac",
					"stage1_isp_sl",
					"stage1_isp_vac",
					"stage2_dry_mass",
					"stage2_thrust_vac",
					"stage2_isp_vac",
					"drag_coefficient",
					"propellant_at_staging",
				]
				.map(str::to_owned)
				.to_vec(),
			),
			ranges: ship.ranges_for(InstrumentId::LaunchAscent),
		}),
	})
	.expect("robustness");
	println!("  {}", room.summary);

	println!("\n## Could a witness in Brownsville have seen and heard the launch?");
	// A hypothetical witness in Brownsville, Texas, about 36 km from Starbase, watching the rocket at the
	// height of staging (about 65 km). Space.com reports the booster explosion was visible from over 10 miles.
	let sight = evaluate(
		InstrumentId::SightHorizon,
		&Inputs::new()
			.with("observer_height", 2.0)
			.with("target_height", 65_000.0)
			.with("distance", 36_000.0)
			.with("observer_latitude", rad(25.90))
			.with("observer_longitude", rad(-97.50)),
	)
	.expect("sight.horizon");
	show(&sight);
	let starbase = (rad(25.997), rad(-97.157));
	let crowd = distance(starbase.0, starbase.1, rad(25.90), rad(-97.50));
	let sound = evaluate(
		InstrumentId::SoundArrival,
		&Inputs::new()
			.with("distance", crowd)
			.with("delay", 104.0)
			.with("air_temperature", 295.0),
	)
	.expect("sound.arrival");
	show(&sound);

	println!("\n## Catch time and the sun (catch at 2026-11-14 21:20 UTC)");
	let sun = evaluate(
		InstrumentId::SunShadow,
		&Inputs::new()
			.with("time", epoch_seconds(2026, 11, 14, 21, 20, 4))
			.with("latitude", rad(25.997))
			.with("longitude", rad(-97.157)),
	)
	.expect("sun.shadow");
	show(&sun);

	println!(
		"\n## How fast would someone have to move to get from the tower to Brownsville in 30 minutes?"
	);
	let travel = evaluate(
		InstrumentId::MotionTravel,
		&Inputs::new()
			.with("from_latitude", rad(25.997))
			.with("from_longitude", rad(-97.157))
			.with("to_latitude", rad(25.90))
			.with("to_longitude", rad(-97.50))
			.with("time_available", 1_800.0),
	)
	.expect("motion.travel");
	show(&travel);
}
