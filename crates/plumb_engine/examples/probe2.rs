#![allow(clippy::print_stdout, missing_docs)]
use plumb_engine::vehicles::*;
use plumb_engine::*;
fn main() {
	let ship = starship_v3();
	let base = ship.inputs_for(InstrumentId::BoosterReturn);
	for p in [450_000.0, 600_000.0, 700_000.0, 800_000.0] {
		let f = evaluate(
			InstrumentId::BoosterReturn,
			&base.clone().with("propellant_at_staging", p),
		)
		.unwrap();
		let g = |k: &str| f.fact(k).map_or(f64::NAN, |x| x.value);
		println!(
			"P {p}: {} u {:.3} req {:.0} best {:.0} LB alt {:.1} km v {:.0} left {:.0}",
			f.verdict.label(),
			f.margins
				.iter()
				.find(|m| m.label.starts_with("Propellant"))
				.unwrap()
				.utilisation,
			g("propellant_required") / 1e3,
			g("propellant_required_best_case") / 1e3,
			g("landing_burn_altitude") / 1e3,
			g("landing_burn_speed"),
			g("propellant_left_at_catch") / 1e3
		);
	}
}
