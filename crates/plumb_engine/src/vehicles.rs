//! Vehicle presets: each number is a range with its source.
//!
//! Public figures for Starship change between versions and `SpaceX` publishes few of them, so
//! its ranges are deliberately wide and say where a figure is an estimate rather than a
//! published number. Falcon 9 and Saturn V are far better documented.
//!
//! A preset speaks the same keys as the instruments (`stage1_dry_mass`, `payload_mass`, …),
//! so [`VehiclePreset::inputs`] plugs straight into [`crate::evaluate`] and
//! [`VehiclePreset::ranges`] plugs straight into [`crate::RobustnessRequest::ranges`].

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;

use crate::input::Inputs;
use crate::input::Source;
use crate::input::Span;
use crate::instrument::InstrumentId;
use crate::instrument::InstrumentSpec;
use crate::instrument::describe;

/// One number of a vehicle, as a range, with its sources.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PresetValue {
	/// The instrument input this fills (SI).
	pub key: String,
	/// Lowest plausible, most likely, highest plausible.
	pub span: Span,
	/// Where it comes from.
	pub sources: Vec<Source>,
	/// Whether the figure is published, derived or estimated, and anything a reader should doubt.
	pub note: String,
}

/// A launch vehicle as data.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct VehiclePreset {
	/// A stable id such as `starship_v3`.
	pub id: String,
	/// The name people use.
	pub name: String,
	/// The version the figures apply to.
	pub version: String,
	/// One honest sentence on how well known the figures are.
	pub confidence: String,
	/// The numbers.
	pub values: Vec<PresetValue>,
}

impl VehiclePreset {
	/// The range for one key.
	pub fn span(&self, key: &str) -> Option<Span> {
		self.values.iter().find(|v| v.key == key).map(|v| v.span)
	}

	/// The most likely value of every number, as inputs. Keys an instrument does not have are
	/// ignored by [`Self::inputs_for`]; use that to avoid an unknown-input error.
	pub fn inputs(&self) -> Inputs {
		Inputs(
			self.values
				.iter()
				.map(|v| (v.key.clone(), v.span.likely))
				.collect(),
		)
	}

	/// The most likely values restricted to the inputs of one instrument.
	pub fn inputs_for(&self, id: InstrumentId) -> Inputs {
		let spec = describe(id);
		Inputs(
			self.values
				.iter()
				.filter(|v| spec.inputs.iter().any(|i| i.key == v.key))
				.map(|v| (v.key.clone(), v.span.likely))
				.collect(),
		)
	}

	/// The plausible ranges restricted to one instrument's inputs, ready for
	/// [`crate::RobustnessRequest::ranges`].
	pub fn ranges_for(&self, id: InstrumentId) -> BTreeMap<String, Span> {
		let spec = describe(id);
		self.values
			.iter()
			.filter(|v| spec.inputs.iter().any(|i| i.key == v.key))
			.map(|v| (v.key.clone(), v.span))
			.collect()
	}

	/// An instrument's spec with this vehicle's ranges, defaults and sources swapped in.
	pub fn describe(&self, id: InstrumentId) -> InstrumentSpec {
		let mut spec = describe(id);
		for input in &mut spec.inputs {
			if let Some(v) = self.values.iter().find(|v| v.key == input.key) {
				input.plausible = v.span;
				input.sources.clone_from(&v.sources);
			}
		}
		spec
	}
}

/// A launch site.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Site {
	/// Name.
	pub name: String,
	/// Latitude, radians.
	pub latitude: f64,
	/// Longitude, radians.
	pub longitude: f64,
	/// Where the coordinates come from.
	pub source: Source,
}

/// Some launch sites (coordinates good to about a kilometre).
pub fn sites() -> Vec<Site> {
	let s = |name: &str, lat: f64, lon: f64, page: &str| {
		Site {
			name: name.to_owned(),
			latitude: crate::math::rad(lat),
			longitude: crate::math::rad(lon),
			source: crate::instruments::wikipedia(page),
		}
	};
	vec![
		s("Starbase, Texas", 25.997, -97.157, "Starbase"),
		s(
			"Cape Canaveral SLC-40, Florida",
			28.562,
			-80.577,
			"Space_Launch_Complex_40",
		),
		s(
			"Kennedy LC-39A, Florida",
			28.608,
			-80.604,
			"Kennedy_Space_Center_Launch_Complex_39A",
		),
	]
}

fn v(key: &str, span: (f64, f64, f64), sources: Vec<Source>, note: &str) -> PresetValue {
	PresetValue {
		key: key.to_owned(),
		span: Span::new(span.0, span.1, span.2),
		sources,
		note: note.to_owned(),
	}
}

fn wiki(page: &str) -> Source {
	crate::instruments::wikipedia(page)
}

/// Every preset.
pub fn presets() -> Vec<VehiclePreset> {
	vec![starship_v3(), falcon_9_block_5(), saturn_v()]
}

/// One preset by id.
pub fn preset(id: &str) -> Option<VehiclePreset> {
	presets().into_iter().find(|p| p.id == id)
}

/// Falcon 9 Block 5 (first stage 9 × Merlin 1D, second stage 1 × Merlin Vacuum).
pub fn falcon_9_block_5() -> VehiclePreset {
	let f9 = || wiki("Falcon_9_Block_5");
	let merlin = || {
		Source::new(
			"Wikipedia: SpaceX Merlin (engine data)",
			"https://en.wikipedia.org/wiki/SpaceX_Merlin",
		)
	};
	let guide = || {
		Source::new(
			"SpaceX Falcon User's Guide",
			"https://www.spacex.com/media/falcon-users-guide-2021-09.pdf",
		)
	};
	VehiclePreset {
		id: "falcon_9_block_5".to_owned(),
		name: "Falcon 9".to_owned(),
		version: "Block 5 (2018 onward)".to_owned(),
		confidence: "Well documented: propellant loads and thrust are published; dry masses are widely quoted estimates.".to_owned(),
		values: vec![
			v("stage1_dry_mass", (21_000.0, 22_200.0, 25_000.0), vec![f9()], "Wikipedia gives 22.2 t; SpaceX does not publish it, so the range is wide."),
			v("stage1_prop_mass", (400_000.0, 410_900.0, 411_000.0), vec![f9()], "Tank capacities on Wikipedia: 287.4 t oxygen plus 123.5 t kerosene."),
			v("stage1_thrust_vac", (8_000_000.0, 8_227_000.0, 8_300_000.0), vec![wiki("Falcon_9_Full_Thrust"), merlin()], "Nine engines at about 914 kN in vacuum. Sea-level thrust is 7 607 kN."),
			v("stage1_isp_sl", (275.0, 282.0, 285.0), vec![merlin()], "Specific impulse, a measure of engine efficiency: seconds of thrust per unit weight of fuel."),
			v("stage1_isp_vac", (305.0, 311.0, 313.0), vec![merlin()], "As above, in vacuum."),
			v("stage2_dry_mass", (3_800.0, 4_000.0, 4_500.0), vec![f9()], "Wikipedia gives 4.0 t; an estimate."),
			v("stage2_prop_mass", (105_000.0, 107_500.0, 111_000.0), vec![f9()], "Tank capacities on Wikipedia: 75.2 t oxygen plus 32.3 t kerosene."),
			v("stage2_thrust_vac", (900_000.0, 934_000.0, 981_000.0), vec![f9(), merlin()], "One Merlin Vacuum engine; 934 kN (Wikipedia) to 981 kN (SpaceX user's guide, later figure)."),
			v("stage2_isp_sl", (345.0, 348.0, 350.0), vec![merlin()], "Not used: the second stage fires in near-vacuum."),
			v("stage2_isp_vac", (345.0, 348.0, 350.0), vec![merlin()], "Merlin Vacuum specific impulse."),
			v("vertical_rise_time", (6.0, 9.0, 12.0), vec![Source::note("Tuned by this engine so that the simulated flight reaches orbit; not a published figure")], "Seconds of straight-up climb in the steering plan. A steering choice, not a vehicle property."),
			v("final_climb_angle", (0.26, 0.44, 0.70), vec![Source::note("Tuned by this engine (about 15 to 40 degrees); not a published figure")], "Climb angle in radians when the first stage burns out; a steering choice, not a vehicle property."),
			v("payload_mass", (17_500.0, 18_500.0, 22_800.0), vec![f9(), guide()], "Published payload to low Earth orbit: 22.8 t when the booster is thrown away, 18.5 t when it is recovered (Wikipedia)."),
			v("diameter", (3.66, 3.66, 3.7), vec![f9()], "Body diameter."),
			v("drag_coefficient", (0.25, 0.30, 0.45), vec![Source::note("Modelling estimate for a slender rocket; not published")], "How much the air resists the rocket, as a number (the drag coefficient). Not published."),
			v("engine_thrust_sl", (780_000.0, 845_000.0, 854_000.0), vec![merlin(), f9()], "One Merlin 1D at sea level; 845 kN is the top of the throttle range on Wikipedia."),
			v("engine_min_throttle", (0.40, 0.57, 0.60), vec![f9()], "Wikipedia gives a throttle range of 845 to 482 kN (57%); SpaceX has said 40%."),
		],
	}
}

/// Saturn V as flown for Apollo 11 to 17.
pub fn saturn_v() -> VehiclePreset {
	let sv = || wiki("Saturn_V");
	let nasa = || {
		Source::new(
			"NASA, Apollo Saturn V press kits (NSSDC)",
			"https://nssdc.gsfc.nasa.gov/planetary/lunar/apollo_lv.html",
		)
	};
	let f1 = || wiki("Rocketdyne_F-1");
	let j2 = || wiki("Rocketdyne_J-2");
	VehiclePreset {
		id: "saturn_v".to_owned(),
		name: "Saturn V".to_owned(),
		version: "Apollo-era three-stage vehicle".to_owned(),
		confidence: "Very well documented by NASA; the spread between sources is a few percent."
			.to_owned(),
		values: vec![
			v(
				"stage1_dry_mass",
				(131_000.0, 137_000.0, 140_000.0),
				vec![sv(), nasa()],
				"S-IC first stage dry mass.",
			),
			v(
				"stage1_prop_mass",
				(2_000_000.0, 2_077_000.0, 2_150_000.0),
				vec![sv(), nasa()],
				"Derived on Wikipedia as gross 2 214 t minus dry 137 t.",
			),
			v(
				"stage1_thrust_vac",
				(37_000_000.0, 38_850_000.0, 39_000_000.0),
				vec![f1(), sv()],
				"Five F-1 engines at about 7.77 MN each in vacuum (sea level 33 MN).",
			),
			v(
				"stage1_isp_sl",
				(255.0, 263.0, 265.0),
				vec![f1(), sv()],
				"Wikipedia's Saturn V page gives 260 s as a minimum.",
			),
			v(
				"stage1_isp_vac",
				(300.0, 304.0, 305.0),
				vec![f1()],
				"F-1 in vacuum.",
			),
			v(
				"stage2_dry_mass",
				(36_000.0, 43_000.0, 45_000.0),
				vec![sv(), nasa()],
				"S-II second stage; later vehicles were lighter.",
			),
			v(
				"stage2_prop_mass",
				(420_000.0, 427_000.0, 451_000.0),
				vec![sv(), nasa()],
				"Derived on Wikipedia as gross 470 t minus dry 43 t; NASA kits give up to about 451 t.",
			),
			v(
				"stage2_thrust_vac",
				(4_400_000.0, 4_900_000.0, 5_150_000.0),
				vec![sv(), j2()],
				"Five J-2 engines. Wikipedia's Saturn V page says 4.4 MN; the engine page gives about 1 MN each.",
			),
			v(
				"stage2_isp_sl",
				(421.0, 424.0, 427.0),
				vec![j2()],
				"Not used: the second stage fires in near-vacuum.",
			),
			v(
				"stage2_isp_vac",
				(421.0, 424.0, 427.0),
				vec![j2(), sv()],
				"J-2 specific impulse; 427 s at the richer mixture.",
			),
			v(
				"stage3_dry_mass",
				(13_500.0, 15_200.0, 15_500.0),
				vec![sv(), nasa()],
				"S-IVB third stage.",
			),
			v(
				"stage3_prop_mass",
				(105_000.0, 105_300.0, 109_000.0),
				vec![sv(), nasa()],
				"Derived on Wikipedia as gross 120.5 t minus dry 15.2 t.",
			),
			v(
				"stage3_thrust_vac",
				(890_000.0, 1_000_000.0, 1_033_000.0),
				vec![sv(), j2()],
				"One J-2 engine.",
			),
			v(
				"stage3_isp_sl",
				(421.0, 424.0, 427.0),
				vec![j2()],
				"Not used: the third stage fires in vacuum.",
			),
			v(
				"stage3_isp_vac",
				(421.0, 424.0, 427.0),
				vec![j2(), sv()],
				"J-2 specific impulse.",
			),
			v(
				"vertical_rise_time",
				(8.0, 12.0, 15.0),
				vec![Source::note(
					"Tuned by this engine so that the simulated flight reaches orbit; Apollo vehicles rose vertically for about 12 s",
				)],
				"Seconds of straight-up climb in the steering plan.",
			),
			v(
				"final_climb_angle",
				(0.61, 0.70, 0.79),
				vec![Source::note(
					"Tuned by this engine (about 35 to 45 degrees); not a published figure",
				)],
				"Climb angle in radians when the first stage burns out.",
			),
			v(
				"payload_mass",
				(40_000.0, 43_500.0, 49_000.0),
				vec![sv(), nasa()],
				"Mass sent toward the Moon (Wikipedia: 43.5 t). Capacity to low Earth orbit is about 140 t including the spent third stage.",
			),
			v(
				"diameter",
				(10.0, 10.0, 10.1),
				vec![sv()],
				"First- and second-stage diameter.",
			),
			v(
				"drag_coefficient",
				(0.35, 0.45, 0.60),
				vec![Source::note("Modelling estimate; not published")],
				"How much the air resists the rocket (the drag coefficient).",
			),
		],
	}
}

/// Starship with Super Heavy, Block 3 ("V3"), the version flown from May 2026.
pub fn starship_v3() -> VehiclePreset {
	let sh = || wiki("SpaceX_Super_Heavy");
	let ss = || wiki("SpaceX_Starship_(spacecraft)");
	let raptor = || wiki("SpaceX_Raptor");
	let f15 = || wiki("Starship_flight_15");
	let nse = || {
		Source::new(
			"New Space Economy: detailed review of Starship V3 (16 Apr 2026)",
			"https://newspaceeconomy.ca/2026/04/16/detailed-review-of-starship-v3/",
		)
	};
	let est = |what: &str| Source::note(&format!("Estimate by this engine's authors: {what}"));
	VehiclePreset {
		id: "starship_v3".to_owned(),
		name: "Starship with Super Heavy".to_owned(),
		version: "Block 3 (\"V3\"), flights 12 to 15, 2026".to_owned(),
		confidence: "Poorly documented. SpaceX publishes few figures and they change between versions; ranges are wide, and several are estimates, as the notes say.".to_owned(),
		values: vec![
			v("stage1_dry_mass", (250_000.0, 280_000.0, 340_000.0), vec![sh(), est("V3 booster dry mass is not published; 275 t is the V1/V2 figure, widened")], "Not published for V3."),
			v("stage1_prop_mass", (3_400_000.0, 3_650_000.0, 3_700_000.0), vec![sh(), nse()], "3 650 t on Wikipedia for Block 3; 3 400 t in a trade review. The high end is a small allowance."),
			v("stage1_thrust_vac", (85_800_000.0, 90_800_000.0, 96_100_000.0), vec![raptor(), nse(), est("sea-level thrust of 33 Raptor 3 engines (80.9 to 90.6 MN) scaled by vacuum/sea-level specific impulse 350/330")], "Derived. The two published sea-level figures per engine disagree (2 452 kN against about 2 746 kN)."),
			v("stage1_isp_sl", (327.0, 330.0, 335.0), vec![raptor()], "Wikipedia: 327 s to 330 s for V3."),
			v("stage1_isp_vac", (345.0, 350.0, 355.0), vec![raptor()], "Wikipedia: 350 s for V3."),
			v("stage2_dry_mass", (85_000.0, 100_000.0, 150_000.0), vec![ss(), est("Block 2 was about 85 t; V3 is not published")], "Not published for V3."),
			v("stage2_prop_mass", (1_500_000.0, 1_600_000.0, 1_700_000.0), vec![ss()], "1 500 t (Block 2) to 1 600 t (SpaceX figure relayed by press). The high end is a small allowance."),
			v("stage2_thrust_vac", (15_400_000.0, 21_000_000.0, 26_500_000.0), vec![raptor(), ss(), est("the likely value is the midpoint of two sourced figures that disagree")], "Sources disagree: 15.4 MN is a sum of per-engine figures; 26.5 MN is an April 2024 announcement. Treat the likely value as a midpoint, not a measurement."),
			v("stage2_isp_sl", (327.0, 330.0, 335.0), vec![raptor()], "Not used: the ship ignites in near-vacuum."),
			v("stage2_isp_vac", (350.0, 365.0, 380.0), vec![raptor(), est("average of three sea-level Raptors (about 350 s) and three vacuum Raptors (about 380 s, recalled from public data, not re-checked)")], "Average for six engines."),
			v("vertical_rise_time", (4.0, 8.0, 12.0), vec![Source::note("Tuned by this engine so that the simulated flight reaches orbit; not a published figure")], "Seconds of straight-up climb in the steering plan."),
			v("final_climb_angle", (0.26, 0.44, 0.70), vec![Source::note("Tuned by this engine (about 15 to 40 degrees); not a published figure")], "Climb angle in radians when the first stage burns out."),
			v("payload_mass", (38_000.0, 44_000.0, 52_000.0), vec![f15()], "Flight 15 carried 26 Starlink V3 satellites, about 44 t, 'extrapolated from Flight 12' per Wikipedia: not measured."),
			v("diameter", (9.0, 9.0, 9.0), vec![sh()], "Both stages are 9 m wide."),
			v("drag_coefficient", (0.25, 0.35, 0.50), vec![Source::note("Modelling estimate for a blunt-nosed cylinder; not published")], "How much the air resists the rocket (the drag coefficient)."),
			v("propellant_at_staging", (300_000.0, 600_000.0, 900_000.0), vec![est("not published. At full thrust 33 engines burn about 26 t/s, so a 139 s burn would use more than the 3 650 t loaded; throttling must have left several hundred tonnes. The boostback (about 36 s by roughly 13 engines) needs about 350 t and the landing burn about 100 t")], "Propellant left in the booster when the ship separates. A weak estimate."),
			v("engine_thrust_sl", (2_452_000.0, 2_600_000.0, 2_746_000.0), vec![raptor(), nse()], "One Raptor 3 at sea level; the two published figures disagree."),
			v("engine_min_throttle", (0.30, 0.40, 0.50), vec![est("lowest throttle setting is not published")], "Lowest thrust as a fraction of full thrust."),
			v("boostback_engines", (13.0, 13.0, 20.0), vec![f15(), est("13 engines is consistent with a 36 s burn; flights report 20 to 32 relighting")], "Engines lit for the boostback burn."),
			v("landing_engines_max", (13.0, 13.0, 13.0), vec![f15()], "Flight 15: 13 engines lit for the landing burn."),
			v("landing_engines_min", (1.0, 2.0, 3.0), vec![est("final hover engine count is not published")], "Engines still lit in the final hover."),
			v("catch_tolerance", (0.3, 1.0, 3.0), vec![est("arm geometry and catch tolerance are not published")], "How far off target the booster may be when the arms close, in metres."),
			v("position_error", (0.10, 0.25, 1.0), vec![est("achieved landing accuracy is not published; boosters were caught on flights 5, 7 and 8, so the guidance is at least good enough for the arms of that time; the likely value is chosen so that three times the miss is a quarter of the likely catch tolerance")], "Typical (one-sigma) miss of the guidance system at the catch, in metres."),
			v("catch_altitude", (60.0, 100.0, 140.0), vec![wiki("Starbase"), est("catch height is not published; the tower is about 146 m")], "Height above ground at which the arms catch the booster."),
		],
	}
}
