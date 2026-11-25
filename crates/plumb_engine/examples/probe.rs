#![allow(clippy::print_stdout, missing_docs)]
use std::time::Instant;

use plumb_engine::vehicles::*;
use plumb_engine::*;
fn show(name: &str, inputs: &Inputs) {
	let t = Instant::now();
	let f = evaluate(InstrumentId::BoosterReturn, inputs).unwrap();
	let g = |k: &str| f.fact(k).map_or(f64::NAN, |x| x.value);
	println!(
		"=== {name} [{:?}] {} margin0 u={:.3} need {:.0} t best {:.0} t avail {:.0} t",
		t.elapsed(),
		f.verdict.label(),
		f.margins
			.iter()
			.find(|m| m.label.starts_with("Propellant"))
			.unwrap()
			.utilisation,
		g("propellant_required") / 1e3,
		g("propellant_required_best_case") / 1e3,
		f.inputs.get("propellant_at_staging").unwrap() / 1e3
	);
	println!(
		"   [{name}] pitch {:.1}deg bb {:.1}s bbprop {:.0}t entry {:.1}t apogee {:.1}km maxdr {:.1}km coast {:.0}s decel {:.1}g | LB alt {:.2}km v {:.0} t {:.1}s prop {:.1}t TW {:.2} | left {:.0}t dv {:.0}",
		g("boostback_pitch").to_degrees(),
		g("boostback_burn_time"),
		g("boostback_propellant") / 1e3,
		g("entry_burn_propellant") / 1e3,
		g("apogee_altitude") / 1e3,
		g("max_downrange") / 1e3,
		g("coast_time"),
		g("peak_air_deceleration") / 9.80665,
		g("landing_burn_altitude") / 1e3,
		g("landing_burn_speed"),
		g("landing_burn_time"),
		g("landing_burn_propellant") / 1e3,
		g("landing_thrust_to_weight"),
		g("propellant_left_at_catch") / 1e3,
		g("boostback_delta_v")
	);
}
fn main() {
	let sh = super_heavy_block_1_2();
	show("sh12", &sh.inputs_for(InstrumentId::BoosterReturn));
	show(
		"sh12 flat",
		&sh.inputs_for(InstrumentId::BoosterReturn)
			.with("boostback_pitch_search", 0.0),
	);
	show(
		"sh12 half prop",
		&sh.inputs_for(InstrumentId::BoosterReturn)
			.with("propellant_at_staging", 225_000.0),
	);
	let f9 = falcon_9_rtls();
	show("f9", &f9.inputs_for(InstrumentId::BoosterReturn));
	show(
		"f9 half",
		&f9.inputs_for(InstrumentId::BoosterReturn)
			.with("propellant_at_staging", 32_500.0),
	);
	show(
		"f9 fast",
		&f9.inputs_for(InstrumentId::BoosterReturn)
			.with("staging_speed", 2_400.0)
			.with("staging_downrange", 90_000.0),
	);
	let ship = starship_v3();
	let asc = evaluate(
		InstrumentId::LaunchAscent,
		&ship.inputs_for(InstrumentId::LaunchAscent),
	)
	.unwrap();
	show(
		"v3",
		&ship
			.inputs_for(InstrumentId::BoosterReturn)
			.merged(&asc.carry_over(InstrumentId::BoosterReturn)),
	);
}
