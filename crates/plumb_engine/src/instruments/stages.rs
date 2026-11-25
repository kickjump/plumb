//! The stage inputs shared by `launch.delta_v` and `launch.ascent`, and the rocket equation.
//!
//! Up to three stages. A stage with no propellant is absent, so a two-stage vehicle leaves
//! stage 3 at zero. Defaults are Falcon 9 Block 5, from [`crate::vehicles`].

use crate::finding::Fact;
use crate::input::InputSpec;
use crate::input::Resolved;
use crate::input::Source;
use crate::math::G0;
use crate::math::ln;
use crate::unit::Unit;
use crate::vehicles::falcon_9_block_5;

/// How many stages the engine supports.
pub const MAX_STAGES: usize = 3;

/// One stage, read from the inputs.
#[derive(Debug, Clone, Copy)]
pub struct Stage {
	pub dry: f64,
	pub prop: f64,
	pub thrust_vac: f64,
	pub isp_sl: f64,
	pub isp_vac: f64,
}

impl Stage {
	/// A stage that carries propellant.
	pub fn is_present(&self) -> bool {
		self.prop > 0.0
	}
}

/// Read stage `n` (1-based) from resolved inputs.
pub fn read_stage(r: &Resolved, n: usize) -> Stage {
	Stage {
		dry: r.v(&format!("stage{n}_dry_mass")),
		prop: r.v(&format!("stage{n}_prop_mass")),
		thrust_vac: r.v(&format!("stage{n}_thrust_vac")),
		isp_sl: r.v(&format!("stage{n}_isp_sl")),
		isp_vac: r.v(&format!("stage{n}_isp_vac")),
	}
}

/// Every present stage in firing order.
pub fn read_stages(r: &Resolved) -> Vec<Stage> {
	(1..=MAX_STAGES)
		.map(|n| read_stage(r, n))
		.filter(Stage::is_present)
		.collect()
}

/// The input specs for the stages, with or without thrust.
pub fn stage_inputs(include_thrust: bool) -> Vec<InputSpec> {
	let f9 = falcon_9_block_5();
	let mut out = Vec::new();
	for n in 1..=MAX_STAGES {
		let ord = ["first", "second", "third"][n - 1];
		let mut add = |suffix: &str, label: &str, unit: Unit, hard: (f64, f64), help: &str| {
			let key = format!("stage{n}_{suffix}");
			let preset = f9.values.iter().find(|v| v.key == key);
			let (plausible, sources) = preset.map_or(((0.0, 0.0, 0.0), Vec::new()), |p| {
				((p.span.low, p.span.likely, p.span.high), p.sources.clone())
			});
			let mut spec = InputSpec::quantity(
				&key,
				&format!("{label} ({ord} stage)"),
				unit,
				hard,
				plausible,
			)
			.help(help);
			if preset.is_none() && (suffix.starts_with("isp")) {
				// Absent stage: keep a harmless in-range value.
				spec = InputSpec::quantity(
					&key,
					&format!("{label} ({ord} stage)"),
					unit,
					hard,
					(300.0, 300.0, 300.0),
				)
				.help(help);
			}
			spec.sources = if sources.is_empty() {
				vec![Source::note("Zero means this stage does not exist")]
			} else {
				sources
			};
			out.push(spec);
		};
		add(
			"dry_mass",
			"Empty mass of the stage",
			Unit::Tonne,
			(0.0, 1.0e8),
			"The mass of the stage with no propellant: structure, engines, tanks.",
		);
		add(
			"prop_mass",
			"Propellant in the stage",
			Unit::Tonne,
			(0.0, 1.0e8),
			"The fuel and oxidiser (the propellant) it carries. A stage with none does not exist.",
		);
		if include_thrust {
			add(
				"thrust_vac",
				"Engine thrust in vacuum",
				Unit::MegaNewton,
				(0.0, 5.0e9),
				"The push of all the stage's engines together, in newtons, once there is no air to squeeze the exhaust.",
			);
		}
		add(
			"isp_sl",
			"Engine efficiency at sea level",
			Unit::SpecificImpulse,
			(50.0, 500.0),
			"Specific impulse: how many seconds an engine can make a weight of fuel produce its own weight in thrust. Higher means a more efficient engine. In thick air it is lower than in vacuum.",
		);
		add(
			"isp_vac",
			"Engine efficiency in vacuum",
			Unit::SpecificImpulse,
			(50.0, 500.0),
			"Specific impulse in vacuum; see engine efficiency at sea level.",
		);
	}
	out
}

/// The velocity a stage adds by the rocket equation: `Δv = Isp·g0·ln(m0/mf)`.
///
/// `m0` is the mass at ignition; `burned` is the propellant used.
pub fn rocket_dv(isp: f64, m0: f64, burned: f64) -> f64 {
	let mf = (m0 - burned).max(f64::MIN_POSITIVE);
	isp * G0 * ln(m0 / mf)
}

/// One stage's contribution to a velocity budget.
#[derive(Debug, Clone, Copy)]
pub struct StageDv {
	pub dv: f64,
	pub m0: f64,
}

/// Velocity change of every stage, bottom to top, for `payload` on top.
///
/// The first stage's effective efficiency lies between its sea-level and vacuum values
/// (`vac_fraction` of the way to vacuum); later stages burn in near-vacuum.
/// `reserve_fraction` of the first stage's propellant is held back (for a landing).
pub fn stage_budget(
	stages: &[Stage],
	payload: f64,
	vac_fraction: f64,
	reserve_fraction: f64,
) -> Vec<StageDv> {
	let mut out = Vec::with_capacity(stages.len());
	for (i, s) in stages.iter().enumerate() {
		let above: f64 = stages[i + 1..].iter().map(|t| t.dry + t.prop).sum();
		let m0 = payload + above + s.dry + s.prop;
		let used = if i == 0 {
			s.prop * (1.0 - reserve_fraction)
		} else {
			s.prop
		};
		let isp = if i == 0 {
			s.isp_sl + vac_fraction * (s.isp_vac - s.isp_sl)
		} else {
			s.isp_vac
		};
		out.push(StageDv {
			dv: rocket_dv(isp, m0, used),
			m0,
		});
	}
	out
}

/// Facts for each stage's velocity change.
pub fn stage_facts(budget: &[StageDv]) -> Vec<Fact> {
	budget
		.iter()
		.enumerate()
		.map(|(i, s)| {
			Fact::new(
				&format!("stage{}_delta_v", i + 1),
				&format!("Velocity change from stage {}", i + 1),
				s.dv,
				Unit::MetrePerSecond,
			)
		})
		.collect()
}
