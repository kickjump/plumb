//! Vehicle presets: each number is a range with its source.
//!
//! Public figures for Starship change between versions and `SpaceX` publishes few of them, so
//! its ranges are deliberately wide and say where a figure is an estimate rather than a
//! published number. Falcon 9 and Saturn V are far better documented.
//!
//! A preset speaks the same keys as the instruments (`stage1_dry_mass`, `payload_mass`, …),
//! so [`VehiclePreset::inputs`] plugs straight into [`crate::evaluate`] and
//! [`VehiclePreset::ranges_for`] plugs straight into [`crate::RobustnessRequest::ranges`].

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
use crate::math::rad;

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
				input.refresh_display_range();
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

/// A launch site and the usual launch direction, as three values with no spread (a place and a
/// direction are choices, not measurements, so they are never sampled by default).
struct LaunchSite {
	name: &'static str,
	latitude_deg: f64,
	longitude_deg: f64,
	site_sources: Vec<Source>,
	azimuth_deg: f64,
	azimuth_sources: Vec<Source>,
	azimuth_note: &'static str,
}

impl VehiclePreset {
	/// Add a target orbit tilt that a launch from this preset's own site can reach.
	#[must_use]
	fn with_target_tilt(mut self, degrees: f64, source: Source, note: &str) -> Self {
		self.values.retain(|v| v.key != "target_inclination");
		self.values.push(PresetValue {
			key: "target_inclination".to_owned(),
			span: Span::exact(rad(degrees)),
			sources: vec![source],
			note: note.to_owned(),
		});
		self
	}

	/// Add the launch site and the usual launch direction, `launch_latitude`, `launch_longitude`
	/// and `launch_azimuth`, so that a flight from this preset starts where the vehicle really
	/// starts and not at the instrument's default pad in Florida.
	#[must_use]
	fn with_launch_site(mut self, site: &LaunchSite) -> Self {
		for (key, value, sources, note) in [
			(
				"launch_latitude",
				rad(site.latitude_deg),
				site.site_sources.clone(),
				format!(
					"{}: latitude {} degrees (north is positive); good to about a kilometre, as on the cited page.",
					site.name, site.latitude_deg
				),
			),
			(
				"launch_longitude",
				rad(site.longitude_deg),
				site.site_sources.clone(),
				format!(
					"{}: longitude {} degrees (east is positive, west negative).",
					site.name, site.longitude_deg
				),
			),
			(
				"launch_azimuth",
				rad(site.azimuth_deg),
				site.azimuth_sources.clone(),
				site.azimuth_note.to_owned(),
			),
		] {
			self.values.retain(|v| v.key != key);
			self.values.push(PresetValue {
				key: key.to_owned(),
				span: Span::exact(value),
				sources,
				note,
			});
		}
		self
	}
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
	vec![
		starship_v3(),
		falcon_9_block_5(),
		saturn_v(),
		super_heavy_block_1_2(),
		falcon_9_rtls(),
		soyuz_2_1a(),
		ariane_5_eca(),
		space_shuttle(),
	]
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
			"SpaceX Falcon User's Guide (May 2025 edition; the earlier 2021 edition's link could not be checked)",
			"https://www.spacex.com/assets/media/falcon-users-guide-2025-05-09.pdf",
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
			v("stage2_thrust_vac", (900_000.0, 934_000.0, 981_000.0), vec![f9(), merlin(), guide(), Source::new("SpaceX, Falcon 9: second stage thrust 981 kN", "https://www.spacex.com/vehicles/falcon-9/")], "One Merlin Vacuum engine; 934 kN (Wikipedia) to 981 kN (SpaceX's Falcon 9 page, which the review of this engine read; the user's guide was not re-read)."),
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
	.with_launch_site(&LaunchSite {
		name: "Cape Canaveral Space Launch Complex 40, Florida",
		latitude_deg: 28.562,
		longitude_deg: -80.577,
		site_sources: vec![wiki("Cape_Canaveral_Space_Launch_Complex_40")],
		azimuth_deg: 90.0,
		azimuth_sources: vec![wiki("Launch_azimuth")],
		azimuth_note: "Due east (90 degrees from north) gives the most help from the Earth's spin and is the direction a published low-orbit payload is quoted for. Starlink flights to a 53 degree orbit head north-east instead, about 45 degrees (sin(azimuth) = cos(inclination) / cos(latitude)), and southern shells head south-east; the range allows a corridor, so this is a usual direction, not the only one.",
	})
	.with_target_tilt(
		28.562,
		wiki("Launch_azimuth"),
		"The lowest tilt a launch from this pad can reach, which is what a due-east launch gives; an orbit cannot be tilted less than the latitude of the pad. Published payloads are quoted without a tilt, so this is the least costly choice.",
	)
}

/// A Falcon 9 first stage returning to its launch site, as `booster.return` needs it.
///
/// Kept apart from [`falcon_9_block_5`] on purpose: that preset describes the rocket flown
/// with its first stage thrown away, and its ascent must not keep back the propellant a return needs.
pub fn falcon_9_rtls() -> VehiclePreset {
	let f9 = || wiki("Falcon_9_Block_5");
	let merlin = || {
		Source::new(
			"Wikipedia: SpaceX Merlin (engine data)",
			"https://en.wikipedia.org/wiki/SpaceX_Merlin",
		)
	};
	let nasa_sheet = || {
		Source::new(
			"NASA SMA, Space Launch Report: Falcon 9 v1.2 data sheet (figures read from a search summary)",
			"https://sma.nasa.gov/LaunchVehicle/assets/spacex-falcon-9-v1.2-data-sheet.pdf",
		)
	};
	VehiclePreset {
		id: "falcon_9_rtls".to_owned(),
		name: "Falcon 9 first stage returning to its launch site".to_owned(),
		version: "Block 5 stage data (2018 onward); staging speed from the Full Thrust return of December 2015 (Flight 20)".to_owned(),
		confidence: "Poorly documented for the return: stage masses and engine figures are published, but SpaceX publishes no staging conditions or propellant reserve. Those ranges are wide estimates and say so.".to_owned(),
		values: vec![
			v("stage1_dry_mass", (21_000.0, 22_200.0, 25_000.0), vec![f9()], "Wikipedia gives 22.2 t; SpaceX does not publish it, so the range is wide."),
			v("stage1_isp_sl", (275.0, 282.0, 285.0), vec![merlin()], "Specific impulse at sea level."),
			v("stage1_isp_vac", (305.0, 311.0, 313.0), vec![merlin()], "Specific impulse in vacuum."),
			v("diameter", (3.66, 3.66, 3.7), vec![f9()], "Body diameter."),
			v("engine_thrust_sl", (780_000.0, 845_000.0, 854_000.0), vec![merlin(), f9()], "One Merlin 1D at sea level; 845 kN is the top of the throttle range on Wikipedia."),
			v("engine_min_throttle", (0.40, 0.57, 0.60), vec![f9()], "Wikipedia gives a throttle range of 845 to 482 kN (57%); SpaceX has said 40%."),
			v("boostback_engines", (3.0, 3.0, 3.0), vec![f9()], "Wikipedia: only 3 engines are relit for the boostback, entry and landing burns."),
			v("entry_burn_engines", (3.0, 3.0, 3.0), vec![f9()], "Wikipedia: only 3 engines are relit for the boostback, entry and landing burns."),
			v("entry_burn_time", (15.0, 20.0, 25.0), vec![nasa_sheet(), Source::new("C-SPAN, SpaceX launch live log", "https://c-span.org/program/public-affairs-event/spacex-and-us-space-force-launch-classified-mission-craft/688264")], "About 20 s in a NASA data sheet for an early return flight and about 23 s on a later flight. Both were read from search-result summaries, not from the pages themselves, so treat them as unchecked."),
			v("entry_burn_altitude", (45_000.0, 60_000.0, 75_000.0), vec![Source::note("Estimate by this engine's authors: the height of the entry burn is not published")], "Unpublished; a wide guess."),
			v("landing_engines_max", (1.0, 1.0, 3.0), vec![f9(), nasa_sheet()], "Return-to-launch-site landings use one engine (a NASA data sheet lists 3, 3 and 1 engines for the boostback, entry and landing burns, read from a search summary); Wikipedia allows up to three."),
			v("landing_engines_min", (1.0, 1.0, 1.0), vec![f9()], "A single engine at the end."),
			v("descent_drag_area_factor", (1.0, 1.3, 2.0), vec![Source::note("Not published. A slender stage with grid fins falls close to end-on; a wide guess")], "How much more air the stage meets in the coast, falling tilted rather than end-on."),
			v("landing_thrust_to_weight", (1.8, 2.5, 3.4), vec![Source::note("Estimate by this engine's authors: not published. One engine cannot go below its throttle floor (about 1.8 times the stage's weight at the end), so this runs from the floor up toward full thrust")], "The landing burn's thrust over the stage's weight."),
			v("hover_time", (0.0, 0.0, 0.0), vec![Source::note("The stage cannot hover: one engine at its lowest throttle pushes harder than the stage's weight, so it lands by being stopped at the ground")], "No hover is claimed."),
			v("catch_altitude", (0.0, 3.0, 10.0), vec![Source::note("Estimate by this engine's authors: the height at which the legs touch down")], "Where the stage must be stopped."),
			v("catch_tolerance", (15.0, 30.0, 43.0), vec![wiki("Falcon_9_Full_Thrust")], "Landing Zone 1 is a pad 86 m across (Wikipedia); the tolerance is taken as a radius of up to 43 m, the likely value leaving room for the legs."),
			v("position_error", (1.0, 3.0, 8.0), vec![Source::note("Estimate by this engine's authors: landing accuracy is not published")], "Typical miss of the guidance."),
			v("propellant_at_staging", (45_000.0, 65_000.0, 110_000.0), vec![Source::note("Not published. Derived by this engine's authors: the three return burns at the published engine thrust use about 50 t, and the rest is margin. A wide estimate")], "Propellant left at separation."),
			v("staging_altitude", (60_000.0, 70_000.0, 80_000.0), vec![Source::note("Not published for return flights; a forum estimate of about 60 km (Tesla Motors Club thread on CRS-10) is widened. Unchecked")], "Height at separation."),
			v("staging_speed", (1_500.0, 1_670.0, 1_900.0), vec![wiki("SpaceX_reusable_launch_system_development_program")], "Wikipedia: at separation on Flight 20 (the return to the launch site of December 2015, a Full Thrust vehicle) the speed 'was close to 6000 km/h', 1.67 km/s. Later Block 5 flights are not published."),
			v("staging_flight_path_angle", (0.44, 0.70, 0.96), vec![Source::note("Estimate by this engine's authors: not published; 25 to 55 degrees")], "Climb angle at separation."),
			v("staging_downrange", (30_000.0, 45_000.0, 60_000.0), vec![Source::note("Forum estimate of 20 to 30 miles (Tesla Motors Club thread on CRS-10), unchecked")], "Distance from the pad at separation."),
		],
	}
	.with_launch_site(&LaunchSite {
		name: "Cape Canaveral Space Launch Complex 40, Florida",
		latitude_deg: 28.562,
		longitude_deg: -80.577,
		site_sources: vec![wiki("Cape_Canaveral_Space_Launch_Complex_40")],
		azimuth_deg: 90.0,
		azimuth_sources: vec![wiki("Launch_azimuth")],
		azimuth_note: "Due east (90 degrees from north) gives the most help from the Earth's spin and is the direction a published low-orbit payload is quoted for. Starlink flights to a 53 degree orbit head north-east instead, about 45 degrees (sin(azimuth) = cos(inclination) / cos(latitude)), and southern shells head south-east; the range allows a corridor, so this is a usual direction, not the only one.",
	})
	.with_target_tilt(
		28.562,
		wiki("Launch_azimuth"),
		"The lowest tilt a launch from this pad can reach; the return itself does not depend on it. It is here so that every instrument accepts this preset.",
	)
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
	.with_launch_site(&LaunchSite {
		name: "Kennedy Space Center Launch Complex 39A, Florida",
		latitude_deg: 28.608,
		longitude_deg: -80.604,
		site_sources: vec![wiki("Kennedy_Space_Center_Launch_Complex_39A")],
		azimuth_deg: 90.0,
		azimuth_sources: vec![
			Source::new(
				"NASA, Saturn V Launch Vehicle Flight Evaluation Report AS-506, Apollo 11 (launch from 39A along 90 degrees, then a roll to a flight azimuth of 72 to 108 degrees)",
				"https://archive.org/stream/nasa_techdoc_19900066485/19900066485_djvu.txt",
			),
			Source::new(
				"NASA SP-4029, Apollo 11 summary (rolled to a flight azimuth of 72.058 degrees)",
				"https://www.nasa.gov/wp-content/uploads/static/history/SP-4029/Apollo_11a_Summary.htm",
			),
		],
		azimuth_note: "The vehicle left the pad along 90 degrees and rolled onto a flight azimuth between 72 and 108 degrees, chosen by the time of day (Apollo 11 flew 72.058 degrees). 90 degrees, the middle of that range, is used here as the usual direction.",
	})
	.with_target_tilt(
		28.608,
		wiki("Launch_azimuth"),
		"The lowest tilt a launch from this pad can reach, matching the due-east launch direction used here. Apollo 11's parking orbit was tilted 32.521 degrees (NASA, SP-4029) because the flight azimuth was 72 degrees.",
	)
}

/// Starship with Super Heavy, Block 3 ("V3"), the version flown from May 2026.
pub fn starship_v3() -> VehiclePreset {
	let sh = || wiki("SpaceX_Super_Heavy");
	let ss = || wiki("SpaceX_Starship_(spacecraft)");
	let raptor = || wiki("SpaceX_Raptor");
	let f15 = || wiki("Starship_flight_15");
	let raptor_targets = || {
		Source::new(
			"SpaceX April 2024 presentation: 280 tf sea-level Raptor 3 and 306 tf RVac design targets",
			"https://cdn.arstechnica.net/wp-content/uploads/2024/04/raptor-1.jpg",
		)
	};
	let ship_plan = || {
		Source::new(
			"SpaceX April 2024 presentation: 2,700 tf initial thrust for a planned ship with three sea-level and six vacuum engines",
			"https://cdn.arstechnica.net/wp-content/uploads/2024/04/starship-3.jpg",
		)
	};
	let flight_engines = || {
		Source::new(
			"SpaceX June 2026 EU prospectus: the flown V3 upper stage has three sea-level and three vacuum Raptor engines",
			"https://content.spacex.com/cms-assets/FINAL_Documents%20and%20Updates/SpaceX%20-%20EU%20Prospectus%20%28Approved%20by%20Bafin%29%20-%20June%205%2C%202026.pdf",
		)
	};
	let nse = || {
		Source::new(
			"New Space Economy: detailed review of Starship V3 (16 Apr 2026)",
			"https://newspaceeconomy.ca/2026/04/16/detailed-review-of-starship-v3/",
		)
	};
	let est = |what: &str| Source::note(&format!("Estimate by this engine's authors: {what}"));
	let spacex_ship = || {
		Source::new(
			"SpaceX, Starship: ship thrust 1 614 tf (about 15.83 MN), as relayed by a search summary; the page itself showed no figures when opened in November 2026, so this is unverified at the source",
			"https://www.spacex.com/vehicles/starship",
		)
	};
	VehiclePreset {
		id: "starship_v3".to_owned(),
		name: "Starship with Super Heavy".to_owned(),
		version: "Block 3 (\"V3\"), flights 12 to 15, 2026".to_owned(),
		confidence: "Poorly documented. SpaceX publishes few figures and they change between versions; ranges are wide, and several are estimates, as the notes say.".to_owned(),
		values: vec![
			v("stage1_dry_mass", (250_000.0, 280_000.0, 340_000.0), vec![sh(), est("V3 booster dry mass is not published; 275 t is the V1/V2 figure, widened")], "Not published for V3."),
			v("stage1_prop_mass", (3_400_000.0, 3_650_000.0, 3_700_000.0), vec![sh(), nse()], "3 650 t on Wikipedia for Block 3; 3 400 t in a trade review. The high end is a small allowance."),
			v("stage1_thrust_vac", (85_800_000.0, 90_800_000.0, 96_100_000.0), vec![raptor(), raptor_targets(), nse(), est("sea-level thrust of 33 Raptor 3 engines (80.9 to 90.6 MN) scaled by vacuum/sea-level specific impulse 350/330")], "Derived. The sea-level figures per engine are SpaceX's May 2026 V3 specification (250 tf, 2 452 kN) as relayed by Wikipedia and unverified at the original source. The 280 tf April 2024 target is published. The modeled range spans both."),
			v("stage1_isp_sl", (327.0, 330.0, 335.0), vec![raptor()], "Wikipedia: 327 s to 330 s for V3."),
			v("stage1_isp_vac", (345.0, 350.0, 355.0), vec![raptor()], "Wikipedia: 350 s for V3."),
			v("stage2_dry_mass", (85_000.0, 100_000.0, 150_000.0), vec![ss(), est("Block 2 was about 85 t; V3 is not published")], "Not published for V3."),
			v("stage2_prop_mass", (1_500_000.0, 1_600_000.0, 1_700_000.0), vec![ss()], "1 500 t (Block 2) to 1 600 t (SpaceX figure relayed by press). The high end is a small allowance."),
			v("stage2_thrust_vac", (15_400_000.0, 15_890_000.0, 17_750_000.0), vec![raptor(), flight_engines(), raptor_targets(), ship_plan(), spacex_ship()], "Estimated vacuum thrust of the flown six-engine configuration. The May 2026 figures of 250 tf and 275 tf are unverified at the original per-engine source. Assuming 350/330 s to scale the sea-level engines to vacuum gives 15.89 MN. The documented April 2024 design targets of 280 and 306 tf give 17.74 MN by the same calculation. The separate 26.48 MN initial-thrust figure was for a nine-engine design in the April presentation. The indexed SpaceX vehicle page gives 1,614 tf (15.83 MN), without specifying the vacuum condition."),
			v("stage2_isp_sl", (327.0, 330.0, 335.0), vec![raptor()], "Not used: the ship ignites in near-vacuum."),
			v("stage2_isp_vac", (350.0, 365.0, 380.0), vec![raptor(), est("average of three sea-level Raptors (about 350 s) and three vacuum Raptors (about 380 s, recalled from public data, not re-checked)")], "Average for six engines."),
			v("vertical_rise_time", (4.0, 8.0, 12.0), vec![Source::note("Tuned by this engine so that the simulated flight reaches orbit; not a published figure")], "Seconds of straight-up climb in the steering plan."),
			v("final_climb_angle", (0.26, 0.44, 0.70), vec![Source::note("Tuned by this engine (about 15 to 40 degrees); not a published figure")], "Climb angle in radians when the first stage burns out."),
			v("payload_mass", (38_000.0, 44_000.0, 52_000.0), vec![f15()], "Flight 15 carried 26 Starlink V3 satellites, about 44 t, 'extrapolated from Flight 12' per Wikipedia: not measured."),
			v("diameter", (9.0, 9.0, 9.0), vec![sh()], "Both stages are 9 m wide."),
			v("drag_coefficient", (0.25, 0.35, 0.50), vec![Source::note("Modelling estimate for a blunt-nosed cylinder; not published")], "How much the air resists the rocket (the drag coefficient)."),
			v("propellant_at_staging", (300_000.0, 600_000.0, 900_000.0), vec![est("not published. Thirty-three engines at full thrust burn about 25 to 28 t/s (80.9 to 90.6 MN at sea level over g0 times 330 s), so a 139 s burn at full thrust would use about 3 470 to 3 890 t against the 3 650 t loaded: that alone says neither that propellant was left nor how much. The range rests on what a return needs: the boostback (about 36 s by roughly 13 engines) about 350 t and the landing burn about 100 t, so a booster that flew back, as Flight 15's did, kept at least about 450 t; the low end of 300 t is below that and stands for a booster that could not have returned")], "Propellant left in the booster when the ship separates. A weak estimate."),
			v("engine_thrust_sl", (2_452_000.0, 2_600_000.0, 2_746_000.0), vec![raptor(), raptor_targets(), nse()], "One Raptor 3 at sea level. The April 2024 slide gives 280 tf as a target. The flown engine's reported 250 tf remains unverified at the original source. This range is an estimate."),
			v("engine_min_throttle", (0.30, 0.40, 0.50), vec![est("lowest throttle setting is not published")], "Lowest thrust as a fraction of full thrust."),
			v("boostback_engines", (13.0, 13.0, 32.0), vec![f15(), est("13 is the number the engine's 36 s burn is consistent with; Flight 15 relit 32 of 33, so the range now reaches 32")], "Engines lit for the boostback burn. Wikipedia's Flight 15 timeline: \"32 of 33 engines re-lit\" in the boostback; the likely value stays at 13, the figure a 36 s burn fits, and a burn on many more engines would be shorter and harder, so the high end is a bound on what flew, not a typical value."),
			v("landing_engines_max", (13.0, 13.0, 13.0), vec![f15()], "Flight 15: 13 engines lit for the landing burn."),
			v("landing_thrust_to_weight", (1.6, 2.4, 4.0), vec![Source::note("Not published for Block 3. Taken from the fit to the earlier boosters (see super_heavy_block_1_2); an assumption that Block 3 lands as gently")], "The landing burn's thrust over the booster's weight."),
			v("descent_drag_area_factor", (2.0, 3.3, 5.0), vec![Source::note("Not published for Block 3. Taken from the fit to the earlier boosters (see super_heavy_block_1_2); an assumption that Block 3 falls the same way")], "How much more air the booster meets in the coast, falling tilted rather than end-on."),
			v("landing_engines_min", (1.0, 2.0, 3.0), vec![est("final hover engine count is not published")], "Engines still lit in the final hover."),
			v("catch_tolerance", (0.3, 1.0, 3.0), vec![est("arm geometry and catch tolerance are not published")], "How far off target the booster may be when the arms close, in metres."),
			v("position_error", (0.10, 0.25, 1.0), vec![est("achieved landing accuracy is not published; boosters were caught on flights 5, 7 and 8, so the guidance is at least good enough for the arms of that time; the likely value is chosen so that three times the miss is a quarter of the likely catch tolerance")], "Typical (one-sigma) miss of the guidance system at the catch, in metres."),
			v("catch_altitude", (60.0, 100.0, 140.0), vec![wiki("Starbase"), est("catch height is not published; the tower is about 146 m")], "Height above ground at which the arms catch the booster."),
		],
	}
	.with_launch_site(&LaunchSite {
		name: "Starbase, Boca Chica, Texas",
		latitude_deg: 25.997,
		longitude_deg: -97.157,
		site_sources: vec![wiki("Starbase")],
		azimuth_deg: 90.0,
		azimuth_sources: vec![
			Source::new(
				"FAA notice of intent to prepare a programmatic EIS, Federal Register, 14 October 2026: under SpaceX's proposed action, Starship-Super Heavy launch azimuths \"would range from 40 degrees to 115 degrees\" (a proposal under review, not an authorisation)",
				"https://www.govinfo.gov/content/pkg/FR-2026-10-14/html/2026-20963.htm",
			),
			wiki("Starship_flight_15"),
		],
		azimuth_note: "Flights head close to due east: Wikipedia's flight pages give orbital inclinations of about 26 to 27 degrees, near Starbase's own latitude (26.0 degrees), which means a direction near 90 degrees. An FAA notice of intent (October 2026) describes SpaceX's proposed operations, under environmental review and not yet authorised, with launch directions of 40 to 115 degrees; 90 degrees is used as the usual direction.",
	})
}

/// Super Heavy as flown on Starship flights 5, 7 and 8 (the boosters that were caught in 2024 and 2025).
///
/// Only the numbers `booster.return` needs. These are the earlier boosters with Raptor 2
/// engines; the Block 3 booster in [`starship_v3`] is a different vehicle with different engines.
pub fn super_heavy_block_1_2() -> VehiclePreset {
	let sh = || wiki("SpaceX_Super_Heavy");
	let raptor = || wiki("SpaceX_Raptor");
	let f5 = || wiki("Starship_flight_test_5");
	let f7 = || wiki("Starship_flight_test_7");
	let f8 = || wiki("Starship_flight_test_8");
	let f7_post = || {
		Source::new(
			"SpaceX on X, after Flight 7: peak altitude about 90 km, more than 60 km downrange, landing burn started within 40 m of the target (read from a search-result excerpt)",
			"https://x.com/SpaceX/status/1882925462218997805",
		)
	};
	let est = |what: &str| Source::note(&format!("Estimate by this engine's authors: {what}"));
	VehiclePreset {
		id: "super_heavy_block_1_2".to_owned(),
		name: "Super Heavy (flights 5, 7 and 8)".to_owned(),
		version: "Block 1 and 2 boosters with Raptor 2 engines: B12 on flight 5 (October 2024), B14 on flight 7 (January 2025), B15 on flight 8 (March 2025). Wikipedia's flight pages call B14 and B15 'Block 2'; its Super Heavy page groups Block 1 and 2 together".to_owned(),
		confidence: "Poorly documented. Dry mass, engine figures and the burn times are published; the propellant left at separation, the staging speed and angle and the throttle floor are not, so those ranges are wide and say where they are estimates.".to_owned(),
		values: vec![
			v("stage1_dry_mass", (230_000.0, 275_000.0, 310_000.0), vec![sh(), est("SpaceX does not publish the dry mass; 275 t is Wikipedia's figure, widened")], "275 t on Wikipedia for Block 1 and 2."),
			v("stage1_prop_mass", (3_300_000.0, 3_400_000.0, 3_500_000.0), vec![sh()], "3 400 t on Wikipedia for Block 1 and 2."),
			v("stage1_isp_sl", (325.0, 327.0, 335.0), vec![sh(), raptor()], "Wikipedia gives 327 s at sea level on the Super Heavy page, but its Raptor page gives 347 s for Raptor 2 at sea level; the range runs a little above the lower figure and does not reach the higher one."),
			v("stage1_isp_vac", (345.0, 347.0, 355.0), vec![sh()], "Wikipedia: 347 s in vacuum."),
			v("engine_thrust_sl", (2_200_000.0, 2_256_000.0, 2_300_000.0), vec![raptor(), sh()], "Raptor 2 at sea level: 2 256 kN on the Raptor page; 73.5 MN for 33 engines (2 227 kN each) on the Super Heavy page."),
			v("engine_min_throttle", (0.30, 0.40, 0.50), vec![est("the lowest throttle setting of Raptor 2 is not published (Wikipedia's Raptor page gives none)")], "Lowest thrust as a fraction of full thrust."),
			v("diameter", (9.0, 9.0, 9.0), vec![sh()], "Both stages are 9 m wide."),
			v("boostback_engines", (9.0, 10.0, 13.0), vec![f7(), f8()], "Wikipedia's flight 7 and 8 timelines: the boostback burn is planned with 10 engines ('9 out of 10 engines reignited', '8 out of 10'). Its flight 7 text also says 12 of 13 center engines lit, which conflicts."),
			v("landing_engines_max", (13.0, 13.0, 13.0), vec![f5(), f7(), f8()], "The landing burn lights 13 engines on flights 5, 7 and 8 (12 of 13 on flight 8)."),
			v("landing_engines_min", (2.0, 3.0, 3.0), vec![sh(), est("the final engine count on Block 1 and 2 is not stated; the Super Heavy page describes the Block 3 sequence as 13, then 5, then 3")], "Engines still lit in the final hover."),
			v("entry_burn_engines", (0.0, 0.0, 0.0), vec![f5(), f7()], "No entry burn: Wikipedia's timelines for flights 5 and 7 go from the boostback to the landing burn with none between."),
			v("entry_burn_time", (0.0, 0.0, 0.0), vec![f5(), f7()], "No entry burn."),
			v("hover_time", (0.0, 2.0, 6.0), vec![est("how long the booster is nearly still at the catch is not published")], "Time held nearly still while the arms close."),
			v("landing_thrust_to_weight", (1.6, 2.4, 4.0), vec![est("how hard the landing burn pushes is not published; the likely value is fitted so that the landing burn lasts the 24 s that Wikipedia's timelines give for flights 5 and 7"), f5(), f7()], "The landing burn's thrust over the booster's weight."),
			v("descent_drag_area_factor", (2.0, 3.3, 5.0), vec![Source::note("Not published. Fitted by this engine's authors to the coast time of flights 5 and 7 (about 170 s from the end of the boostback to the landing burn, from Wikipedia's timelines) and to the booster being near the speed of sound at ignition; see the calibration tests"), f5(), f7()], "How much more air the booster meets in the coast, falling tilted rather than end-on."),
			v("propellant_at_staging", (300_000.0, 450_000.0, 650_000.0), vec![est("not published. Two derivations disagree: 150 s of flight at the average burn rate implied by a 166 s burn of 3 400 t leaves about 325 t; ten engines at full thrust for the 56 s boostback of flight 5 use about 390 t, which needs more. The range covers both"), sh(), f5()], "Propellant left in the booster at separation."),
			v("staging_altitude", (62_000.0, 69_000.0, 75_000.0), vec![f5(), Source::new("Cité de l'espace: Starship flight 2 staged at 71 km", "https://en.cite-espace.com/space-news/starship-progress-for-the-second-test-flight/")], "Wikipedia: flight 5 delivered the ship to 69 km; flight 2 staged at 71 km."),
			v("staging_speed", (1_400.0, 1_560.0, 1_700.0), vec![Source::new("Cité de l'espace: Starship flight 2 staged at 5 620 km/h", "https://en.cite-espace.com/space-news/starship-progress-for-the-second-test-flight/")], "5 620 km/h (1.56 km/s) on flight 2, an earlier Block 1 booster; speeds for flights 5, 7 and 8 were not found."),
			v("staging_flight_path_angle", (0.26, 0.44, 0.61), vec![est("not published; 15 to 35 degrees, chosen so that the return reaches about the peak height SpaceX gave for flight 7")], "Climb angle at separation."),
			v("staging_downrange", (40_000.0, 50_000.0, 62_000.0), vec![f7_post(), est("SpaceX gave more than 60 km as the farthest point downrange; separation is before that, and the booster is still travelling away during the boostback start")], "Distance from the pad at separation."),
			v("catch_altitude", (60.0, 100.0, 140.0), vec![wiki("Starbase"), est("catch height is not published")], "Height at which the arms catch the booster."),
			v("catch_tolerance", (0.3, 1.0, 3.0), vec![est("arm geometry and catch tolerance are not published")], "How far off target the booster may be when the arms close, in metres."),
			v("position_error", (0.10, 0.25, 1.0), vec![f7_post(), est("SpaceX said the landing burn lit within 40 m of the preflight target; the final miss at the arms is not published")], "Typical (one-sigma) miss of the guidance system at the catch, in metres."),
		],
	}
	.with_launch_site(&LaunchSite {
		name: "Starbase, Boca Chica, Texas",
		latitude_deg: 25.997,
		longitude_deg: -97.157,
		site_sources: vec![wiki("Starbase")],
		azimuth_deg: 90.0,
		azimuth_sources: vec![
			Source::new(
				"FAA notice of intent to prepare a programmatic EIS, Federal Register, 14 October 2026: under SpaceX's proposed action, Starship-Super Heavy launch azimuths \"would range from 40 degrees to 115 degrees\" (a proposal under review, not an authorisation)",
				"https://www.govinfo.gov/content/pkg/FR-2026-10-14/html/2026-20963.htm",
			),
			wiki("Starship_flight_15"),
		],
		azimuth_note: "Flights head close to due east: Wikipedia's flight pages give orbital inclinations of about 26 to 27 degrees, near Starbase's own latitude (26.0 degrees), which means a direction near 90 degrees. An FAA notice of intent (October 2026) describes SpaceX's proposed operations, under environmental review and not yet authorised, with launch directions of 40 to 115 degrees; 90 degrees is used as the usual direction.",
	})
}

/// How the strap-on boosters of a vehicle are folded into the serial stages the instruments
/// know, so that a reader can check the arithmetic against the sources.
const LUMPING_NOTE: &str = "Strap-on boosters burn at the same time as the core stage, but the instruments fly stages one after another. So stage 1 here is the boosters plus the part of the core stage's propellant burned while they are lit (core flow = published thrust / (g0 x published specific impulse), times the boosters' burn time), and stage 2 is the rest of the core stage. Average thrust is taken from the published propellant, specific impulse and burn time, so the burn time comes out as published.";

/// Soyuz-2.1a from Baikonur: four strap-on boosters, the core stage and the third stage.
pub fn soyuz_2_1a() -> VehiclePreset {
	let soyuz = || wiki("Soyuz-2");
	let site = || wiki("Baikonur_Cosmodrome");
	let lump = || Source::note(LUMPING_NOTE);
	VehiclePreset {
		id: "soyuz_2_1a".to_owned(),
		name: "Soyuz-2.1a".to_owned(),
		version: "Soyuz-2.1a (the 2.1b upgrade, with a better third-stage engine, is not used)".to_owned(),
		confidence: "Well documented: Wikipedia lists every stage's masses, thrust and specific impulse. Its own figures do not quite add up (the listed propellant is a little less than gross minus empty mass), so ranges are kept wide enough to cover both.".to_owned(),
		values: vec![
			v("stage1_dry_mass", (14_800.0, 15_136.0, 15_500.0), vec![soyuz(), lump()], "Four boosters at 3 784 kg empty each."),
			v("stage1_prop_mass", (190_000.0, 193_990.0, 198_000.0), vec![soyuz(), lump()], "Four boosters at 39 160 kg of propellant (27 900 kg oxygen, 11 260 kg kerosene) plus 37.3 t of the core stage's propellant burned in the boosters' 118 s. Gross minus empty mass would give 1.5 t more per booster."),
			v("stage1_thrust_vac", (5_000_000.0, 5_075_400.0, 5_150_000.0), vec![soyuz(), lump()], "Four boosters at 1 021.3 kN in vacuum plus the core stage at 990.2 kN."),
			v("stage1_isp_sl", (255.0, 260.6, 263.0), vec![soyuz(), lump()], "Flow-weighted from 262 s (boosters) and 255 s (core stage) at sea level."),
			v("stage1_isp_vac", (317.0, 319.0, 320.0), vec![soyuz(), lump()], "Boosters and core stage are both 319 s in vacuum."),
			v("stage2_dry_mass", (6_400.0, 6_545.0, 6_700.0), vec![soyuz()], "The core stage, 6 545 kg empty."),
			v("stage2_prop_mass", (51_000.0, 52_750.0, 54_500.0), vec![soyuz(), lump()], "The core stage's 90.1 t of propellant minus the 37.3 t burned with the boosters."),
			v("stage2_thrust_vac", (975_000.0, 990_200.0, 1_005_000.0), vec![soyuz()], "The core stage's RD-108A in vacuum."),
			v("stage2_isp_sl", (254.0, 255.0, 256.0), vec![soyuz()], "Not used: the core stage has already left the thick air."),
			v("stage2_isp_vac", (317.0, 319.0, 320.0), vec![soyuz()], "RD-108A in vacuum."),
			v("stage3_dry_mass", (2_300.0, 2_355.0, 2_450.0), vec![soyuz()], "Third stage (Blok I), 2 355 kg empty."),
			v("stage3_prop_mass", (24_800.0, 25_400.0, 26_000.0), vec![soyuz()], "17 800 kg oxygen plus 7 600 kg kerosene; gross 27 755 kg minus empty 2 355 kg gives the same."),
			v("stage3_thrust_vac", (290_000.0, 298_030.0, 305_000.0), vec![soyuz()], "RD-0110."),
			v("stage3_isp_sl", (320.0, 325.0, 330.0), vec![soyuz()], "Not used: the third stage fires in vacuum."),
			v("stage3_isp_vac", (320.0, 325.0, 330.0), vec![soyuz()], "Wikipedia gives 325 s in the table; the 2.1b upgrade text gives 326 s before its change."),
			v("payload_mass", (7_000.0, 7_430.0, 7_460.0), vec![soyuz()], "7 430 kg to a 240 km, 51.6 degree orbit from Baikonur (Soyuz-2.1a); the fairing is counted as part of this by the instruments, so the published figure is cautious."),
			v("diameter", (3.0, 4.5, 6.5), vec![Source::note("Estimate by this engine's authors: the core stage is about 3 m wide and the four boosters add to the front the air meets; not published as one figure")], "Width that gives the area the air pushes against."),
			v("drag_coefficient", (0.25, 0.35, 0.50), vec![Source::note("Modelling estimate; not published")], "How much the air resists the rocket."),
			v("vertical_rise_time", (4.0, 8.0, 14.0), vec![Source::note("Starting value of the steering search; not a published figure")], "Starting value of the steering search."),
			v("final_climb_angle", (0.26, 0.44, 0.70), vec![Source::note("Starting value of the steering search; not a published figure")], "Starting value of the steering search."),
			v("staging_delay", (0.0, 0.0, 2.0), vec![Source::note("The boosters fall away while the core stage keeps burning, so there is no gap there; a second or two at the third stage")], "Gap between stages."),
			v("launch_latitude", (rad(45.92), rad(45.92), rad(45.92)), vec![site()], "Baikonur, Gagarin's Start (45.920 N), as given on Wikipedia."),
			v("launch_longitude", (rad(63.342), rad(63.342), rad(63.342)), vec![site()], "Baikonur, Gagarin's Start (63.342 E)."),
			v("launch_azimuth", (rad(63.2), rad(63.2), rad(63.2)), vec![wiki("Launch_azimuth")], "Compass direction for a 51.6 degree orbit from 45.92 degrees north: sin(azimuth) = cos(51.6 deg) / cos(45.92 deg)."),
			v("target_inclination", (rad(51.6), rad(51.6), rad(51.6)), vec![soyuz()], "The orbit the published payload is quoted for."),
			v("target_perigee_altitude", (240_000.0, 240_000.0, 240_000.0), vec![soyuz()], "A 240 km circular orbit."),
			v("target_apogee_altitude", (240_000.0, 240_000.0, 240_000.0), vec![soyuz()], "A 240 km circular orbit."),
		],
	}
}

/// Ariane 5 ECA from Kourou: two solid boosters, the cryogenic core stage and the ESC-A upper stage.
pub fn ariane_5_eca() -> VehiclePreset {
	let a5 = || wiki("Ariane_5");
	let site = || wiki("Guiana_Space_Centre");
	let lump = || Source::note(LUMPING_NOTE);
	let eap = || {
		Source::new(
			"Astronautix, Ariane 5-0 P241 (250 s sea level, 275 s vacuum, 130 s; figures read from a search summary)",
			"https://www.astronautix.com/a/ariane5-0p241.html",
		)
	};
	let esa = || {
		Source::new(
			"ESA, Ariane 5 boosters (EAP): about 238 t of propellant each (read from a search summary)",
			"https://www.esa.int/Enabling_Support/Space_Transportation/Ariane/Ariane_5_boosters_EAP",
		)
	};
	VehiclePreset {
		id: "ariane_5_eca".to_owned(),
		name: "Ariane 5 ECA".to_owned(),
		version: "Ariane 5 ECA (the version for geostationary transfer orbits)".to_owned(),
		confidence: "Moderately documented: Wikipedia's infobox and body text disagree on several masses, and the boosters' specific impulse comes from a secondary source read through a search summary. Ranges cover the disagreements.".to_owned(),
		values: vec![
			v("stage1_dry_mass", (64_000.0, 66_000.0, 68_000.0), vec![a5(), lump()], "Two boosters at 33 000 kg empty each."),
			v("stage1_prop_mass", (515_000.0, 525_900.0, 535_000.0), vec![a5(), eap(), esa(), lump()], "Two boosters at 240 t of propellant (gross 273 t minus empty 33 t; ESA says about 238 t) plus 45.9 t of the core stage's propellant burned in the boosters' 140 s."),
			v("stage1_thrust_vac", (10_300_000.0, 10_636_000.0, 11_000_000.0), vec![a5(), eap(), lump()], "Average booster thrust from propellant x 275 s x g0 / 140 s (4.62 MN each), plus the core stage's Vulcain 2 at 1 390 kN in vacuum. Wikipedia's 7 080 kN is the booster's peak, not its average."),
			v("stage1_isp_sl", (250.0, 254.2, 258.0), vec![a5(), eap(), lump()], "Flow-weighted from 250 s (boosters) and 310 s (core stage) at sea level."),
			v("stage1_isp_vac", (285.0, 288.7, 292.0), vec![a5(), eap(), lump()], "Flow-weighted from 275 s (boosters) and 432 s (core stage) in vacuum."),
			v("stage2_dry_mass", (14_500.0, 14_700.0, 15_000.0), vec![a5()], "The core stage, 14 700 kg empty (ECA)."),
			v("stage2_prop_mass", (124_000.0, 127_000.0, 129_500.0), vec![a5(), lump()], "The core stage's 170 t of propellant (infobox) to 175 t (body text) minus 45.9 t burned with the boosters."),
			v("stage2_thrust_vac", (1_350_000.0, 1_390_000.0, 1_420_000.0), vec![a5()], "Vulcain 2 in vacuum."),
			v("stage2_isp_sl", (305.0, 310.0, 315.0), vec![a5()], "Not used: the core stage has already left the thick air."),
			v("stage2_isp_vac", (428.0, 432.0, 436.0), vec![a5()], "Vulcain 2 in vacuum."),
			v("stage3_dry_mass", (4_400.0, 4_540.0, 4_700.0), vec![a5()], "ESC-A upper stage, 4 540 kg empty."),
			v("stage3_prop_mass", (14_700.0, 14_900.0, 15_000.0), vec![a5()], "14 900 kg in the variant table; 14.7 t in the body text."),
			v("stage3_thrust_vac", (65_000.0, 67_000.0, 69_000.0), vec![a5()], "HM7B, 67 kN in the infobox; the body text says 65 kN."),
			v("stage3_isp_sl", (440.0, 446.0, 450.0), vec![a5()], "Not used: the upper stage fires in vacuum."),
			v("stage3_isp_vac", (440.0, 446.0, 450.0), vec![a5()], "ESC-A, 446 s."),
			v("payload_mass", (9_600.0, 10_865.0, 11_115.0), vec![a5()], "To a geostationary transfer orbit: 10 865 kg in the infobox, 9 600 kg for the first ECA launches and 11 115 kg for the last in the body text."),
			v("diameter", (5.4, 6.5, 8.0), vec![a5(), Source::note("Estimate by this engine's authors: the 5.4 m core stage plus the two boosters beside it")], "Width that gives the area the air pushes against."),
			v("drag_coefficient", (0.25, 0.35, 0.50), vec![Source::note("Modelling estimate; not published")], "How much the air resists the rocket."),
			v("staging_delay", (0.0, 1.0, 3.0), vec![Source::note("The boosters fall away while the core stage keeps burning; a second or two at the upper stage")], "Gap between stages."),
			v("launch_latitude", (rad(5.239), rad(5.239), rad(5.239)), vec![site()], "ELA-3 at Kourou (5.239 N), as given on Wikipedia."),
			v("launch_longitude", (rad(-52.768), rad(-52.768), rad(-52.768)), vec![site()], "ELA-3 at Kourou (52.768 W)."),
			v("target_inclination", (rad(5.239), rad(6.0), rad(7.0)), vec![Source::note("Estimate by this engine's authors: a transfer orbit tilted about 6 degrees from Kourou; the Wikipedia page gives no value")], "Tilt of the transfer orbit; it cannot be less than the latitude of the pad."),
			v("target_perigee_altitude", (200_000.0, 250_000.0, 300_000.0), vec![Source::note("Estimate by this engine's authors: a typical transfer-orbit low point; the Wikipedia page gives no value")], "Lowest height of the transfer orbit."),
			v("target_apogee_altitude", (35_786_000.0, 35_786_000.0, 35_786_000.0), vec![wiki("Geostationary_orbit")], "A transfer orbit reaches the height of the geostationary orbit, 35 786 km."),
		],
	}
	.with_launch_site(&LaunchSite {
		name: "ELA-3, Guiana Space Centre, Kourou",
		latitude_deg: 5.239,
		longitude_deg: -52.768,
		site_sources: vec![wiki("Guiana_Space_Centre")],
		azimuth_deg: 87.1,
		azimuth_sources: vec![wiki("Launch_azimuth")],
		azimuth_note: "Worked out, not published: sin(azimuth) = cos(inclination) / cos(latitude) for the preset's estimated 6 degree transfer orbit from 5.239 degrees north, which is 87.1 degrees, just north of due east.",
	})
}

/// The Space Shuttle: two solid boosters, the external tank feeding three main engines, and the orbiter as payload.
pub fn space_shuttle() -> VehiclePreset {
	let srb = || wiki("Space_Shuttle_Solid_Rocket_Booster");
	let tank = || wiki("Space_Shuttle_external_tank");
	let rs25 = || wiki("RS-25");
	let orbiter = || wiki("Space_Shuttle_orbiter");
	let shuttle = || wiki("Space_Shuttle");
	let lump = || Source::note(LUMPING_NOTE);
	VehiclePreset {
		id: "space_shuttle".to_owned(),
		name: "Space Shuttle".to_owned(),
		version: "Super Lightweight Tank, main engines at 104.5% of rated power".to_owned(),
		confidence: "Well documented. The orbiter and its cargo are treated as one payload, and the orbiter's own fuel for the last part of the climb is not modelled, so the totals are cautious.".to_owned(),
		values: vec![
			v("stage1_dry_mass", (180_000.0, 182_000.0, 186_000.0), vec![srb(), lump()], "Two boosters at about 91 t empty each."),
			v("stage1_prop_mass", (1_170_000.0, 1_180_600.0, 1_195_000.0), vec![srb(), tank(), rs25(), lump()], "Two boosters at about 500 t of propellant each plus 180.6 t of the tank's propellant burned by three main engines during the boosters' 123 s."),
			v("stage1_thrust_vac", (27_000_000.0, 27_877_000.0, 29_000_000.0), vec![srb(), rs25(), lump()], "Average booster thrust from propellant x 268 s x g0 / 123 s (10.68 MN each) plus three main engines at 2 170 kN in vacuum (104.5% power). The 12 MN on Wikipedia is the liftoff peak at sea level."),
			v("stage1_isp_sl", (255.0, 260.7, 265.0), vec![srb(), rs25(), lump()], "Flow-weighted from 242 s (boosters) and 366 s (main engines) at sea level."),
			v("stage1_isp_vac", (290.0, 296.2, 300.0), vec![srb(), rs25(), lump()], "Flow-weighted from 268 s (boosters) and 452 s (main engines) in vacuum."),
			v("stage2_dry_mass", (26_000.0, 26_500.0, 27_500.0), vec![tank()], "The Super Lightweight Tank, 26 500 kg empty."),
			v("stage2_prop_mass", (550_000.0, 555_000.0, 560_000.0), vec![tank(), rs25(), lump()], "The tank's 629.3 t of oxygen and 106.3 t of hydrogen minus the 180.6 t burned with the boosters."),
			v("stage2_thrust_vac", (6_270_000.0, 6_510_000.0, 6_600_000.0), vec![rs25()], "Three main engines at 2 170 kN each in vacuum at 104.5% power (2 090 kN at 100%)."),
			v("stage2_isp_sl", (360.0, 366.0, 370.0), vec![rs25()], "Not used: the tank is already above the thick air."),
			v("stage2_isp_vac", (448.0, 452.0, 456.0), vec![rs25()], "Main engines in vacuum."),
			v("payload_mass", (102_310.0, 102_310.0, 105_500.0), vec![orbiter(), shuttle()], "The orbiter's 78 000 kg empty mass plus 24 310 kg of cargo to low Earth orbit (orbiter page); the infobox on the Shuttle page says 27 500 kg at 204 km, which is the top of the range."),
			v("diameter", (8.4, 10.0, 12.0), vec![Source::note("Estimate by this engine's authors: the tank is about 8.4 m wide and the two boosters and the orbiter add to the front the air meets; not published as one figure")], "Width that gives the area the air pushes against."),
			v("drag_coefficient", (0.30, 0.45, 0.65), vec![Source::note("Modelling estimate for a blunt stack with a winged orbiter; not published")], "How much the air resists the rocket."),
			v("staging_delay", (0.0, 0.0, 1.0), vec![Source::note("The boosters fall away while the tank keeps feeding the main engines, so there is no gap")], "Gap between stages."),
			v("launch_latitude", (rad(28.608), rad(28.608), rad(28.608)), vec![wiki("Kennedy_Space_Center_Launch_Complex_39A")], "Launch Complex 39A, 28.608 N."),
			v("launch_longitude", (rad(-80.604), rad(-80.604), rad(-80.604)), vec![wiki("Kennedy_Space_Center_Launch_Complex_39A")], "Launch Complex 39A, 80.604 W."),
			v("target_inclination", (rad(28.608), rad(28.608), rad(28.608)), vec![shuttle()], "Wikipedia gives the 204 km payload figure for low Earth orbit without an inclination; the lowest tilt that can be reached from the pad is used."),
			v("target_perigee_altitude", (204_000.0, 204_000.0, 204_000.0), vec![shuttle()], "The orbit the 27 500 kg payload is quoted for, 204 km."),
			v("target_apogee_altitude", (204_000.0, 204_000.0, 204_000.0), vec![shuttle()], "A circular orbit at 204 km."),
		],
	}
	.with_launch_site(&LaunchSite {
		name: "Kennedy Space Center Launch Complex 39A, Florida",
		latitude_deg: 28.608,
		longitude_deg: -80.604,
		site_sources: vec![wiki("Kennedy_Space_Center_Launch_Complex_39A")],
		azimuth_deg: 90.0,
		azimuth_sources: vec![wiki("Launch_azimuth")],
		azimuth_note: "Due east, because the preset's target orbit is tilted by exactly the latitude of the pad (sin(azimuth) = cos(inclination) / cos(latitude) = 1). Flights to the 51.6 degree station orbit headed about 45 degrees (north-east).",
	})
}
