//! `reentry.heating`: a body comes back into the atmosphere from a given speed and angle.
//! How hard does it slow down, how hot does its nose get, and how much heat does it soak up,
//! against what known heat shields have survived?
//!
//! # Model
//!
//! * **Path.** A point mass in one vertical plane over a round Earth, flown with the planar
//!   entry equations (Vinh, Busemann & Culp, *Hypersonic and Planetary Entry Flight Mechanics*, 1980;
//!   Wikipedia, "Planar reentry equations"):
//!   `dv/dt = −D/m − g·sin γ`, `γ̇ = L/(m·v) + (v/r − g/v)·cos γ`, `ḣ = v·sin γ`,
//!   with drag `D = ½·ρ·v²·Cd·A` in the 1976 U.S. Standard Atmosphere ([`crate::atmosphere`]).
//!   Lift, when the body has any, is `L = (L/D)·D` pointing up while the path is still descending
//!   and none once it climbs (no bank control, so no skip-outs are flown).
//! * **Deceleration.** The load the body feels is the aerodynamic force over its weight at
//!   standard gravity, `√(D² + L²) / (m·g0)`.
//! * **Heating.** The convective heating rate at the nose is the Sutton–Graves relation
//!   `q = k·√(ρ/Rn)·v³` with `k = 1.7415×10⁻⁴ kg^½/m` for air (Sutton & Graves, NASA TR R-376, 1971),
//!   integrated over time for the total heat load per square metre.
//! * **Shield.** A re-radiating skin (a ceramic tile, carbon–carbon) survives while the heat it
//!   can shed by glowing, `ε·σ·T⁴` at its temperature limit, exceeds the heating; an ablator
//!   survives while the heating stays under the peak it was designed for. Both limits are published
//!   (see [`SHIELDS`]).
//!
//! The Sutton–Graves relation is good to about a quarter: the pre-flight prediction for the
//! Stardust capsule was 1 200 W/cm² against 942 W/cm² computed afterwards. The heating margin
//! therefore carries a best case that takes that quarter off, so *Breaks* means the shield fails
//! even if the heating is a quarter lower than the relation says.

use crate::atmosphere::at_altitude;
use crate::error::Result;
use crate::finding::Fact;
use crate::finding::Finding;
use crate::finding::FindingBuilder;
use crate::finding::Margin;
use crate::finding::Verdict;
use crate::geo::GeoPoint;
use crate::geo::GeometryRole;
use crate::geo::Path;
use crate::geo::destination;
use crate::geo::marker;
use crate::geo::thin;
use crate::input::InputSpec;
use crate::input::Resolved;
use crate::input::Source;
use crate::instrument::Formula;
use crate::instrument::InstrumentId;
use crate::instrument::InstrumentSpec;
use crate::instruments::place_inputs;
use crate::instruments::wikipedia;
use crate::math::G0;
use crate::math::MU_EARTH;
use crate::math::PI;
use crate::math::R_EARTH;
use crate::math::cos;
use crate::math::rad;
use crate::math::rk4;
use crate::math::sin;
use crate::math::sqrt;
use crate::unit::Unit;

/// The Sutton–Graves constant for air, kg^½/m.
pub const SUTTON_GRAVES_K: f64 = 1.7415e-4;
/// How far the Sutton–Graves relation may overstate the real heating, as a share of itself.
pub const HEATING_MODEL_ERROR: f64 = 0.25;
/// The Stefan–Boltzmann constant, W/(m²·K⁴).
pub const STEFAN_BOLTZMANN: f64 = 5.670_374e-8;
/// Below this speed the heating of a body is negligible and the flight is no longer followed, m/s.
const SLOW_ENOUGH: f64 = 600.0;
/// Longest entry followed, s.
const MAX_TIME: f64 = 4_000.0;

/// How a heat shield copes with heat.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Limit {
	/// A skin that sheds heat by glowing; it survives up to this temperature, K.
	Temperature(f64),
	/// A shield that burns away; it was designed for this peak heating rate, W/m².
	Flux(f64),
}

/// A kind of heat shield and what is published about it.
#[derive(Debug, Clone, Copy)]
pub struct Shield {
	/// The code used for the `shield` input.
	pub code: u8,
	/// Plain name.
	pub name: &'static str,
	/// What it can take.
	pub limit: Limit,
	/// Where the figure comes from.
	pub source: &'static str,
	/// Link.
	pub url: &'static str,
}

/// The heat shields the instrument knows, lightest first.
pub const SHIELDS: [Shield; 6] = [
	Shield {
		code: 1,
		name: "a bare aluminium skin",
		limit: Limit::Temperature(933.0),
		source: "Aluminium melts at 660 °C (933 K); a skin is taken to fail there. In practice it weakens far sooner, so this is generous",
		url: "https://en.wikipedia.org/wiki/Aluminium",
	},
	Shield {
		code: 2,
		name: "ceramic tiles like the Space Shuttle's black tiles",
		limit: Limit::Temperature(1_533.0),
		source: "Space Shuttle high-temperature tiles protect against temperatures up to 1 260 °C",
		url: "https://en.wikipedia.org/wiki/Space_Shuttle_thermal_protection_system",
	},
	Shield {
		code: 3,
		name: "carbon–carbon like the Space Shuttle's nose cap and wing edges",
		limit: Limit::Temperature(1_923.0),
		source: "Space Shuttle reinforced carbon–carbon is rated to 1 510 °C, and the nose cap and wing edges saw the 1 650 °C of reentry and survived; the higher figure is used",
		url: "https://en.wikipedia.org/wiki/Space_Shuttle_thermal_protection_system",
	},
	Shield {
		code: 4,
		name: "a light ablator like the one on the Mars Science Laboratory",
		limit: Limit::Flux(2.34e6),
		source: "The Mars Science Laboratory aeroshell was designed to withstand a peak heat flux of 234 W/cm²",
		url: "https://en.wikipedia.org/wiki/Atmospheric_entry",
	},
	Shield {
		code: 5,
		name: "a heavy ablator like the one on the Stardust capsule",
		limit: Limit::Flux(1.2e7),
		source: "The Stardust capsule heat shield was sized to withstand a nominal peak heating rate of 1.2 kW/cm²",
		url: "https://en.wikipedia.org/wiki/Atmospheric_entry",
	},
	Shield {
		code: 6,
		name: "silica tiles like Starship's hexagonal black tiles",
		limit: Limit::Temperature(1_673.15),
		source: "Wikipedia's Starship spacecraft page (read November 2026): a heat shield of eighteen thousand hexagonal silica tiles \"that can withstand temperatures of 1,400 °C (2,600 °F)\"; SpaceX's own rating was not read",
		url: "https://en.wikipedia.org/wiki/SpaceX_Starship_(spacecraft)",
	},
];

/// The shield with this code, rounded to the nearest.
pub fn shield(code: f64) -> Shield {
	let c = code.round().clamp(1.0, 6.0) as u8;
	SHIELDS[usize::from(c) - 1]
}

pub(crate) fn spec() -> InstrumentSpec {
	let example = || {
		Source::note(
			"Example values for a mid-sized crew capsule; replace them with the body in question",
		)
	};
	let mut inputs = vec![
		InputSpec::setting("entry_speed", "Speed when it meets the air", Unit::MetrePerSecond, (100.0, 3.0e4), 7_800.0)
			.help("How fast the body is moving, against the stars, at the top of the atmosphere. About 7.8 km/s coming back from low orbit, 11 km/s from the Moon.")
			.source(Source::new("NASA, entry interface and speeds (about 7.85 km/s from orbit; 11 km/s from the Moon)", "https://en.wikipedia.org/wiki/Atmospheric_entry")),
		InputSpec::setting("entry_angle", "Angle of descent", Unit::Radian, (0.001, core::f64::consts::FRAC_PI_2), rad(2.0))
			.help("How steeply it comes in, measured below the horizon at the top of the atmosphere: 1° is a shallow graze, 90° straight down. Too shallow and a body skips back out; too steep and it is crushed and cooked."),
		InputSpec::setting("entry_altitude", "Height where the entry starts", Unit::Metre, (60_000.0, 4.0e5), 122_000.0)
			.help("The height of the top of the atmosphere used to start the flight. NASA's entry interface for Earth is 122 km (400 000 ft).")
			.source(Source::new("Entry interface at 122 km (400 000 ft)", "https://www.faa.gov/sites/faa.gov/files/about/office_org/headquarters_offices/avs/III.4.1.7_Returning_from_Space.pdf")),
		InputSpec::quantity("mass", "Mass of the body", Unit::Kilogram, (0.01, 1.0e6), (2_500.0, 3_000.0, 3_500.0))
			.help("How heavy the body is when it enters.")
			.source(example()),
		InputSpec::quantity("diameter", "Width of its blunt end", Unit::Metre, (0.01, 60.0), (2.2, 2.4, 2.6))
			.help("The width of the end that meets the air first (a capsule's heat-shield face). It sets the area the air pushes against.")
			.source(example()),
		InputSpec::quantity("drag_coefficient", "How much the air resists it", Unit::Ratio, (0.1, 3.0), (1.2, 1.4, 1.6))
			.help("The drag coefficient at hypersonic speed. A blunt capsule is about 1.3 to 1.6; a slim dart far less.")
			.source(Source::note("Modelling estimate for a blunt capsule; not published for most bodies")),
		InputSpec::quantity("nose_radius", "How rounded the nose is", Unit::Metre, (0.001, 60.0), (1.8, 2.2, 2.6))
			.help("The radius of curvature of the point that takes the most heating. A big, gentle curve spreads the heat; a small one concentrates it (heating rises as the radius falls).")
			.source(example()),
		InputSpec::quantity("lift_to_drag", "Lift compared with drag", Unit::Ratio, (0.0, 3.0), (0.0, 0.0, 0.0))
			.help("How much sideways push the body gets from the air compared with drag. Zero for a plain ballistic body; a tilted capsule can have 0.3, the Space Shuttle about 1. The push is used to hold the path up while it is still descending.")
			.source(Source::note("Zero is a ballistic body")),
		InputSpec::setting("shield", "Kind of heat shield", Unit::Count, (1.0, 6.0), 5.0)
			.help("1 a bare aluminium skin, 2 Space Shuttle-type ceramic tiles, 3 carbon–carbon, 4 a light ablator (Mars Science Laboratory), 5 a heavy ablator (Stardust), 6 Starship-type silica tiles."),
		InputSpec::quantity("emissivity", "How well the surface glows off heat", Unit::Ratio, (0.3, 1.0), (0.8, 0.85, 0.9))
			.help("A surface sheds heat as light in proportion to this number (1 is a perfect glow). Only used for the skins that shed heat by glowing: bare metal, tiles and carbon–carbon.")
			.source(Source::note("Engine's own estimate: coated ceramics and carbon–carbon glow at about 0.8 to 0.9")),
		InputSpec::setting("deceleration_limit", "Most slowing the occupants or contents can take", Unit::GForce, (9.80665, 9.80665e3), 98.0665)
			.help("The strongest slowing, in multiples of gravity, that the people or instruments aboard can take. 10 g is the upper limit for crewed return from low orbit or the Moon.")
			.source(Source::new("The upper limit for crewed return to Earth from low Earth orbit or the Moon is 10 g", "https://en.wikipedia.org/wiki/Atmospheric_entry")),
		InputSpec::setting("entry_bearing", "Compass direction of travel", Unit::Radian, (0.0, crate::math::TAU), rad(90.0))
			.help("Only used to place the path on the globe: clockwise from north."),
	];
	inputs.extend(place_inputs("entry", "Where the entry starts", 0.0, 0.0));
	InstrumentSpec {
		id: InstrumentId::ReentryHeating,
		title: "Could it survive coming back?".to_owned(),
		question: "A body meets the atmosphere at a given speed and angle: how hard does it slow down, how hot does its nose get and how much heat does it soak up, and how does heating compare with the shield's modeled capacity?".to_owned(),
		claim: "The body slows down no harder than its occupants can take, and its nose heating stays within the heat shield's capacity.".to_owned(),
		inputs,
		limits: vec![
			"Only convective heating of the nose is computed. At speeds above about 10 km/s the hot gas also radiates heat onto the body, which adds to the heating (a fifth to a third for Stardust); that is not included, so for lunar-return speeds and faster the verdict is on the generous side.".to_owned(),
			"The nose heating relation is good to about a quarter. The heating margin carries a best case a quarter lower, so Breaks means the shield fails even then.".to_owned(),
			"Lift is simple: the body pushes up while still descending and not at all once it climbs. Real vehicles bank to steer the path, which is how a lifting capsule or the Space Shuttle keeps its load low; their loads here are an upper estimate.".to_owned(),
"Heat capacity depends on exposure time and thickness. This check compares peak flux only. Starship-type silica tile temperature is unverified and cannot rule out an entry.".to_owned(),
			"The air is standard and the Earth is a smooth sphere without spin or wind; the flow around the body is not simulated, only a published relation for its nose.".to_owned(),
			"The body does not break up, tumble or flip; a body that enters sideways and presents more area than given would slow earlier and heat less.".to_owned(),
		],
		formulas: vec![
			Formula::new("q = k·√(ρ/Rn)·v³,  k = 1.7415×10⁻⁴ kg^½/m", "Heating rate at the nose (Sutton–Graves)", Source::new("Sutton & Graves, NASA TR R-376 (1971); constant as given in NASA's TFAWS aerothermodynamics lecture", "https://tfaws.nasa.gov/TFAWS12/Proceedings/Aerothermodynamics%20Course.pdf")),
			Formula::new("v̇ = −D/m − g sin γ;  γ̇ = L/(m v) + (v/r − g/v) cos γ;  ḣ = v sin γ", "Planar entry equations", wikipedia("Planar_reentry_equations")),
			Formula::new("q_rad = ε·σ·T⁴", "Heat a glowing surface sheds at temperature T", wikipedia("Stefan%E2%80%93Boltzmann_law")),
		],
	}
}

/// State: height, speed, path angle above the horizon (negative while descending), ground distance.
type S = [f64; 4];

/// What the body needs to be flown.
struct Body {
	mass: f64,
	cda: f64,
	lift_to_drag: f64,
}

fn deriv(b: &Body, y: &S) -> S {
	let (h, v, gamma) = (y[0], y[1], y[2]);
	let r = R_EARTH + h;
	let g = MU_EARTH / (r * r);
	let rho = at_altitude(h).density;
	let drag = 0.5 * rho * v * v * b.cda;
	let lift = if gamma < 0.0 {
		b.lift_to_drag * drag
	} else {
		0.0
	};
	[
		v * sin(gamma),
		-drag / b.mass - g * sin(gamma),
		lift / (b.mass * v) + (v / r - g / v) * cos(gamma),
		v * cos(gamma) * R_EARTH / r,
	]
}

/// What a flight produced.
struct Entry {
	peak_load: f64,
	peak_load_height: f64,
	peak_flux: f64,
	peak_flux_height: f64,
	peak_flux_speed: f64,
	peak_flux_time: f64,
	heat_load: f64,
	peak_dynamic_pressure: f64,
	duration: f64,
	skipped: bool,
	end_speed: f64,
	end_height: f64,
	path: Vec<(f64, f64, f64)>,
}

fn enter(b: &Body, nose: f64, h0: f64, v0: f64, angle: f64) -> Entry {
	let mut y: S = [h0, v0, -angle, 0.0];
	let mut t = 0.0;
	let mut e = Entry {
		peak_load: 0.0,
		peak_load_height: h0,
		peak_flux: 0.0,
		peak_flux_height: h0,
		peak_flux_speed: v0,
		peak_flux_time: 0.0,
		heat_load: 0.0,
		peak_dynamic_pressure: 0.0,
		duration: 0.0,
		skipped: false,
		end_speed: v0,
		end_height: h0,
		path: vec![(0.0, 0.0, h0)],
	};
	let mut last_record = 0.0;
	while t < MAX_TIME {
		let (h, v, gamma) = (y[0], y[1], y[2]);
		let rho = at_altitude(h).density;
		let q = SUTTON_GRAVES_K * sqrt(rho / nose) * v * v * v;
		let drag = 0.5 * rho * v * v * b.cda;
		let lift = if gamma < 0.0 {
			b.lift_to_drag * drag
		} else {
			0.0
		};
		let load = sqrt(drag * drag + lift * lift) / (b.mass * G0);
		let dt = if h > 90_000.0 { 0.2 } else { 0.1 };
		if load > e.peak_load {
			e.peak_load = load;
			e.peak_load_height = h;
		}
		if q > e.peak_flux {
			e.peak_flux = q;
			e.peak_flux_height = h;
			e.peak_flux_speed = v;
			e.peak_flux_time = t;
		}
		e.peak_dynamic_pressure = e.peak_dynamic_pressure.max(0.5 * rho * v * v);
		e.heat_load += q * dt;
		y = rk4::<4>(&y, t, dt, &|_, s| deriv(b, s));
		t += dt;
		if t - last_record >= 2.0 {
			e.path.push((t, y[3], y[0]));
			last_record = t;
		}
		if y[0] > h0 + 100.0 && y[2] > 0.0 {
			e.skipped = true;
			break;
		}
		if y[1] < SLOW_ENOUGH || y[0] <= 0.0 {
			break;
		}
	}
	e.duration = t;
	e.end_speed = y[1];
	e.end_height = y[0].max(0.0);
	e.path.push((t, y[3], y[0].max(0.0)));
	e
}

#[allow(clippy::unnecessary_wraps)]
pub(crate) fn run(r: &Resolved, limits: &[String]) -> Result<Finding> {
	let (v0, angle, h0) = (
		r.v("entry_speed"),
		r.v("entry_angle"),
		r.v("entry_altitude"),
	);
	let mass = r.v("mass");
	let d = r.v("diameter");
	let cd = r.v("drag_coefficient");
	let nose = r.v("nose_radius");
	let ld = r.v("lift_to_drag");
	let eps = r.v("emissivity");
	let g_limit = r.v("deceleration_limit");
	let shield = shield(r.v("shield"));
	let verified_rating = shield.code != 6;
	let bearing = r.v("entry_bearing");
	let (lat, lon) = (r.v("entry_latitude"), r.v("entry_longitude"));
	let area = PI * d * d / 4.0;
	let body = Body {
		mass,
		cda: cd * area,
		lift_to_drag: ld,
	};
	let e = enter(&body, nose, h0, v0, angle);
	let shield_limit = match shield.limit {
		Limit::Temperature(t) => eps * STEFAN_BOLTZMANN * t.powi(4),
		Limit::Flux(q) => q,
	};
	let skin_temperature = |q: f64| (q / (eps * STEFAN_BOLTZMANN)).powf(0.25);
	let sp = spec();
	// A why-not-lower emissivity is only available when the surface was left at its default; a
	// caller who states 0.3 means it, so the best case must keep it.
	let eps_best = if r.defaulted.iter().any(|key| key == "emissivity") {
		sp.inputs
			.iter()
			.find(|i| i.key == "emissivity")
			.map_or(eps, |i| eps.max(i.plausible.high))
	} else {
		eps
	};
	let best_limit = match shield.limit {
		Limit::Temperature(t) => eps_best * STEFAN_BOLTZMANN * t.powi(4),
		Limit::Flux(q) => q,
	};
	let mut b = FindingBuilder::new(InstrumentId::ReentryHeating, &sp.claim);
	b.margin(Margin::new(
		"Strongest slowing against what the occupants or contents can take",
		e.peak_load * G0,
		g_limit,
		Unit::GForce,
	));
	let heat = Margin::new(
		"Estimated nose heating against the shield's modeled thermal capacity",
		e.peak_flux,
		shield_limit,
		Unit::HeatFlux,
	);
	let favourable = e.peak_flux * (1.0 - HEATING_MODEL_ERROR);
	b.margin(if verified_rating {
		heat.with_best_case(favourable * shield_limit / best_limit, Unit::HeatFlux)
	} else {
		heat.as_estimate()
	});
	if e.skipped {
		b.margin(Margin::new(
			"Staying in the atmosphere instead of skipping back out into space",
			1.0,
			0.0,
			Unit::Ratio,
		));
	}
	b.fact(Fact::new(
		"peak_deceleration",
		"Strongest slowing",
		e.peak_load * G0,
		Unit::GForce,
	));
	b.fact(Fact::new(
		"peak_deceleration_height",
		"Height of the strongest slowing",
		e.peak_load_height,
		Unit::Kilometre,
	));
	b.fact(
		Fact::new(
			"peak_heating_rate",
			"Peak heating rate at the nose",
			e.peak_flux,
			Unit::HeatFlux,
		)
		.between(
			e.peak_flux * (1.0 - HEATING_MODEL_ERROR),
			e.peak_flux * (1.0 + HEATING_MODEL_ERROR),
		),
	);
	b.fact(Fact::new(
		"peak_heating_height",
		"Height of the peak heating",
		e.peak_flux_height,
		Unit::Kilometre,
	));
	b.fact(Fact::new(
		"peak_heating_speed",
		"Speed at the peak heating",
		e.peak_flux_speed,
		Unit::MetrePerSecond,
	));
	b.fact(Fact::new(
		"peak_heating_time",
		"Time of the peak heating after entry",
		e.peak_flux_time,
		Unit::Second,
	));
	b.fact(Fact::new(
		"heat_load",
		"Total heat soaked per area of the nose",
		e.heat_load,
		Unit::HeatLoad,
	));
	b.fact(Fact::new(
		"peak_dynamic_pressure",
		"Peak push of the air on the nose",
		e.peak_dynamic_pressure,
		Unit::KiloPascal,
	));
	b.fact(Fact::new(
		"skin_temperature_at_peak",
		"Temperature a glowing skin would reach at the peak heating",
		skin_temperature(e.peak_flux),
		Unit::Celsius,
	));
	b.fact(Fact::new(
		"shield_limit",
		"Calculated thermal capacity of this shield",
		shield_limit,
		Unit::HeatFlux,
	));
	b.fact(Fact::new(
		"entry_duration",
		"Time from entry until the body is slow enough for heating to fade",
		e.duration,
		Unit::Second,
	));
	b.fact(Fact::new(
		"ballistic_coefficient",
		"Mass over drag area",
		mass / body.cda,
		Unit::Ratio,
	));
	b.fact(Fact::new(
		"skipped_out",
		"Skipped back out of the atmosphere (1 yes, 0 no)",
		f64::from(u8::from(e.skipped)),
		Unit::Flag,
	));

	b.assume(
		Some("shield"),
		&format!("The shield is {}: {}.", shield.name, shield.source),
	);
	b.assume(None, "Heating is the convective heating of the nose from the Sutton–Graves relation; the best case takes a quarter off it.");
	b.assume(
		Some("entry_angle"),
		&format!(
			"The body meets the air at {} below the horizon, {} up.",
			Unit::Radian.show(angle),
			Unit::Kilometre.show(h0)
		),
	);

	b.difficulty("Speed", "A body coming from orbit carries about 30 megajoules of motion energy per kilogram, far more than the energy to melt it; nearly all of it has to be thrown into the air, not into the body.", v0 * v0);
	b.difficulty("Heating at the nose", "Air in front of a fast body is squeezed so hard that it glows; the heating grows with the cube of the speed and falls only as the square root of how blunt the nose is.", e.peak_flux / 1.0e6);
	b.difficulty("Slowing down", "To shed that speed the body must be pushed by the air, which means crushing loads on the body and on anyone inside.", e.peak_load);

	let to_geo = |x: f64, h: f64, t: f64| {
		let (la, lo) = destination(lat, lon, bearing, x);
		GeoPoint::from_rad(la, lo, h, t)
	};
	let pts: Vec<GeoPoint> = e.path.iter().map(|&(t, x, h)| to_geo(x, h, t)).collect();
	b.geometry.paths.push(Path {
		role: GeometryRole::Return,
		label: "Path of the entry".to_owned(),
		points: thin(pts, 300),
	});
	let peak_at = e.path.iter().min_by(|a, c| {
		(a.2 - e.peak_flux_height)
			.abs()
			.total_cmp(&(c.2 - e.peak_flux_height).abs())
	});
	if let Some(&(t, x, h)) = peak_at {
		let (la, lo) = destination(lat, lon, bearing, x);
		b.geometry
			.points
			.push(marker(GeometryRole::Event, "Peak heating", la, lo, h, t));
	}
	b.geometry.points.push(marker(
		GeometryRole::Place,
		"Where the entry starts",
		lat,
		lon,
		h0,
		0.0,
	));

	let (shield_name, skipped) = (shield.name, e.skipped);
	let (peak_load, peak_flux) = (e.peak_load * G0, e.peak_flux);
	let heat_load = e.heat_load;
	let best = peak_flux * (1.0 - HEATING_MODEL_ERROR);
	let summary = move |verdict: Verdict, m: &[Margin]| {
		let rating = if verified_rating {
			""
		} else {
			" (unverified temperature rating)"
		};
		let core = format!(
			"On the way in the body is slowed by up to {}, and its nose is heated at up to {} (a total of {} per square metre of nose); the modeled capacity for {} is {}{rating}",
			Unit::GForce.show(peak_load),
			Unit::HeatFlux.show(peak_flux),
			Unit::HeatLoad.show(heat_load),
			shield_name,
			Unit::HeatFlux.show(shield_limit),
		);
		match verdict {
			Verdict::Holds => format!("{core}; both are within what is available."),
			Verdict::Strained => format!("{core}; it fits, but only near the edge."),
			Verdict::Breaks => {
				if skipped {
					format!(
						"{core}; it skips back out of the atmosphere, so this entry does not bring it down."
					)
				} else {
					format!(
						"{core}; it does not fit, because of: {}.",
						m.iter()
							.find(|margin| margin.status == Verdict::Breaks)
							.map(|t| t.label.to_lowercase())
							.unwrap_or_default()
					)
				}
			}
			Verdict::CantTell if !verified_rating => {
				format!(
					"{core}. The temperature rating is unverified. A favourable heating estimate gives {}, with a modeled capacity of {} at the favourable emissivity of {}. These estimates cannot rule out the entry.",
					Unit::HeatFlux.show(best),
					Unit::HeatFlux.show(best_limit),
					crate::unit::sig4(eps_best)
				)
			}
			Verdict::CantTell => {
				format!(
					"{core}. With the heating estimate lowered, it is {} against {} of capacity at the favourable emissivity. The comparison is within the uncertainty.",
					Unit::HeatFlux.show(best),
					Unit::HeatFlux.show(best_limit)
				)
			}
		}
	};
	Ok(b.finish(summary, limits, r))
}

#[cfg(test)]
mod tests {
	use super::*;

	/// Allen & Eggers: for a ballistic entry into an exponential atmosphere, the peak deceleration
	/// is `v² sin γ / (2 e H)`, whatever the ballistic coefficient. Wikipedia, "Atmospheric entry".
	#[test]
	fn peak_deceleration_follows_the_allen_eggers_result() {
		let (v0, gamma): (f64, f64) = (7_800.0, rad(5.0));
		let b = Body {
			mass: 3_000.0,
			cda: 1.4 * PI * 1.2 * 1.2,
			lift_to_drag: 0.0,
		};
		let e = enter(&b, 2.0, 122_000.0, v0, gamma);
		// The standard atmosphere's scale height near 40 to 60 km is about 7 km.
		let analytic = v0 * v0 * sin(gamma) / (2.0 * core::f64::consts::E * 7_000.0) / G0;
		assert!(
			(e.peak_load / analytic - 1.0).abs() < 0.15,
			"{} g against {analytic} g",
			e.peak_load
		);
		// And it does not depend on the mass.
		let heavy = enter(
			&Body {
				mass: 30_000.0,
				..b
			},
			2.0,
			122_000.0,
			v0,
			gamma,
		);
		assert!(
			(heavy.peak_load / e.peak_load - 1.0).abs() < 0.1,
			"{} against {}",
			heavy.peak_load,
			e.peak_load
		);
	}

	#[test]
	fn heating_follows_the_sutton_graves_relation() {
		// NASA's TFAWS worked example: 3 535 m/s, 3.1459e-4 kg/m³, 1 m nose gives about 13.6 W/cm².
		let q = SUTTON_GRAVES_K * sqrt(3.1459e-4 / 1.0) * 3_535.0_f64.powi(3);
		assert!((q * 1e-4 / 13.6 - 1.0).abs() < 0.01, "{} W/cm²", q * 1e-4);
	}
}
