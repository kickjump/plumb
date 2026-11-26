//! `booster.return`: after staging, can the booster fly back to the launch site and be caught?
//!
//! This is a **budget and feasibility model, not a guidance simulation.** It checks that the
//! pieces of a return add up, using simple physics for each piece, and it plans each piece the
//! way a real return does:
//!
//! 1. **Lofted boostback.** The engines push back toward the pad *and upward*, at a thrust
//!    angle above the horizon that the instrument chooses by search (a golden-section search over
//!    0° to 75°) to use the least propellant. The burn is simulated step by step (gravity, drag,
//!    thrust, falling mass); its length is found by root-finding so that the coast afterwards
//!    ends over the pad. Lofting buys time in the air, which lowers the sideways speed the
//!    booster must carry back.
//! 2. **Entry burn** (optional). A few engines relight for a fixed time on the way down,
//!    as Falcon 9 does to protect the booster from heating. Super Heavy does not.
//! 3. **Coast and drag.** A ballistic arc back down through the atmosphere with drag on a blunt,
//!    engines-first body. Drag slows the booster to a terminal speed well below the speed at
//!    which it left the vacuum, so the landing burn starts from a few hundred metres per second,
//!    not a kilometre per second.
//! 4. **Landing burn.** A constant-thrust burn directly against the motion (drag included) that
//!    starts *as late as the thrust-to-weight allows*: the latest start from which the booster
//!    still stops at the catch height (a "suicide burn"). A short hover follows while the arms close.
//! 5. **Propellant.** Boostback, entry, landing and hover propellant (the rocket equation,
//!    `Δm = ṁ·t`) plus a reserve, against what the booster still carries.
//! 6. **Hover floor** (only when a hover is claimed). The least thrust the landing engines
//!    can hold must be below the booster's weight.
//! 7. **Accuracy.** Three times the guidance error (a 99.7% bound) against the catch tolerance.
//!
//! # What the model can and cannot separate
//!
//! The propellant margin carries a **best case**: the same flight with the model's usual
//! choices swapped for the most generous honest ones (the landing burn at the engines' full
//! thrust, the harshest burn they can fly, instead of the gentler thrust-to-weight real burns use; no
//! extra allowance for steering losses; no reserve). The
//! verdict is *Breaks* only if even that best case does not fit. If the usual reading does
//! not fit but the best case does, the answer is *Can't tell*, because the model's own error
//! is larger than the gap.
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
use crate::math::atan2;
use crate::math::cos;
use crate::math::exp;
use crate::math::ln;
use crate::math::rad;
use crate::math::rk4;
use crate::math::sin;
use crate::unit::Unit;
use crate::vehicles::starship_v3;

/// The longest boostback burn searched, s.
const MAX_BURN_TIME: f64 = 300.0;
/// The steepest boostback thrust angle searched above the horizon, rad.
const MAX_PITCH: f64 = 75.0 * PI / 180.0;
/// The lowest boostback thrust angle searched, rad: flat. Pointing the engines down into the
/// ground to save propellant is not something a booster that is still climbing does.
const MIN_PITCH: f64 = 0.0;
/// Below this height the coast is recorded finely for the landing-burn search, m.
const LANDING_SEARCH_TOP: f64 = 40_000.0;
/// The highest a landing burn may start before the plan asks for more thrust, m. Real landing
/// burns light below about 5 km; a burn that had to begin much higher would spend a minute in thin
/// air fighting gravity, which the booster's engines are there to avoid.
const LANDING_BURN_CEILING: f64 = 10_000.0;
/// A lofted boostback is chosen only if it saves more than this share of the return's propellant.
const LOFT_MUST_SAVE: f64 = 0.02;
/// How closely the engines' lowest throttle is trusted: it is rarely published, so a hover floor
/// within this share of the booster's weight is judged "can't tell" rather than "breaks".
const THROTTLE_FLOOR_TRUST: f64 = 0.15;
/// Speed at which a landing burn counts as having stopped the booster, m/s.
const STOPPED: f64 = 0.5;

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
		InputSpec::quantity("descent_drag_coefficient", "How much the air resists the booster falling end-on", Unit::Ratio, (0.1, 3.0), (0.7, 1.0, 1.6))
			.help("The drag coefficient for falling engines-first, lined up with the airflow: much blunter than the rocket on the way up. It is also used in the landing burn.")
			.source(Source::note("Modelling estimate for a blunt cylinder end-on to the airflow")),
		q("descent_drag_area_factor", "How much more air the booster meets while falling tilted", Unit::Ratio, (1.0, 8.0), (2.0, 3.3, 5.0), "Between the boostback and the landing burn the booster falls at an angle to the airflow, presenting more of its side. This multiplies the drag area in that coast. It is not published; the calibration cases fit it to the published timings."),
		q("engine_thrust_sl", "Thrust of one engine at sea level", Unit::KiloNewton, (1.0e4, 1.0e7), (2_452_000.0, 2_600_000.0, 2_746_000.0), "How hard one engine pushes at full power near the ground."),
		q("engine_min_throttle", "Lowest thrust an engine can hold", Unit::Fraction, (0.05, 1.0), (0.30, 0.40, 0.50), "Rocket engines cannot be turned down to nothing; this is the smallest share of full thrust they hold (the throttle floor)."),
		q("boostback_engines", "Engines lit for the boostback burn", Unit::Count, (1.0, 60.0), (13.0, 13.0, 20.0), "How many engines push the booster back toward the pad."),
		q("landing_engines_max", "Most engines lit in the landing burn", Unit::Count, (1.0, 60.0), (13.0, 13.0, 13.0), "How many engines push during the landing burn at its start."),
		q("landing_engines_min", "Fewest engines in the final hover", Unit::Count, (1.0, 60.0), (1.0, 2.0, 3.0), "How many engines stay lit at the end, to hold the booster steady."),
		q("landing_thrust_to_weight", "How hard the landing burn pushes", Unit::Ratio, (1.05, 20.0), (1.6, 2.4, 4.0), "The landing burn's thrust over the booster's weight (1 would just hover). Real landing burns are gentle, lasting a few tens of seconds, not the harshest burn the engines could fly. It is held within what the landing engines can give and cannot go below their throttle floor."),
		q("entry_burn_engines", "Engines lit for the entry burn", Unit::Count, (0.0, 60.0), (0.0, 0.0, 0.0), "How many engines relight on the way down to slow the booster before the thick air. Zero means there is no entry burn."),
		q("entry_burn_time", "Length of the entry burn", Unit::Second, (0.0, 120.0), (0.0, 0.0, 0.0), "How long those engines burn. Zero means there is no entry burn."),
		q("entry_burn_altitude", "Height at which the entry burn starts", Unit::Kilometre, (5.0e3, 2.0e5), (50_000.0, 65_000.0, 75_000.0), "The height, on the way down, at which the entry burn lights."),
		InputSpec::setting("boostback_pitch_search", "Choose the boostback angle by search", Unit::Flag, (0.0, 1.0), 1.0)
			.help("1 means the instrument picks the angle above the horizon that uses the least propellant; 0 means it flies exactly the angle given below."),
		InputSpec::setting("boostback_pitch", "Boostback angle above the horizon", Unit::Radian, (-0.6, 1.4), 0.0)
			.help("The angle above the horizon the boostback pushes at, back toward the pad: 0 is flat along the ground, positive is upward. Used only when the search above is off."),
		InputSpec::quantity("boostback_inefficiency", "Extra boostback propellant for real-world losses", Unit::Fraction, (0.0, 0.5), (0.0, 0.03, 0.08))
			.help("The boostback also loses a little push to steering and throttling that the simulation does not include; this adds that share of propellant on top of the simulation.")
			.source(Source::note("Modelling estimate; zero in the best case")),
		InputSpec::quantity("hover_time", "Time spent hovering at the catch", Unit::Second, (0.0, 120.0), (2.0, 8.0, 20.0))
			.help("The booster holds nearly still for this long while the catching arms close. Zero means it is simply stopped at the catch point and no hover is claimed.")
			.source(Source::note("Modelling estimate")),
		InputSpec::quantity("propellant_reserve_fraction", "Reserve of propellant", Unit::Fraction, (0.0, 0.5), (0.02, 0.05, 0.10))
			.help("A share added on top of the propellant needed, for the unexpected. Zero in the best case.")
			.source(Source::note("Modelling estimate")),
		q("catch_altitude", "Height of the catch point", Unit::Metre, (0.0, 500.0), (60.0, 100.0, 140.0), "How high above the ground the arms catch the booster, or the legs touch down."),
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
			"The flight is planned in one vertical plane, with the boostback thrust at a single chosen angle above the horizon; real flights steer in three dimensions, use the air to steer, and are not flown at the least-propellant angle.".to_owned(),
			"There is no wind, and the Earth's spin is ignored during the return.".to_owned(),
			"The landing burn is a single constant-thrust burn against the motion, started as late as the thrust allows, followed by a hover; real landings throttle continuously and usually start a little earlier, which costs some propellant.".to_owned(),
			"Drag comes from one coefficient for the falling booster; its orientation, grid-fin use and heating are not modelled.".to_owned(),
			"Catch geometry is reduced to one tolerance and one guidance error; the arms, tower sway and the booster's swing are not modelled.".to_owned(),
			"Engine failures are not modelled, though real flights have lost engines during boostback (flights 8, 12 and 13) and needed the margin.".to_owned(),
			"The model plans the return efficiently, so it can err in either direction. That is why the propellant margin carries a best case: a result of Breaks means the budget does not close even with the most generous honest choices, and a result of Can't tell means the gap is smaller than the model's own error. The calibration cases (a Falcon 9 return to its launch site and the Super Heavy catches on flights 5, 7 and 8) must come out consistent.".to_owned(),
		],
		formulas: vec![
			Formula::new("m·dv/dt = F_thrust + F_drag − m·g", "Motion of the booster", wikipedia("Equations_of_motion")),
			Formula::new("ṁ = F / (g0·Isp);  Δm = ṁ·t", "Propellant used by a burn", Source::new("Sutton & Biblarz, Rocket Propulsion Elements, 9th ed., ch. 2", "https://www.wiley.com/en-us/Rocket+Propulsion+Elements%2C+9th+Edition-p-9781118753651")),
			Formula::new("d_stop = v² / (2·(T/m − g)) (drag included by simulation)", "Distance a constant-thrust burn needs to stop the booster", Source::new("Blackmore, Autonomous Precision Landing of Space Rockets, The Bridge 46(4), 2016", "https://www.nae.edu/File.aspx?id=159689")),
			Formula::new("v_terminal = √(2·m·g / (ρ·Cd·A))", "Speed at which drag balances weight in a fall", wikipedia("Terminal_velocity")),
		],
	}
}

/// What the booster is and how it flies, fixed for one evaluation.
struct Craft {
	/// Drag coefficient times end-on area, m².
	cda: f64,
	/// How many times more drag the booster has in the coast, falling tilted to the airflow.
	tilt: f64,
	f_e: f64,
	isp_sl: f64,
	isp_vac: f64,
	dry: f64,
	n_bb: f64,
	n_entry: f64,
	entry_time: f64,
	entry_alt: f64,
	/// The most and least total sea-level thrust the landing engines can give, N.
	f_land_max: f64,
	f_land_min: f64,
	/// Thrust over weight the landing burn holds (clamped to what the engines can give).
	tw_land: f64,
	catch_alt: f64,
}

/// How the engines are pushing.
#[derive(Clone, Copy)]
enum Burn {
	Off,
	/// Back toward the pad at `pitch` above the horizon, with this total sea-level thrust.
	Back {
		pitch: f64,
		f_sl: f64,
	},
	/// Directly against the motion with this total sea-level thrust.
	Retro {
		f_sl: f64,
	},
	/// The landing burn: directly against the motion, throttled to hold this thrust-to-weight
	/// within what the landing engines can give. Infinity means all they can give.
	Land {
		tw: f64,
	},
}

/// In-plane state: position x, y; velocity x, y; mass. The Earth's centre is the origin.
type S = [f64; 5];

fn frame(y: &S) -> (f64, f64, f64, f64) {
	let r = (y[0] * y[0] + y[1] * y[1]).sqrt();
	(y[0] / r, y[1] / r, r, atan2(y[0], y[1]))
}

fn altitude(y: &S) -> f64 {
	frame(y).2 - R_EARTH
}

fn ground_x(y: &S) -> f64 {
	frame(y).3 * R_EARTH
}

fn speed(y: &S) -> f64 {
	(y[2] * y[2] + y[3] * y[3]).sqrt()
}

impl Craft {
	/// Thrust at air pressure `p` (Pa) for total sea-level thrust `f_sl`.
	fn thrust(&self, f_sl: f64, p: f64) -> f64 {
		f_sl * (1.0 + (self.isp_vac / self.isp_sl - 1.0) * (1.0 - p / P0))
	}

	fn deriv(&self, burn: Burn, y: &S) -> S {
		let (rx, ry, r, _) = frame(y);
		let (tx, ty) = (ry, -rx);
		let g = MU_EARTH / (r * r);
		let air = at_altitude(r - R_EARTH);
		let v = speed(y);
		let (mut ax, mut ay) = (-g * rx, -g * ry);
		// While the engines push against the airflow the booster is lined up with it, so only
		// its end-on area counts; in the coast it falls tilted and presents more.
		let cda = if matches!(burn, Burn::Retro { .. } | Burn::Land { .. }) {
			self.cda
		} else {
			self.cda * self.tilt
		};
		if v > 0.0 {
			let k = 0.5 * air.density * v * cda / y[4];
			ax -= k * y[2];
			ay -= k * y[3];
		}
		let mut dm = 0.0;
		let has_propellant = y[4] > 0.2 * self.dry;
		match burn {
			Burn::Off => {}
			Burn::Back { pitch, f_sl } => {
				let a = self.thrust(f_sl, air.pressure) / y[4];
				let (c, s) = (cos(pitch), sin(pitch));
				ax += a * (-tx * c + rx * s);
				ay += a * (-ty * c + ry * s);
				if has_propellant {
					dm = -f_sl / (G0 * self.isp_sl);
				}
			}
			Burn::Retro { f_sl } => {
				if v > 1.0e-6 {
					let a = self.thrust(f_sl, air.pressure) / y[4];
					ax -= a * y[2] / v;
					ay -= a * y[3] / v;
				}
				if has_propellant {
					dm = -f_sl / (G0 * self.isp_sl);
				}
			}
			Burn::Land { tw } => {
				// Thrust at this height per unit of sea-level thrust.
				let k = self.thrust(1.0, air.pressure);
				let t_cmd = (tw * y[4] * (MU_EARTH / (R_EARTH * R_EARTH)))
					.clamp(self.f_land_min * k, self.f_land_max * k);
				if v > 1.0e-6 {
					let a = t_cmd / y[4];
					ax -= a * y[2] / v;
					ay -= a * y[3] / v;
				}
				if has_propellant {
					dm = -(t_cmd / k) / (G0 * self.isp_sl);
				}
			}
		}
		[y[2], y[3], ax, ay, dm]
	}

	fn step(&self, burn: Burn, y: &S, dt: f64) -> S {
		rk4::<5>(y, 0.0, dt, &|_, s| self.deriv(burn, s))
	}
}

/// Where the booster is at one moment, for drawing.
type Trace = Vec<(f64, S)>;

fn lerp(a: &S, b: &S, f: f64) -> S {
	let mut o = *a;
	for i in 0..5 {
		o[i] += (b[i] - a[i]) * f;
	}
	o
}

/// The staging state and the burn plan that the search varies.
struct Staging {
	y: S,
	/// Pad-relative ground distance at staging, for reporting only.
	x0: f64,
}

/// Everything one boostback-and-coast produced.
struct Descent {
	burn_prop: f64,
	burn_end: (f64, S),
	entry_prop: f64,
	/// Time from the end of the boostback to the end of the coast, s.
	coast_time: f64,
	apogee: f64,
	/// Farthest ground distance from the pad reached, m (signed along the launch direction).
	x_max: f64,
	/// Strongest slowing by the air, m/s² (SI; the unit shows it in multiples of gravity).
	peak_decel: f64,
	/// The state when the coast ends (at the target height), and the time.
	end: (f64, S),
	/// Coast states below [`LANDING_SEARCH_TOP`], fine steps; empty unless recorded.
	fine: Trace,
	/// The whole path, thinned; empty unless recorded.
	path: Trace,
}

/// Fly the boostback for `t_burn` seconds, then coast (with the entry burn if there is one)
/// down to height `stop_alt`.
fn descend(
	c: &Craft,
	s: &Staging,
	pitch: f64,
	t_burn: f64,
	stop_alt: f64,
	record: bool,
) -> Descent {
	let mut y = s.y;
	let mut t = 0.0;
	let m_start = y[4];
	let mut apogee = altitude(&y);
	let mut x_max = ground_x(&y);
	let mut path: Trace = Vec::new();
	let mut fine: Trace = Vec::new();
	if record {
		path.push((t, y));
	}
	let burn = Burn::Back {
		pitch,
		f_sl: c.n_bb * c.f_e,
	};
	let mut left = t_burn;
	while left > 1e-9 {
		let dt = left.min(1.0);
		y = c.step(burn, &y, dt);
		t += dt;
		left -= dt;
		apogee = apogee.max(altitude(&y));
		x_max = x_max.max(ground_x(&y));
		if record {
			path.push((t, y));
		}
	}
	let burn_prop = m_start - y[4];
	let burn_end = (t, y);
	let t_coast0 = t;
	let mut entry_left = if c.n_entry > 0.0 && c.entry_time > 0.0 {
		Some(c.entry_time)
	} else {
		None
	};
	let mut entry_prop = 0.0;
	let mut entering = false;
	let mut peak_decel = 0.0_f64;
	let mut guard = 0;
	loop {
		let alt = altitude(&y);
		let v = speed(&y);
		let descending = y[2] * y[0] / frame(&y).2 + y[3] * y[1] / frame(&y).2 < 0.0;
		if descending && alt <= c.entry_alt && entry_left.is_some() && !entering {
			entering = true;
		}
		let burn = if entering {
			Burn::Retro {
				f_sl: c.n_entry * c.f_e,
			}
		} else {
			Burn::Off
		};
		let mut dt: f64 = if alt > 40_000.0 {
			2.0
		} else if record && alt < LANDING_SEARCH_TOP {
			0.5
		} else {
			1.0
		};
		if entering {
			dt = dt.min(1.0).min(entry_left.unwrap_or(1.0));
		}
		let m_before = y[4];
		let next = c.step(burn, &y, dt);
		let air = at_altitude(alt);
		peak_decel = peak_decel.max(0.5 * air.density * v * v * c.cda * c.tilt / y[4]);
		if descending && altitude(&next) <= stop_alt && t > t_coast0 + 1.0 {
			let (a0, a1) = (alt, altitude(&next));
			let f = if (a0 - a1).abs() > 1e-9 {
				((a0 - stop_alt) / (a0 - a1)).clamp(0.0, 1.0)
			} else {
				1.0
			};
			let yy = lerp(&y, &next, f);
			t += dt * f;
			entry_prop += if entering { m_before - yy[4] } else { 0.0 };
			if record && alt < LANDING_SEARCH_TOP {
				fine.push((t, yy));
				path.push((t, yy));
			}
			y = yy;
			break;
		}
		if entering {
			entry_prop += m_before - next[4];
			let remaining = entry_left.unwrap_or(0.0) - dt;
			if remaining <= 1e-9 {
				entry_left = None;
				entering = false;
			} else {
				entry_left = Some(remaining);
			}
		}
		y = next;
		t += dt;
		apogee = apogee.max(altitude(&y));
		x_max = x_max.max(ground_x(&y));
		if record {
			if altitude(&y) < LANDING_SEARCH_TOP {
				fine.push((t, y));
			}
			if (path.len() as f64) < 4_000.0 {
				path.push((t, y));
			}
		}
		guard += 1;
		if guard > 20_000 || t > 6_000.0 {
			break;
		}
	}
	Descent {
		burn_prop,
		burn_end,
		entry_prop,
		coast_time: t - t_coast0,
		apogee,
		x_max,
		peak_decel,
		end: (t, y),
		fine,
		path,
	}
}

/// The boostback that ends with the coast over the pad at `stop_alt`, for one thrust angle.
/// `None` when even the longest burn cannot bring the booster back.
fn solve_boostback(c: &Craft, s: &Staging, pitch: f64, stop_alt: f64) -> Option<f64> {
	let miss = |t_b: f64| ground_x(&descend(c, s, pitch, t_b, stop_alt, false).end.1);
	let tol = 10.0;
	let (mut a, mut b) = (0.0_f64, MAX_BURN_TIME);
	let (mut fa, mut fb) = (miss(a), miss(b));
	if fa.abs() <= tol || fa <= 0.0 {
		return Some(a);
	}
	if fb > 0.0 {
		return None;
	}
	// Illinois regula falsi: converges quickly on a smooth, monotone miss.
	let mut side = 0;
	for _ in 0..40 {
		let x = (a * fb - b * fa) / (fb - fa);
		let fx = miss(x);
		if fx.abs() <= tol {
			return Some(x);
		}
		if fx > 0.0 {
			a = x;
			fa = fx;
			if side == 1 {
				fb *= 0.5;
			}
			side = 1;
		} else {
			b = x;
			fb = fx;
			if side == -1 {
				fa *= 0.5;
			}
			side = -1;
		}
		if (b - a).abs() < 1e-4 {
			break;
		}
	}
	Some(0.5 * (a + b))
}

/// One landing burn, started from `y0`.
struct Landing {
	/// Height at which the booster stops (can be below the ground if it would not stop in time), m.
	stop_alt: f64,
	time: f64,
	propellant: f64,
	m_end: f64,
	/// States along the burn, for drawing.
	trace: Trace,
}

fn land_from(c: &Craft, y0: &S, t0: f64, tw: f64, record: bool, dt: f64) -> Landing {
	let burn = Burn::Land { tw };
	let mut y = *y0;
	let mut t = 0.0;
	let mut trace: Trace = Vec::new();
	if record {
		trace.push((t0, y));
	}
	let steps = (500.0 / dt) as usize;
	for _ in 0..steps {
		let v0 = speed(&y);
		let a0 = altitude(&y);
		let next = c.step(burn, &y, dt);
		let v1 = speed(&next);
		let a1 = altitude(&next);
		let radial = (next[2] * next[0] + next[3] * next[1]) / frame(&next).2;
		if v1 <= STOPPED || radial >= 0.0 || v1 > v0 {
			// Stopped, turned upward, or crossed through zero speed within the step.
			let f = if v0 > v1 {
				((v0 - STOPPED) / (v0 - v1)).clamp(0.0, 1.0)
			} else {
				v0 / (v0 + v1).max(1e-9)
			};
			let yy = lerp(&y, &next, f);
			t += dt * f;
			if record {
				trace.push((t0 + t, yy));
			}
			return Landing {
				stop_alt: a0 + (a1 - a0) * f,
				time: t,
				propellant: y0[4] - yy[4],
				m_end: yy[4],
				trace,
			};
		}
		if a1 <= 0.0 {
			// Still moving at the ground: estimate how far below it the booster would stop.
			let a_net = ((v0 - v1) / dt).max(1e-3);
			let below = v1 * v1 / (2.0 * a_net);
			t += dt;
			if record {
				trace.push((t0 + t, next));
			}
			return Landing {
				stop_alt: a1 - below,
				time: t,
				propellant: y0[4] - next[4],
				m_end: next[4],
				trace,
			};
		}
		y = next;
		t += dt;
		if record {
			trace.push((t0 + t, y));
		}
	}
	Landing {
		stop_alt: altitude(&y),
		time: t,
		propellant: y0[4] - y[4],
		m_end: y[4],
		trace,
	}
}

/// Where on the recorded coast the landing burn has to start, and the burn it then flies.
struct Trigger {
	t: f64,
	y: S,
	burn: Landing,
}

/// The latest start from which the burn still stops at the catch height. `None` if even a
/// start at the top of the recorded coast cannot stop in time.
fn find_trigger(c: &Craft, fine: &Trace, tw: f64, fine_steps: bool) -> Option<Trigger> {
	let dt = if fine_steps { 0.25 } else { 0.5 };
	if fine.len() < 2 {
		return None;
	}
	let at = |u: f64| -> (f64, S) {
		let n = fine.len() - 1;
		let pos = (u * n as f64).clamp(0.0, n as f64);
		let i = (pos.floor() as usize).min(n - 1);
		let f = pos - i as f64;
		(
			fine[i].0 + (fine[i + 1].0 - fine[i].0) * f,
			lerp(&fine[i].1, &fine[i + 1].1, f),
		)
	};
	let excess = |u: f64| {
		let (t, y) = at(u);
		land_from(c, &y, t, tw, false, dt).stop_alt - c.catch_alt
	};
	// A start higher up is not always better or worse: scan from the latest start backward for
	// the first one that stops in time, then narrow the edge between it and the one after.
	let scan = 20;
	let mut lo = None;
	for i in (0..=scan).rev() {
		let u = f64::from(i) / f64::from(scan);
		if excess(u) >= 0.0 {
			lo = Some(u);
			break;
		}
	}
	let mut lo = lo?;
	if lo < 1.0 {
		let mut hi = (lo + 1.0 / f64::from(scan)).min(1.0);
		for _ in 0..14 {
			let mid = 0.5 * (lo + hi);
			if excess(mid) >= 0.0 {
				lo = mid;
			} else {
				hi = mid;
			}
		}
	}
	let (t, y) = at(lo);
	Some(Trigger {
		t,
		y,
		burn: land_from(c, &y, t, tw, fine_steps, 0.25),
	})
}

/// The landing burn plan: the gentlest burn, at or above the usual thrust-to-weight, that still
/// starts no higher than [`LANDING_BURN_CEILING`]. Returns the trigger and the thrust-to-weight used.
fn plan_landing(c: &Craft, fine: &Trace, fine_steps: bool) -> (Option<Trigger>, f64) {
	let usual = find_trigger(c, fine, c.tw_land, fine_steps);
	let low_enough = |t: &Option<Trigger>| {
		t.as_ref()
			.is_some_and(|t| altitude(&t.y) <= LANDING_BURN_CEILING)
	};
	if low_enough(&usual) {
		return (usual, c.tw_land);
	}
	// Too gentle a burn would have to start high, in thin air. Use as little more thrust as it takes.
	let Some(full) = find_trigger(c, fine, f64::INFINITY, fine_steps)
		.filter(|t| altitude(&t.y) <= LANDING_BURN_CEILING)
	else {
		return (usual, c.tw_land);
	};
	let (mut lo, mut hi) = (ln(c.tw_land), ln(1.0e3));
	for _ in 0..8 {
		let mid = 0.5 * (lo + hi);
		if low_enough(&find_trigger(c, fine, exp(mid), false)) {
			hi = mid;
		} else {
			lo = mid;
		}
	}
	let tw = exp(hi);
	match find_trigger(c, fine, tw, fine_steps) {
		Some(t) if altitude(&t.y) <= LANDING_BURN_CEILING => (Some(t), tw),
		_ => (Some(full), f64::INFINITY),
	}
}

/// A complete plan for one thrust angle.
struct Plan {
	pitch: f64,
	t_burn: f64,
	descent: Descent,
	trigger: Option<Trigger>,
	/// The landing thrust-to-weight the plan ended up using.
	tw_used: f64,
}

/// Propellant of the boostback, the entry burn and the landing burn for one thrust angle, used
/// by the search. `None` when the booster cannot get back, or cannot stop before the ground.
fn boostback_cost(c: &Craft, s: &Staging, pitch: f64, aim: f64) -> Option<f64> {
	let t_b = solve_boostback(c, s, pitch, aim)?;
	let d = descend(c, s, pitch, t_b, c.catch_alt, true);
	let landing = find_trigger(c, &d.fine, c.tw_land, false)?;
	Some(d.burn_prop + d.entry_prop + landing.burn.propellant)
}

/// The thrust angle with the least boostback propellant, by golden-section search.
fn best_pitch(c: &Craft, s: &Staging, stop_alt: f64) -> Option<f64> {
	let cost = |p: f64| boostback_cost(c, s, p, stop_alt).unwrap_or(f64::INFINITY);
	let phi = 0.618_033_988_749_895;
	let (mut a, mut b) = (MIN_PITCH, MAX_PITCH);
	let mut x1 = b - phi * (b - a);
	let mut x2 = a + phi * (b - a);
	let (mut f1, mut f2) = (cost(x1), cost(x2));
	for _ in 0..7 {
		if f1 <= f2 {
			b = x2;
			x2 = x1;
			f2 = f1;
			x1 = b - phi * (b - a);
			f1 = cost(x1);
		} else {
			a = x1;
			x1 = x2;
			f1 = f2;
			x2 = a + phi * (b - a);
			f2 = cost(x2);
		}
	}
	let best = 0.5 * (a + b);
	// The flat burn is the edge of the search: keep it if it is as good.
	let (c0, cb) = (cost(0.0), cost(best));
	if c0.is_infinite() && cb.is_infinite() {
		// Nothing lands. Report the flat burn, if it gets back at all, so the finding can say why.
		return solve_boostback(c, s, 0.0, stop_alt)
			.map(|_| 0.0)
			.or_else(|| solve_boostback(c, s, best, stop_alt).map(|_| best));
	}
	// A loft also raises the highest point of the flight, which the model does not price (heating,
	// range safety), so it is only used when it saves a meaningful share of the propellant.
	Some(if c0 <= cb * (1.0 + LOFT_MUST_SAVE) {
		0.0
	} else {
		best
	})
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
	let (n_entry, entry_time) = (r.v("entry_burn_engines").round(), r.v("entry_burn_time"));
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
	let c = Craft {
		cda: cd * PI * diameter * diameter / 4.0,
		tilt: r.v("descent_drag_area_factor"),
		f_e,
		isp_sl,
		isp_vac,
		dry,
		n_bb,
		n_entry,
		entry_time,
		entry_alt: r.v("entry_burn_altitude"),
		f_land_max: n_max * f_e,
		f_land_min: n_min * f_min * f_e,
		tw_land: r.v("landing_thrust_to_weight"),
		catch_alt,
	};
	let phi0 = x0 / R_EARTH;
	let r0 = R_EARTH + h0;
	let (rx, ry) = (sin(phi0), cos(phi0));
	let (tx, ty) = (ry, -rx);
	let (v_h0, v_up0) = (v0 * cos(gamma0), v0 * sin(gamma0));
	let staging = Staging {
		y: [
			r0 * rx,
			r0 * ry,
			tx * v_h0 + rx * v_up0,
			ty * v_h0 + ry * v_up0,
			dry + prop_avail,
		],
		x0,
	};
	let tw_land = c.tw_land;
	let search = r.v("boostback_pitch_search") >= 0.5;
	let fixed_pitch = r.v("boostback_pitch");

	// The landing burn starts where the coast has dropped to a height that depends only a little on
	// the boostback. Fly a pilot boostback to find roughly where, search for the thrust angle aimed at
	// that height, then re-aim the burn at the height the landing really starts until they agree.
	let pilot_pitch = rad(25.0);
	let fixed = (!search).then_some(fixed_pitch);
	let mut aim = catch_alt + 4_000.0;
	let mut pitch = fixed.unwrap_or(pilot_pitch);
	let mut plan: Option<Plan> = None;
	let mut reachable = true;
	for pass in 0..4 {
		if pass == 0 && fixed.is_none() && solve_boostback(&c, &staging, pitch, aim).is_none() {
			// The pilot angle cannot get back; the flat burn is the next best thing to try.
			pitch = 0.0;
		} else if pass == 1 && fixed.is_none() {
			if let Some(p) = best_pitch(&c, &staging, aim) {
				pitch = p;
			} else {
				reachable = false;
				break;
			}
		}
		let Some(t_b) = solve_boostback(&c, &staging, pitch, aim) else {
			reachable = false;
			break;
		};
		let descent = descend(&c, &staging, pitch, t_b, catch_alt, true);
		let (trigger, _) = plan_landing(&c, &descent.fine, false);
		let h_trig = trigger.as_ref().map(|t| altitude(&t.y));
		let settled = h_trig.is_none_or(|h| (h - aim).abs() < 150.0);
		if (settled && pass >= 1) || pass == 3 {
			let (trigger, tw_used) = plan_landing(&c, &descent.fine, true);
			plan = Some(Plan {
				pitch,
				t_burn: t_b,
				descent,
				trigger,
				tw_used,
			});
			break;
		}
		if let Some(h) = h_trig {
			aim = h.max(catch_alt + 50.0);
		}
	}
	let mut b = FindingBuilder::new(InstrumentId::BoosterReturn, &spec().claim);
	let g_land = MU_EARTH / (R_EARTH * R_EARTH);
	let t_used = c.f_land_max;
	let t_min = n_min * f_min * f_e;

	let Some(plan) = plan.filter(|_| reachable) else {
		b.margin(Margin::new(
			"Getting back to the pad within the longest boostback the engines can fly",
			1.0,
			0.0,
			Unit::Ratio,
		));
		let summary = move |_v: Verdict, _m: &[Margin]| {
			format!(
				"Even a boostback of {} would not bring the booster back to the pad from {} downrange, so the return does not work with these numbers.",
				Unit::Second.show(MAX_BURN_TIME),
				Unit::Kilometre.show(x0)
			)
		};
		return Ok(b.finish(summary, limits, r));
	};
	let Plan {
		pitch,
		t_burn,
		descent,
		trigger,
		tw_used,
	} = plan;

	// Landing: the trigger found for the usual thrust, and for the best case.
	let (stopped_in_time, trig_t, trig_y, land) = if let Some(t) = trigger {
		(true, t.t, t.y, t.burn)
	} else {
		let y = descent.end.1;
		(
			false,
			descent.end.0,
			y,
			land_from(&c, &y, descent.end.0, tw_used, true, 0.25),
		)
	};
	let best_land = find_trigger(&c, &descent.fine, f64::INFINITY, false).map(|t| t.burn);
	let h_trig = altitude(&trig_y);
	let v_trig = speed(&trig_y);
	let m_trig = trig_y[4];
	let weight_start = m_trig * g_land;
	let hover_prop = |m_after: f64| m_after * g_land / (G0 * isp_sl) * hover_t;

	let bb_prop = descent.burn_prop;
	let prop_land = land.propellant;
	let hover = hover_prop(land.m_end);
	let required =
		(bb_prop * (1.0 + ineff) + descent.entry_prop + prop_land + hover) * (1.0 + reserve);
	let required_best = best_land.as_ref().map_or(required, |l| {
		bb_prop + descent.entry_prop + l.propellant + hover_prop(l.m_end)
	});
	// A usual landing that cannot stop in time has no propellant figure of its own: the best case is the floor.
	let required = if stopped_in_time {
		required
	} else {
		required.max(required_best)
	};
	let used_before_hover = bb_prop * (1.0 + ineff) + descent.entry_prop + prop_land;
	let left = (prop_avail - used_before_hover - hover).max(0.0);
	let m_end = dry + left;
	let weight_end = m_end * g_land;
	let x_trig = ground_x(&trig_y);
	let boostback_dv = {
		let (_, ye) = descent.burn_end;
		let dvx = ye[2] - staging.y[2];
		let dvy = ye[3] - staging.y[3];
		(dvx * dvx + dvy * dvy).sqrt()
	};
	let return_speed = {
		let (_, ye) = descent.burn_end;
		let (rx, ry, ..) = frame(&ye);
		-(ye[2] * ry - ye[3] * rx)
	};

	b.margin(
		Margin::new(
			"Propellant needed for boostback, landing and hover against what is left",
			required,
			prop_avail,
			Unit::Tonne,
		)
		.with_best_case(required_best, Unit::Tonne),
	);
	b.margin(Margin::new(
		"Weight at the start of the landing burn against the thrust held in hand",
		weight_start,
		t_used,
		Unit::MegaNewton,
	));
	if hover_t > 0.0 {
		b.margin(
			Margin::new(
				"Lowest thrust the engines can hold against the booster's weight at the catch",
				t_min,
				weight_end,
				Unit::MegaNewton,
			)
			.with_best_case(t_min * (1.0 - THROTTLE_FLOOR_TRUST), Unit::MegaNewton),
		);
	}
	b.margin(Margin::new(
		"Three times the typical miss against the catch tolerance",
		3.0 * sigma,
		tol,
		Unit::Metre,
	));
	if !stopped_in_time {
		b.margin(
			Margin::new(
				"Stopping before the ground with the landing thrust held in hand",
				1.0,
				0.0,
				Unit::Ratio,
			)
			.with_best_case(if best_land.is_some() { 0.0 } else { 1.0 }, Unit::Ratio),
		);
	}

	b.fact(Fact::new(
		"boostback_delta_v",
		"Speed change of the boostback burn",
		boostback_dv,
		Unit::MetrePerSecond,
	));
	b.fact(Fact::new(
		"return_speed",
		"Speed back toward the pad after boostback",
		return_speed,
		Unit::MetrePerSecond,
	));
	b.fact(Fact::new(
		"boostback_pitch",
		"Angle above the horizon the boostback pushes at (chosen by search)",
		pitch,
		Unit::Radian,
	));
	b.fact(Fact::new(
		"boostback_burn_time",
		"Length of the boostback burn",
		t_burn,
		Unit::Second,
	));
	b.fact(Fact::new(
		"boostback_propellant",
		"Propellant used by boostback (with losses)",
		bb_prop * (1.0 + ineff),
		Unit::Tonne,
	));
	b.fact(Fact::new(
		"entry_burn_propellant",
		"Propellant used by the entry burn",
		descent.entry_prop,
		Unit::Tonne,
	));
	b.fact(Fact::new(
		"apogee_altitude",
		"Highest point of the return",
		descent.apogee,
		Unit::Kilometre,
	));
	b.fact(Fact::new(
		"max_downrange",
		"Farthest the booster gets from the pad",
		descent.x_max.max(x0),
		Unit::Kilometre,
	));
	b.fact(Fact::new(
		"coast_time",
		"Time falling back after boostback",
		descent.coast_time,
		Unit::Second,
	));
	b.fact(Fact::new(
		"peak_air_deceleration",
		"Strongest slowing by the air, in multiples of gravity",
		descent.peak_decel,
		Unit::GForce,
	));
	b.fact(Fact::new(
		"landing_burn_altitude",
		"Height at which the landing burn must start",
		h_trig,
		Unit::Kilometre,
	));
	b.fact(Fact::new(
		"landing_burn_speed",
		"Speed when the landing burn must start",
		v_trig,
		Unit::MetrePerSecond,
	));
	b.fact(Fact::new(
		"landing_burn_distance",
		"Height the landing burn covers to stop the booster",
		(h_trig - land.stop_alt).max(0.0),
		Unit::Metre,
	));
	b.fact(Fact::new(
		"landing_burn_time",
		"Length of the landing burn",
		land.time,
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
		hover,
		Unit::Tonne,
	));
	b.fact(Fact::new(
		"propellant_required",
		"Propellant needed in total, with reserve",
		required,
		Unit::Tonne,
	));
	b.fact(Fact::new(
		"propellant_required_best_case",
		"Propellant needed in the best case",
		required_best,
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
		t_used / weight_start,
		Unit::Ratio,
	));
	b.fact(Fact::new(
		"hover_thrust_to_weight_floor",
		"Lowest holdable thrust over weight at the catch (needs to be under 1 to hover)",
		t_min / weight_end,
		Unit::Ratio,
	));
	b.fact(Fact::new(
		"landing_burn_thrust_to_weight_used",
		"Thrust over weight the landing burn was planned with",
		if tw_used.is_finite() {
			tw_used
		} else {
			f64::from(u16::MAX)
		},
		Unit::Ratio,
	));
	b.fact(Fact::new(
		"miss_at_landing_burn_start",
		"Distance from the pad when the landing burn starts",
		x_trig,
		Unit::Metre,
	));

	b.assume(None, &format!("The booster pushes back and up at {} above the horizon (the angle that uses least propellant), falls tail-first through the air, and burns directly against its motion to stop at the catch point.", Unit::Radian.show(pitch)));
	b.assume(
		Some("landing_engines_max"),
		&format!(
			"{} engines light for the landing burn, which pushes with {} times the booster's weight (within what the engines give) and starts as late as that allows.",
			crate::unit::sig4(n_max),
			crate::unit::sig4(tw_land)
		),
	);
	if n_entry > 0.0 && entry_time > 0.0 {
		b.assume(
			Some("entry_burn_time"),
			&format!(
				"{} engines relight for {} on the way down.",
				crate::unit::sig4(n_entry),
				Unit::Second.show(entry_time)
			),
		);
	}
	b.assume(None, "No wind, and no engines fail.");
	b.assume(None, "The best case (used to decide between Breaks and Can't tell) flies the landing burn at the engines' full thrust (the harshest burn they can fly) and takes no allowance for losses or reserve.");

	b.difficulty("Turning around", "After separation the booster is moving away from the pad at over a kilometre per second. Reversing that takes a long engine burn and a large share of the propellant (boostback).", bb_prop);
	b.difficulty("Stopping in time", "Falling fast, the booster needs to light its engines at the last possible height and stop exactly at the catch point (a suicide burn): too early wastes propellant, too late is a crash.", prop_land.min(1.0e7) + 0.0);
	b.difficulty("Hovering", "The booster is far lighter at the end than its engines were designed to lift. Engines cannot be turned down to nothing, so the booster must be heavy enough, or use few enough engines, to be able to hover.", hover + 10_000.0 * t_min / weight_end.max(1.0));
	b.difficulty("Hitting the catch point", "The arms can only catch the booster if it ends up within about a metre of the right place and moving gently, despite wind and tower sway.", 20_000.0 * (3.0 * sigma / tol).min(2.0));

	// Geometry along the launch azimuth, flipped back toward the pad by the sign of the ground distance.
	let to_geo = |x: f64, h: f64, t: f64| {
		let (la, lo) = destination(lat0, lon0, azimuth, x);
		GeoPoint::from_rad(la, lo, h, t)
	};
	let mut pts: Vec<GeoPoint> = descent
		.path
		.iter()
		.map(|(t, y)| to_geo(ground_x(y), altitude(y).max(0.0), *t))
		.collect();
	let t_land0 = trig_t;
	pts.extend(
		land.trace
			.iter()
			.map(|(t, y)| to_geo(ground_x(y), altitude(y).max(0.0), *t)),
	);
	b.geometry.paths.push(Path {
		role: GeometryRole::Return,
		label: "Booster return (boostback, fall, landing burn)".to_owned(),
		points: thin(pts, 300),
	});
	b.geometry.points.push(Marker {
		role: GeometryRole::Event,
		label: "Staging: the ship separates".to_owned(),
		at: to_geo(staging.x0, h0, 0.0),
	});
	b.geometry.points.push(Marker {
		role: GeometryRole::Event,
		label: "Boostback ends".to_owned(),
		at: to_geo(
			ground_x(&descent.burn_end.1),
			altitude(&descent.burn_end.1),
			descent.burn_end.0,
		),
	});
	b.geometry.points.push(Marker {
		role: GeometryRole::Event,
		label: "Landing burn starts".to_owned(),
		at: to_geo(x_trig, h_trig, t_land0),
	});
	b.geometry.points.push(Marker {
		role: GeometryRole::Place,
		label: "Catch point on the tower".to_owned(),
		at: GeoPoint::from_rad(lat0, lon0, catch_alt, t_land0 + land.time),
	});

	let margin_note = move |m: &[Margin]| {
		m.first()
			.map(|t| t.label.to_lowercase())
			.unwrap_or_default()
	};
	let summary = move |verdict: Verdict, m: &[Margin]| {
		let core = format!(
			"The return needs a boostback of {} (pushing {} above the horizon), a landing burn starting {} up at {}, and about {} of propellant in total against the {} left at staging",
			Unit::MetrePerSecond.show(boostback_dv),
			Unit::Radian.show(pitch),
			Unit::Kilometre.show(h_trig),
			Unit::MetrePerSecond.show(v_trig),
			Unit::Tonne.show(required),
			Unit::Tonne.show(prop_avail)
		);
		match verdict {
			Verdict::Holds => format!("{core}; every part has room to spare."),
			Verdict::Strained => {
				format!(
					"{core}; it works only near the edge, tightest on: {}.",
					margin_note(m)
				)
			}
			Verdict::Breaks => {
				let best = if m.first().is_some_and(|t| t.best_case_required.is_some()) {
					format!(
						", even in the best case ({} of propellant if it is the propellant)",
						Unit::Tonne.show(required_best)
					)
				} else {
					String::new()
				};
				format!(
					"{core}; it does not add up{best}, because of: {}.",
					margin_note(m)
				)
			}
			Verdict::CantTell => {
				if required > prop_avail {
					format!(
						"{core}. With the most generous honest choices (full landing thrust, no allowance for losses or reserve) it needs {}, which fits; so the gap is smaller than this model's own error, and it cannot say whether the return closes.",
						Unit::Tonne.show(required_best)
					)
				} else {
					"The return could not be judged from these values.".to_owned()
				}
			}
		}
	};
	Ok(b.finish(summary, limits, r))
}
