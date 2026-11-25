//! `booster.return`: after staging, can the booster fly back to the launch site and be caught?
//!
//! This is a **budget and feasibility model, not a guidance simulation.** It checks that the
//! pieces of a return add up, using simple physics for each piece:
//!
//! 1. **Boostback.** A burn along the ground, back toward the pad, simulated step by step
//!    (gravity, drag, thrust, falling mass). Its strength is found by bisection: just enough that the
//!    coast afterwards, through the air with drag, ends at the pad.
//! 2. **Coast and entry.** A ballistic arc back down through the atmosphere with drag on a blunt, engines-first
//!    body, reporting the peak slowing by the air.
//! 3. **Landing burn.** A constant-thrust burn at 90% of what the landing engines can give,
//!    started at the last height from which it still stops the booster at the catch point
//!    (a "suicide burn"), followed by a short hover while the arms close.
//! 4. **Propellant.** Boostback, landing and hover propellant (rocket equation, `Δm = ṁ·t`) plus a reserve,
//!    against what the booster still carries.
//! 5. **Hover floor.** The least thrust the landing engines can hold must be below the booster's weight, or
//!    it cannot hover and must arrive at exactly zero speed.
//! 6. **Accuracy.** Three times the guidance error (a 99.7% bound) against the catch tolerance.
//!
//! Sources for the method: Blackmore, "Autonomous Precision Landing of Space Rockets" (The Bridge,
//! 2016) for the suicide-burn structure; Sutton & Biblarz, *Rocket Propulsion Elements*, for thrust and
//! mass flow. The Earth's spin and wind are ignored.

use crate::atmosphere::P0;
use crate::atmosphere::at_altitude;
use crate::error::EngineError;
use crate::error::Result;
use crate::finding::Fact;
use crate::finding::Finding;
use crate::finding::FindingBuilder;
use crate::finding::Margin;
use crate::finding::Verdict;
use crate::geo::GeoPoint;
use crate::geo::GeometryRole;
use crate::geo::Marker;
use crate::geo::Path;
use crate::geo::destination;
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
use crate::math::Vec3;
use crate::math::atan2;
use crate::math::cos;
use crate::math::rad;
use crate::math::rk4;
use crate::math::sin;
use crate::unit::Unit;
use crate::unit::pct;
use crate::vehicles::starship_v3;

/// The share of the landing engines' full thrust the landing burn plans to use, keeping the rest in hand.
pub const LANDING_THRUST_SHARE: f64 = 0.9;
/// The largest boostback speed searched, m/s.
const MAX_RETURN_SPEED: f64 = 6_000.0;

fn preset_span(key: &str, fallback: (f64, f64, f64)) -> (f64, f64, f64) {
	starship_v3()
		.span(key)
		.map_or(fallback, |s| (s.low, s.likely, s.high))
}

pub(crate) fn spec() -> InstrumentSpec {
	let p = |key: &str, fb: (f64, f64, f64)| preset_span(key, fb);
	let src = |key: &str| {
		starship_v3()
			.values
			.into_iter()
			.find(|v| v.key == key)
			.map(|v| v.sources)
			.unwrap_or_default()
	};
	let q =
		|key: &str, label: &str, unit: Unit, hard: (f64, f64), fb: (f64, f64, f64), help: &str| {
			let mut s = InputSpec::quantity(key, label, unit, hard, p(key, fb)).help(help);
			s.sources = src(key);
			if s.sources.is_empty() {
				s.sources = vec![Source::note("Modelling estimate")];
			}
			s
		};
	let mut inputs = vec![
		q("stage1_dry_mass", "Empty mass of the booster", Unit::Tonne, (1.0e3, 1.0e7), (250_000.0, 280_000.0, 340_000.0), "The booster's mass with no propellant: structure, engines, tanks, grid fins."),
		q("propellant_at_staging", "Propellant left when the ship separates", Unit::Tonne, (0.0, 1.0e7), (300_000.0, 600_000.0, 900_000.0), "The fuel and oxidiser (the propellant) still in the booster at separation; it all has to pay for the trip home."),
		q("stage1_isp_sl", "Engine efficiency at sea level", Unit::SpecificImpulse, (50.0, 500.0), (327.0, 330.0, 335.0), "Specific impulse: seconds an engine can turn a weight of propellant into its own weight in thrust. Higher is more efficient."),
		q("stage1_isp_vac", "Engine efficiency in vacuum", Unit::SpecificImpulse, (50.0, 500.0), (345.0, 350.0, 355.0), "Specific impulse in near-vacuum, where the boostback burn happens."),
		q("diameter", "Width of the booster", Unit::Metre, (0.1, 30.0), (9.0, 9.0, 9.0), "Sets the area the air pushes against while falling."),
		InputSpec::quantity("descent_drag_coefficient", "How much the air resists the falling booster", Unit::Ratio, (0.1, 3.0), (0.7, 1.0, 1.6))
			.help("The drag coefficient for falling engines-first with grid fins out: much blunter than the rocket on the way up.")
			.source(Source::note("Modelling estimate for a blunt cylinder end-on to the airflow")),
		q("engine_thrust_sl", "Thrust of one engine at sea level", Unit::KiloNewton, (1.0e4, 1.0e7), (2_452_000.0, 2_600_000.0, 2_746_000.0), "How hard one engine pushes at full power near the ground."),
		q("engine_min_throttle", "Lowest thrust an engine can hold", Unit::Fraction, (0.05, 1.0), (0.30, 0.40, 0.50), "Rocket engines cannot be turned down to nothing; this is the smallest share of full thrust they hold (the throttle floor)."),
		q("boostback_engines", "Engines lit for the boostback burn", Unit::Count, (1.0, 60.0), (13.0, 13.0, 20.0), "How many engines push the booster back toward the pad."),
		q("landing_engines_max", "Most engines lit in the landing burn", Unit::Count, (1.0, 60.0), (13.0, 13.0, 13.0), "How many engines push during the landing burn at its start."),
		q("landing_engines_min", "Fewest engines in the final hover", Unit::Count, (1.0, 60.0), (1.0, 2.0, 3.0), "How many engines stay lit at the end, to hold the booster steady."),
		InputSpec::quantity("boostback_inefficiency", "Extra boostback propellant for real-world losses", Unit::Fraction, (0.0, 0.5), (0.03, 0.06, 0.12))
			.help("The boostback is a long burn, so some push is wasted on steering and on gravity; this adds that share of propellant on top of the simulation.")
			.source(Source::note("Modelling estimate")),
		InputSpec::quantity("hover_time", "Time spent hovering at the catch", Unit::Second, (0.0, 120.0), (2.0, 8.0, 20.0))
			.help("The booster holds nearly still for this long while the catching arms close.")
			.source(Source::note("Modelling estimate")),
		InputSpec::quantity("propellant_reserve_fraction", "Reserve of propellant", Unit::Fraction, (0.0, 0.5), (0.02, 0.05, 0.10))
			.help("A share added on top of the propellant needed, for the unexpected.")
			.source(Source::note("Modelling estimate")),
		q("catch_altitude", "Height of the catch point", Unit::Metre, (0.0, 500.0), (60.0, 100.0, 140.0), "How high above the ground the arms catch the booster."),
		q("catch_tolerance", "How far off the catch can be and still work", Unit::Metre, (0.01, 50.0), (0.3, 1.0, 3.0), "The distance by which the booster can miss the exact catch position and still land on the arms."),
		q("position_error", "Typical miss of the guidance", Unit::Metre, (0.01, 500.0), (0.10, 0.25, 1.0), "How far off target the booster's guidance typically ends (one standard deviation)."),
		InputSpec::quantity("staging_altitude", "Height at staging", Unit::Kilometre, (1.0e3, 4.0e5), (55e3, 65e3, 75e3))
			.help("How high the booster is when the ship separates (hot staging).")
			.source(Source::note("Not published for Block 3: the range brackets flights 5 to 15; launch.ascent gives its own estimate")),
		InputSpec::quantity("staging_speed", "Speed at staging (against the ground)", Unit::KilometrePerSecond, (10.0, 8.0e3), (1_500.0, 1_700.0, 1_900.0))
			.help("How fast the booster is moving over the ground when the ship separates.")
			.source(Source::note("Not published for Block 3; roughly 1.6 km/s on earlier flights")),
		InputSpec::quantity("staging_flight_path_angle", "Climb angle at staging", Unit::Radian, (-0.5, 1.5), (rad(15.0), rad(25.0), rad(35.0)))
			.help("The angle of travel above the horizon when the ship separates.")
			.source(Source::note("Estimate; launch.ascent gives its own")),
		InputSpec::quantity("staging_downrange", "Distance from the pad at staging", Unit::Kilometre, (0.0, 2.0e6), (50e3, 80e3, 110e3))
			.help("How far along the ground the booster has travelled from the launch pad when the ship separates (downrange).")
			.source(Source::note("Estimate; launch.ascent gives its own")),
		InputSpec::setting("launch_azimuth", "Launch direction", Unit::Radian, (0.0, crate::math::TAU), rad(95.0))
			.help("Compass direction of the climb, clockwise from north. The booster returns the opposite way."),
	];
	inputs.extend(place_inputs("launch", "Launch site", 25.997, -97.157));
	InstrumentSpec {
		id: InstrumentId::BoosterReturn,
		title: "Can the booster fly back?".to_owned(),
		question: "After staging, can the booster turn around, fly back to the launch site, slow down and arrive at the tower gently enough, and accurately enough, to be caught?".to_owned(),
		claim: "The booster has enough propellant, engine power and accuracy to return to the launch site and be caught by the tower.".to_owned(),
		inputs,
		limits: vec![
			"This is a budget and feasibility model, not a guidance simulation: it shows whether the pieces add up, not that a real flight would fly them.".to_owned(),
			"The boostback is flown straight back along the ground; real flights steer in three dimensions and use the air to steer.".to_owned(),
			"There is no wind, and the Earth's spin is ignored during the return.".to_owned(),
			"The landing burn is a single constant-thrust burn followed by a hover; real landings throttle continuously.".to_owned(),
			"Drag comes from one coefficient for the falling booster; its orientation, grid-fin use and heating are not modelled.".to_owned(),
			"Catch geometry is reduced to one tolerance and one guidance error; the arms, tower sway and the booster's swing are not modelled.".to_owned(),
			"Engine failures are not modelled, though real flights have lost engines during boostback (flights 12 and 13) and needed the margin.".to_owned(),
			"The model errs on the cautious side: the boostback is flat along the ground, the landing burn is one constant-thrust burn at 90% of full power, and engine throttling is not optimised. A result of Breaks means the budget does not close under these assumptions and these (often unpublished) numbers, not that the return is impossible: boosters were caught on flights 5, 7 and 8, and any use of this verdict should be checked against those.".to_owned(),
		],
		formulas: vec![
			Formula::new("m·dv/dt = F_thrust + F_drag − m·g", "Motion of the booster", wikipedia("Equations_of_motion")),
			Formula::new("ṁ = F / (g0·Isp);  Δm = ṁ·t", "Propellant used by a burn", Source::new("Sutton & Biblarz, Rocket Propulsion Elements, 9th ed., ch. 2", "https://www.wiley.com/en-us/Rocket+Propulsion+Elements%2C+9th+Edition-p-9781118753651")),
			Formula::new("d_stop = v² / (2·(T/m − g))", "Distance a constant-thrust burn needs to stop the booster", Source::new("Blackmore, Autonomous Precision Landing of Space Rockets, The Bridge 46(4), 2016", "https://www.nae.edu/File.aspx?id=159689")),
		],
	}
}

struct Params {
	cda: f64,
	f_sl_total_bb: f64,
	isp_sl: f64,
	isp_vac: f64,
	dry: f64,
	prop0: f64,
	h0: f64,
	x0: f64,
	v_h0: f64,
	v_up0: f64,
	catch_alt: f64,
	landing_thrust: f64,
}

struct Outcome {
	x_trig: f64,
	h_trig: f64,
	v_trig: f64,
	m_trig: f64,
	burn_time: f64,
	burn_prop: f64,
	coast_time: f64,
	apogee: f64,
	peak_decel: f64,
	t_end: f64,
	path: Vec<(f64, f64, f64)>,
	burn_end: (f64, f64, f64),
}

type S = [f64; 5];

fn frame(y: &S) -> (Vec3, Vec3, f64, f64) {
	let r = (y[0] * y[0] + y[1] * y[1]).sqrt();
	let r_hat = Vec3::new(y[0] / r, y[1] / r, 0.0);
	let t_hat = Vec3::new(r_hat.y, -r_hat.x, 0.0);
	(r_hat, t_hat, r, atan2(y[0], y[1]))
}

fn deriv(p: &Params, burning: bool, y: &S) -> S {
	let (r_hat, t_hat, r, _) = frame(y);
	let alt = r - R_EARTH;
	let g = MU_EARTH / (r * r);
	let v = Vec3::new(y[2], y[3], 0.0);
	let speed = v.norm();
	let air = at_altitude(alt);
	let mut a = r_hat * (-g);
	if speed > 0.0 {
		a = a - v * (0.5 * air.density * speed * p.cda / y[4]);
	}
	let mut dm = 0.0;
	if burning {
		let mdot = p.f_sl_total_bb / (G0 * p.isp_sl);
		let thrust = (p.f_sl_total_bb * p.isp_vac / p.isp_sl
			- mdot * G0 * (p.isp_vac - p.isp_sl) * air.pressure / P0)
			.max(0.0);
		a = a - t_hat * (thrust / y[4]);
		dm = -mdot;
	}
	[y[2], y[3], a.x, a.y, dm]
}

fn simulate(p: &Params, u: f64, record: bool) -> Outcome {
	let phi0 = p.x0 / R_EARTH;
	let r0 = R_EARTH + p.h0;
	let (r_hat0, t_hat0) = (
		Vec3::new(sin(phi0), cos(phi0), 0.0),
		Vec3::new(cos(phi0), -sin(phi0), 0.0),
	);
	let v0 = t_hat0 * p.v_h0 + r_hat0 * p.v_up0;
	let mut y: S = [r0 * r_hat0.x, r0 * r_hat0.y, v0.x, v0.y, p.dry + p.prop0];
	let mut t = 0.0;
	let mut path = Vec::new();
	let mut apogee = p.h0;
	let mut peak_decel = 0.0_f64;
	let note = |path: &mut Vec<(f64, f64, f64)>, t: f64, y: &S| {
		let (_, _, r, phi) = frame(y);
		path.push((t, phi * R_EARTH, r - R_EARTH));
	};
	if record {
		note(&mut path, 0.0, &y);
	}
	let m_start = y[4];
	// Boostback burn: push back along the ground until the ground speed is -u.
	let v_h = |y: &S| {
		let (_, t_hat, ..) = frame(y);
		y[2] * t_hat.x + y[3] * t_hat.y
	};
	let mut burn_time = 0.0;
	let mut guard = 0;
	while v_h(&y) > -u + 1.0e-3 && burn_time < 300.0 && guard < 1_000 {
		guard += 1;
		let dt = 0.5;
		let next = rk4::<5>(&y, t, dt, &|_, s| deriv(p, true, s));
		if v_h(&next) < -u {
			let a = v_h(&y);
			let b = v_h(&next);
			let frac = ((a + u) / (a - b)).clamp(0.0, 1.0);
			y = rk4::<5>(&y, t, dt * frac, &|_, s| deriv(p, true, s));
			t += dt * frac;
			burn_time += dt * frac;
		} else {
			y = next;
			t += dt;
			burn_time += dt;
		}
		let (_, _, r, _) = frame(&y);
		apogee = apogee.max(r - R_EARTH);
		if record {
			note(&mut path, t, &y);
		}
	}
	let burn_prop = m_start - y[4];
	let burn_end = {
		let (_, _, r, phi) = frame(&y);
		(t, phi * R_EARTH, r - R_EARTH)
	};
	// Coast down until the landing burn must start.
	let t_coast0 = t;
	let (mut x_trig, mut h_trig, mut v_trig);
	loop {
		let (_, _, r, phi) = frame(&y);
		let alt = r - R_EARTH;
		let v = Vec3::new(y[2], y[3], 0.0).norm();
		let a_net = p.landing_thrust * LANDING_THRUST_SHARE / y[4] - MU_EARTH / (r * r);
		x_trig = phi * R_EARTH;
		h_trig = alt;
		v_trig = v;
		let d_stop = if a_net > 0.0 {
			v * v / (2.0 * a_net)
		} else {
			f64::INFINITY
		};
		if (alt <= p.catch_alt + d_stop && t > t_coast0 + 1.0) || alt <= p.catch_alt || t > 3_000.0
		{
			break;
		}
		let dt = if alt > 25_000.0 { 1.0 } else { 0.25 };
		let next = rk4::<5>(&y, t, dt, &|_, s| deriv(p, false, s));
		// Drag deceleration, in multiples of gravity, from the step's start.
		let air = at_altitude(alt);
		let dr = 0.5 * air.density * v * v * p.cda / y[4];
		peak_decel = peak_decel.max(dr);
		y = next;
		t += dt;
		let (_, _, r2, _) = frame(&y);
		apogee = apogee.max(r2 - R_EARTH);
		if record {
			note(&mut path, t, &y);
		}
	}
	Outcome {
		x_trig,
		h_trig,
		v_trig,
		m_trig: y[4],
		burn_time,
		burn_prop,
		coast_time: t - t_coast0,
		apogee,
		peak_decel: peak_decel / crate::math::G0,
		t_end: t,
		path,
		burn_end,
	}
}

pub(crate) fn run(r: &Resolved, limits: &[String]) -> Result<Finding> {
	let dry = r.v("stage1_dry_mass");
	let prop_avail = r.v("propellant_at_staging");
	let (isp_sl, isp_vac) = (r.v("stage1_isp_sl"), r.v("stage1_isp_vac"));
	let diameter = r.v("diameter");
	let cd = r.v("descent_drag_coefficient");
	let f_e = r.v("engine_thrust_sl");
	let f_min = r.v("engine_min_throttle");
	let (n_bb, n_max, n_min) = (
		r.v("boostback_engines").round(),
		r.v("landing_engines_max").round(),
		r.v("landing_engines_min").round(),
	);
	let ineff = r.v("boostback_inefficiency");
	let hover_t = r.v("hover_time");
	let reserve = r.v("propellant_reserve_fraction");
	let catch_alt = r.v("catch_altitude");
	let tol = r.v("catch_tolerance");
	let sigma = r.v("position_error");
	let h0 = r.v("staging_altitude");
	let v0 = r.v("staging_speed");
	let gamma0 = r.v("staging_flight_path_angle");
	let x0 = r.v("staging_downrange");
	let azimuth = r.v("launch_azimuth");
	let (lat0, lon0) = (r.v("launch_latitude"), r.v("launch_longitude"));
	if n_min > n_max {
		return Err(EngineError::inconsistent(
			"the fewest engines in the hover is more than the most engines in the landing burn",
		));
	}
	let p = Params {
		cda: cd * PI * diameter * diameter / 4.0,
		f_sl_total_bb: n_bb * f_e,
		isp_sl,
		isp_vac,
		dry,
		prop0: prop_avail,
		h0,
		x0,
		v_h0: v0 * cos(gamma0),
		v_up0: v0 * sin(gamma0),
		catch_alt,
		landing_thrust: n_max * f_e,
	};
	// Find the return speed that brings the coast back to the pad.
	let miss = |u: f64| simulate(&p, u, false).x_trig;
	let (mut lo, mut hi) = (-p.v_h0, MAX_RETURN_SPEED);
	let reachable = miss(hi) <= 0.0;
	let u = if !reachable {
		hi
	} else if miss(lo) <= 0.0 {
		lo
	} else {
		for _ in 0..24 {
			let mid = 0.5 * (lo + hi);
			if miss(mid) > 0.0 { lo = mid } else { hi = mid }
		}
		0.5 * (lo + hi)
	};
	let out = simulate(&p, u, true);

	let g_land = MU_EARTH / (R_EARTH * R_EARTH);
	let t_used = LANDING_THRUST_SHARE * p.landing_thrust;
	let a_net = t_used / out.m_trig - g_land;
	let stop_dist = if a_net > 0.0 {
		out.v_trig * out.v_trig / (2.0 * a_net)
	} else {
		f64::INFINITY
	};
	let t_burn = if a_net > 0.0 {
		out.v_trig / a_net
	} else {
		f64::INFINITY
	};
	let prop_land = if t_burn.is_finite() {
		t_used / (G0 * isp_sl) * t_burn
	} else {
		f64::INFINITY
	};
	let bb_prop = out.burn_prop * (1.0 + ineff);
	let m_after_land = out.m_trig - prop_land;
	let hover_prop = m_after_land * g_land / (G0 * isp_sl) * hover_t;
	let subtotal = bb_prop + prop_land + hover_prop;
	let required = subtotal * (1.0 + reserve);
	let left = (prop_avail - subtotal).max(0.0);
	let m_end = dry + left;
	let weight_end = m_end * g_land;
	let weight_start = out.m_trig * g_land;
	let t_min = n_min * f_min * f_e;
	let bb_dv = (p.v_h0 + u).max(0.0);

	let sp = spec();
	let mut b = FindingBuilder::new(InstrumentId::BoosterReturn, &sp.claim);
	if reachable {
		b.margin(Margin::new(
			"Propellant needed for boostback, landing and hover against what is left",
			required,
			prop_avail,
			Unit::Tonne,
		));
	} else {
		b.margin(Margin::new(
			"Reaching the pad within a boostback of 6 km/s",
			1.0,
			0.0,
			Unit::Ratio,
		));
	}
	b.margin(Margin::new(
		"Weight at the start of the landing burn against the thrust held in hand",
		weight_start,
		t_used,
		Unit::MegaNewton,
	));
	b.margin(Margin::new(
		"Lowest thrust the engines can hold against the booster's weight at the catch",
		t_min,
		weight_end,
		Unit::MegaNewton,
	));
	b.margin(Margin::new(
		"Three times the typical miss against the catch tolerance",
		3.0 * sigma,
		tol,
		Unit::Metre,
	));

	b.fact(Fact::new(
		"boostback_delta_v",
		"Speed change of the boostback burn",
		bb_dv,
		Unit::MetrePerSecond,
	));
	b.fact(Fact::new(
		"return_speed",
		"Speed back toward the pad after boostback",
		u,
		Unit::MetrePerSecond,
	));
	b.fact(Fact::new(
		"boostback_burn_time",
		"Length of the boostback burn",
		out.burn_time,
		Unit::Second,
	));
	b.fact(Fact::new(
		"boostback_propellant",
		"Propellant used by boostback (with losses)",
		bb_prop,
		Unit::Tonne,
	));
	b.fact(Fact::new(
		"apogee_altitude",
		"Highest point of the return",
		out.apogee,
		Unit::Kilometre,
	));
	b.fact(Fact::new(
		"coast_time",
		"Time falling back after boostback",
		out.coast_time,
		Unit::Second,
	));
	b.fact(Fact::new(
		"peak_air_deceleration",
		"Strongest slowing by the air, in multiples of gravity",
		out.peak_decel,
		Unit::GForce,
	));
	b.fact(Fact::new(
		"landing_burn_altitude",
		"Height at which the landing burn must start",
		out.h_trig,
		Unit::Kilometre,
	));
	b.fact(Fact::new(
		"landing_burn_speed",
		"Speed when the landing burn must start",
		out.v_trig,
		Unit::MetrePerSecond,
	));
	b.fact(Fact::new(
		"landing_burn_distance",
		"Distance the landing burn needs to stop the booster",
		stop_dist,
		Unit::Metre,
	));
	b.fact(Fact::new(
		"landing_burn_time",
		"Length of the landing burn",
		t_burn,
		Unit::Second,
	));
	b.fact(Fact::new(
		"landing_burn_propellant",
		"Propellant used by the landing burn",
		prop_land,
		Unit::Tonne,
	));
	b.fact(Fact::new(
		"hover_propellant",
		"Propellant used hovering at the catch",
		hover_prop,
		Unit::Tonne,
	));
	b.fact(Fact::new(
		"propellant_required",
		"Propellant needed in total, with reserve",
		required,
		Unit::Tonne,
	));
	b.fact(Fact::new(
		"propellant_left_at_catch",
		"Propellant left at the catch",
		left,
		Unit::Tonne,
	));
	b.fact(Fact::new(
		"landing_thrust_to_weight",
		"Landing thrust (all lit engines) over weight at the start of the burn",
		p.landing_thrust / weight_start,
		Unit::Ratio,
	));
	b.fact(Fact::new(
		"hover_thrust_to_weight_floor",
		"Lowest holdable thrust over weight at the catch (needs to be under 1 to hover)",
		t_min / weight_end,
		Unit::Ratio,
	));
	b.fact(Fact::new(
		"miss_at_landing_burn_start",
		"Distance from the pad when the landing burn starts",
		out.x_trig,
		Unit::Metre,
	));

	b.assume(None, "The booster flies a straight boostback back along the ground, then falls tail-first through the air and burns to stop at the catch point.");
	b.assume(
		Some("landing_engines_max"),
		&format!(
			"{} engines light for the landing burn and the plan uses {} of their full thrust.",
			crate::unit::sig4(n_max),
			pct(LANDING_THRUST_SHARE)
		),
	);
	b.assume(None, "No wind, and no engines fail.");

	b.difficulty("Turning around", "After separation the booster is moving away from the pad at over a kilometre per second. Reversing that takes a long engine burn and a large share of the propellant (boostback).", bb_prop);
	b.difficulty("Stopping in time", "Falling fast, the booster needs to light its engines at the last possible height and stop exactly at the catch point (a suicide burn): too early wastes propellant, too late is a crash.", prop_land.min(1.0e7) + 0.0);
	b.difficulty("Hovering", "The booster is far lighter at the end than its engines were designed to lift. Engines cannot be turned down to nothing, so the booster must be heavy enough, or use few enough engines, to be able to hover.", hover_prop + 10_000.0 * t_min / weight_end.max(1.0));
	b.difficulty("Hitting the catch point", "The arms can only catch the booster if it ends up within about a metre of the right place and moving gently, despite wind and tower sway.", 20_000.0 * (3.0 * sigma / tol).min(2.0));

	// Geometry along the launch azimuth, flipped back toward the pad by the sign of the ground distance.
	let to_geo = |x: f64, h: f64, t: f64| {
		let (la, lo) = destination(lat0, lon0, azimuth, x);
		GeoPoint::from_rad(la, lo, h, t)
	};
	let mut pts: Vec<GeoPoint> = out.path.iter().map(|&(t, x, h)| to_geo(x, h, t)).collect();
	let n_land = 12;
	for i in 1..=n_land {
		let s = f64::from(i) / f64::from(n_land);
		let t = out.t_end + s * if t_burn.is_finite() { t_burn } else { 0.0 };
		pts.push(to_geo(
			out.x_trig * (1.0 - s),
			out.h_trig + (catch_alt - out.h_trig) * s,
			t,
		));
	}
	b.geometry.paths.push(Path {
		role: GeometryRole::Return,
		label: "Booster return (boostback, fall, landing burn)".to_owned(),
		points: thin(pts, 300),
	});
	b.geometry.points.push(Marker {
		role: GeometryRole::Event,
		label: "Staging: the ship separates".to_owned(),
		at: to_geo(x0, h0, 0.0),
	});
	b.geometry.points.push(Marker {
		role: GeometryRole::Event,
		label: "Boostback ends".to_owned(),
		at: to_geo(out.burn_end.1, out.burn_end.2, out.burn_end.0),
	});
	b.geometry.points.push(Marker {
		role: GeometryRole::Event,
		label: "Landing burn starts".to_owned(),
		at: to_geo(out.x_trig, out.h_trig, out.t_end),
	});
	b.geometry.points.push(Marker {
		role: GeometryRole::Place,
		label: "Catch point on the tower".to_owned(),
		at: GeoPoint::from_rad(
			lat0,
			lon0,
			catch_alt,
			out.t_end + if t_burn.is_finite() { t_burn } else { 0.0 },
		),
	});

	let reach = reachable;
	let summary = move |verdict: Verdict, m: &[Margin]| {
		if !reach {
			return format!(
				"Even a boostback of {} would not bring the booster back to the pad from {} downrange, so the return does not work with these numbers.",
				Unit::KilometrePerSecond.show(MAX_RETURN_SPEED),
				Unit::Kilometre.show(x0)
			);
		}
		let tightest = m.first().map_or(String::new(), |t| t.label.to_lowercase());
		let core = format!(
			"The return needs a boostback of {}, a landing burn starting {} up at {}, and about {} of propellant in total against the {} left at staging",
			Unit::MetrePerSecond.show(bb_dv),
			Unit::Kilometre.show(out.h_trig),
			Unit::MetrePerSecond.show(out.v_trig),
			Unit::Tonne.show(required),
			Unit::Tonne.show(prop_avail)
		);
		match verdict {
			Verdict::Holds => format!("{core}; every part has room to spare."),
			Verdict::Strained => {
				format!("{core}; it works only near the edge, tightest on: {tightest}.")
			}
			Verdict::Breaks => format!("{core}; it does not add up, because of: {tightest}."),
			Verdict::CantTell => "The return could not be judged from these values.".to_owned(),
		}
	};
	Ok(b.finish(summary, limits, r))
}
