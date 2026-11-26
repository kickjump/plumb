//! `launch.ascent`: a numerical flight from the pad to orbit over a rotating spherical Earth.
//!
//! # Model
//!
//! * Three-dimensional motion in a non-rotating frame centred on the Earth, integrated with
//!   fourth-order Runge–Kutta (Press et al., *Numerical Recipes*, 3rd ed., §17.1) at a fixed
//!   0.25 s step, shortened to land exactly on engine cut-off and on stage burn-out.
//! * Gravity `−μ r / |r|³` (a point mass; Earth's bulge is ignored).
//! * Air is the 1976 U.S. Standard Atmosphere ([`crate::atmosphere`]) turning with the Earth, no wind.
//!   Drag is `½ ρ v² Cd(M) A`, with a drag coefficient that peaks near the speed of sound
//!   (the shape of the curve follows published rocket drag data, e.g. Saturn V and Falcon 9 trajectories
//!   in Humble, *Space Propulsion Analysis and Design*, ch. 4, scaled by an input).
//! * Thrust falls with outside pressure: `F = F_vac − ṁ·g0·(Isp_vac − Isp_sl)·p/p0`, with a
//!   constant mass flow `ṁ = F_vac / (g0·Isp_vac)` (Sutton & Biblarz, *Rocket Propulsion Elements*, ch. 3).
//! * **Pitch programme.** The first stage rises straight up for `vertical_rise_time`, then follows a
//!   *flight-path-angle schedule*: the angle of its path above the horizon falls smoothly from 90° to
//!   `final_climb_angle` over the rest of the first-stage burn (`γ = γ_f + (90° − γ_f)(1 − s)^1.5`,
//!   where `s` is the fraction of the remaining burn done). The thrust is tilted to steer the path onto
//!   the schedule, never more than a small angle off the airflow (less while the air pushes hard).
//!   Upper stages steer to hold the target altitude: they command the vertical acceleration that
//!   brings the climb rate smoothly to zero at that height and put all remaining thrust sideways.
//! * Upper-stage engines cut off the moment the path's lowest and highest points both reach the
//!   target orbit (found by bisection inside the step), on a path that stays bound to the Earth.
//! * **What counts as reaching the target orbit.** Judged from the orbit the flight actually ends
//!   on, by its two extremes: a bound path (negative energy) whose lowest point is at least
//!   `ORBIT_TOLERANCE` (2 km) short of the target's lowest height or better, whose highest point is at
//!   least that close to the target's highest height or better, and whose lowest point is above the
//!   ground. An escape path (energy of zero or more) and a path that meets the ground are never
//!   success, however much energy they carry. A flight that ends on one of those, or never finishes,
//!   is *Can't tell* unless it also falls short of the propellant it needs, which is *Breaks*: the
//!   steering recipe cannot say what a better-flown vehicle could do.
//! * A rocket that cannot lift itself stays on the pad, burning propellant, until it is light enough.
//! * **Re-planned steering.** The two numbers of the pitch programme (`vertical_rise_time` and
//!   `final_climb_angle`) are *starting values*. Unless `steering_search` is switched off, each
//!   evaluation first searches for the plan that needs the least propellant for these exact inputs
//!   (`plan_steering`: a scan of six climb angles, then a nine-step pattern search), so that a
//!   push on thrust or mass shows what the vehicle could do, not what a plan tuned for the nominal
//!   numbers does. The search is deterministic and never returns a plan worse than the one it started from.
//!
//! The model is a budget-level trajectory, not flight software: real vehicles use closed-loop
//! guidance tuned to each flight.

use core::cell::Cell;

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
use crate::geo::distance;
use crate::geo::thin;
use crate::input::InputSpec;
use crate::input::Resolved;
use crate::input::Source;
use crate::instrument::Formula;
use crate::instrument::InstrumentId;
use crate::instrument::InstrumentSpec;
use crate::instruments::launch_delta_v::energy_floor;
use crate::instruments::orbit_state::conic;
use crate::instruments::place_inputs;
use crate::instruments::stages::Stage;
use crate::instruments::stages::read_stages;
use crate::instruments::stages::stage_budget;
use crate::instruments::stages::stage_inputs;
use crate::instruments::wikipedia;
use crate::math::G0;
use crate::math::MU_EARTH;
use crate::math::OMEGA_EARTH;
use crate::math::PI;
use crate::math::R_EARTH;
use crate::math::Vec3;
use crate::math::asin;
use crate::math::atan2;
use crate::math::clamp;
use crate::math::cos;
use crate::math::exp;
use crate::math::interp;
use crate::math::rad;
use crate::math::rk4;
use crate::math::sin;
use crate::math::sqrt;
use crate::math::vis_viva;
use crate::unit::Unit;
use crate::unit::pct;
use crate::vehicles::falcon_9_block_5;

/// Integration step, s.
const DT: f64 = 0.25;
/// How far short of the target's lowest or highest height the orbit the flight ends on may fall and
/// still count as reaching it, m. About the accuracy this integration supports: refining the time step
/// moves the cut-off apogee by about 2 km (the review of the engine measured 1.8 km).
const ORBIT_TOLERANCE: f64 = 2_000.0;
/// Longest flight simulated, s.
const MAX_TIME: f64 = 2400.0;
/// Vertical deceleration the upper-stage altitude capture aims for, m/s².
const CAPTURE_DECEL: f64 = 4.0;
/// Time constant with which the upper stage follows its commanded climb rate, s.
const CAPTURE_TAU: f64 = 8.0;

/// Drag-coefficient multiplier against Mach number: flat subsonic, a transonic peak, then falling.
const CD_CURVE: [(f64, f64); 8] = [
	(0.0, 1.0),
	(0.8, 1.0),
	(1.05, 1.75),
	(1.5, 1.45),
	(2.5, 1.05),
	(4.0, 0.85),
	(8.0, 0.75),
	(20.0, 0.7),
];

pub(crate) fn spec() -> InstrumentSpec {
	let f9 = falcon_9_block_5();
	let pay = f9
		.values
		.iter()
		.find(|v| v.key == "payload_mass")
		.map_or((0.0, 0.0, 0.0), |v| {
			(v.span.low, v.span.likely, v.span.high)
		});
	let diam = f9
		.values
		.iter()
		.find(|v| v.key == "diameter")
		.map_or((3.66, 3.66, 3.66), |v| {
			(v.span.low, v.span.likely, v.span.high)
		});
	let cd = f9
		.values
		.iter()
		.find(|v| v.key == "drag_coefficient")
		.map_or((0.25, 0.3, 0.45), |v| {
			(v.span.low, v.span.likely, v.span.high)
		});
	let mut inputs = vec![
		InputSpec::quantity(
			"payload_mass",
			"Payload mass",
			Unit::Tonne,
			(0.0, 1.0e8),
			pay,
		)
		.help("The mass of what the rocket carries into orbit, not counting the rocket itself.")
		.source(wikipedia("Falcon_9_Block_5")),
	];
	inputs.extend(stage_inputs(true));
	inputs.extend([
		InputSpec::quantity("diameter", "Width of the rocket", Unit::Metre, (0.1, 30.0), diam).help("The widest part of the rocket. It sets the area the air pushes against.").source(wikipedia("Falcon_9_Block_5")),
		InputSpec::quantity("drag_coefficient", "How much the air resists the rocket", Unit::Ratio, (0.05, 2.0), cd)
			.help("The drag coefficient: a number for how streamlined the shape is (lower is slipperier). It changes with speed; this is its value at low speed, and the engine raises it near the speed of sound.")
			.source(Source::note("Modelling estimate; not published for any of the vehicles")),
		InputSpec::setting("launch_azimuth", "Launch direction", Unit::Radian, (0.0, crate::math::TAU), PI / 2.0)
			.help("The compass direction the rocket heads after lifting off, clockwise from north: 90° is due east, which borrows the most from the Earth's spin."),
		InputSpec::setting("target_perigee_altitude", "Target orbit: lowest height", Unit::Kilometre, (0.0, 1.0e8), 200e3).help("The height of the target orbit's lowest point above the sea (perigee)."),
		InputSpec::setting("target_apogee_altitude", "Target orbit: highest height", Unit::Kilometre, (0.0, 1.0e8), 200e3).help("The height of the target orbit's highest point above the sea (apogee)."),
		InputSpec::quantity("vertical_rise_time", "Time rising straight up", Unit::Second, (0.0, 60.0), (5.0, 9.0, 15.0)).help("A rocket climbs straight up for a few seconds to clear the tower and the thickest air before tipping over. The starting value of the steering search (the plan is re-planned unless the search is switched off).").source(Source::note("Typical of Falcon 9 and Saturn V launch timelines")),
		InputSpec::setting("propellant_at_staging", "Propellant kept in the first stage", Unit::Tonne, (0.0, 1.0e7), 0.0).help("Propellant deliberately not burned by the first stage, kept for flying it back (a booster that returns to the pad must keep some). Zero means the stage burns everything."),
		InputSpec::quantity("final_climb_angle", "Climb angle when the first stage burns out", Unit::Radian, (0.1, 1.5), (rad(15.0), rad(28.0), rad(45.0))).help("The steering plan tips the rocket over smoothly so that its path is this far above the horizon when the first stage runs out (the flight-path angle). Lower means a flatter, faster-sideways climb. The starting value of the steering search.").source(Source::note("Modelling choice; real first stages end at roughly 20 to 40 degrees")),
		InputSpec::setting("steering_search", "Re-plan the steering for these numbers", Unit::Flag, (0.0, 1.0), 1.0).help("1 means the instrument searches for the steering plan (rise time and final climb angle) that needs the least propellant for the inputs you gave, so that pushing thrust or mass shows what the vehicle could do, not what a plan tuned for other numbers does. 0 means it flies exactly the plan given by the two inputs above."),
		InputSpec::quantity("staging_delay", "Gap between stages", Unit::Second, (0.0, 30.0), (1.0, 3.0, 8.0)).help("Time between the first stage cutting off and the next stage's engines lighting, during which the vehicle just coasts.").source(Source::note("Modelling estimate; real vehicles use roughly one to eight seconds")),
	]);
	inputs.extend(place_inputs("launch", "Launch site", 28.5, -80.6));
	InstrumentSpec {
		id: InstrumentId::LaunchAscent,
		title: "Fly the ascent".to_owned(),
		question: "If the rocket is flown with a simple steering plan, does it reach the target orbit, and what happens along the way: how hard does the air push, where does it stage, how fast is it going at cut-off?".to_owned(),
		claim: "The vehicle reaches the target orbit with its propellant, flown with a simple steering plan.".to_owned(),
		inputs,
		limits: vec![
			"The steering plan is a simple recipe whose two numbers are searched for each evaluation, not the closed-loop guidance real rockets fly; a real flight can do slightly better or worse, so a result near the edge says little.".to_owned(),
			"Earth is a perfect sphere with a point-mass gravity field; the real bulge changes gravity by 0.5% and shifts the orbit slightly.".to_owned(),
			"There is no wind, weather or seasonal change of air density.".to_owned(),
			"Thrust follows a fixed mass flow and a simple loss of efficiency in thick air; engine start-up, shut-down ramps, throttling, and boil-off are ignored.".to_owned(),
			"Drag uses one assumed curve against speed, scaled by an input; the payload fairing and any strap-on boosters are not modelled separately.".to_owned(),
			"Each stage is one lump with one thrust and one efficiency; the first stage burns all its propellant except any reserve you ask it to keep back for landing.".to_owned(),
				"The orbit the flight ends on is judged against the two heights asked for; the steering recipe cannot shed energy, so a vehicle with far more than the orbit needs can end on an escape path, which this check reports as unable to tell, not as success.".to_owned(),
			"Structural and heating limits are not checked; maximum air pressure is reported but not judged.".to_owned(),
		],
		formulas: vec![
			Formula::new("dv/dt = −μ r/|r|³ + (F_thrust + F_drag)/m", "Motion over a spherical Earth", Source::new("Vallado, Fundamentals of Astrodynamics and Applications, 4th ed., ch. 2 and 11", "https://celestrak.org/software/vallado-sw.php")),
			Formula::new("F = F_vac − ṁ·g0·(Isp_vac − Isp_sl)·p/p0", "Engine thrust in air", Source::new("Sutton & Biblarz, Rocket Propulsion Elements, 9th ed., ch. 3", "https://www.wiley.com/en-us/Rocket+Propulsion+Elements%2C+9th+Edition-p-9781118753651")),
			Formula::new("D = ½·ρ·v²·Cd·A", "Drag", wikipedia("Drag_equation")),
			Formula::new("q = ½·ρ·v²", "Dynamic pressure (the push of the air on the rocket); its peak is called max Q", wikipedia("Max_Q")),
		],
	}
}

/// Everything fixed for one flight.
struct Flight<'a> {
	dt: f64,
	stages: &'a [Stage],
	cd0: f64,
	area: f64,
	azimuth: f64,
	vertical: f64,
	final_angle: f64,
	burn1: f64,
	liftoff: Cell<f64>,
	hold_alt: f64,
}

type State = [f64; 7];

fn pos(y: &State) -> Vec3 {
	Vec3::new(y[0], y[1], y[2])
}
fn vel(y: &State) -> Vec3 {
	Vec3::new(y[3], y[4], y[5])
}
fn spin() -> Vec3 {
	Vec3::new(0.0, 0.0, OMEGA_EARTH)
}

fn stage_thrust(s: &Stage, pressure_ratio: f64) -> (f64, f64) {
	let mdot = s.thrust_vac / (G0 * s.isp_vac);
	let thrust = (s.thrust_vac - mdot * G0 * (s.isp_vac - s.isp_sl) * pressure_ratio).max(0.0);
	(thrust, mdot)
}

impl Flight<'_> {
	/// Direction the thrust points.
	fn direction(&self, stage: usize, t: f64, y: &State, thrust_accel: f64) -> Vec3 {
		let r = pos(y);
		let r_hat = r.unit();
		let east = Vec3::new(0.0, 0.0, 1.0).cross(r_hat).unit();
		let north = r_hat.cross(east);
		let az_dir = east * sin(self.azimuth) + north * cos(self.azimuth);
		if stage == 0 {
			let t_rel = t - self.liftoff.get();
			if t_rel < self.vertical {
				return r_hat;
			}
			let v_rel = vel(y) - spin().cross(r);
			let speed = v_rel.norm();
			let v_up = v_rel.dot(r_hat);
			let v_h_vec = v_rel - r_hat * v_up;
			let h_dir = if v_h_vec.norm() > 1.0 {
				v_h_vec.unit()
			} else {
				az_dir
			};
			let gamma = if speed > 5.0 {
				atan2(v_up, v_h_vec.norm())
			} else {
				PI / 2.0
			};
			let s =
				((t_rel - self.vertical) / (self.burn1 - self.vertical).max(1.0)).clamp(0.0, 1.0);
			let cmd =
				self.final_angle + (PI / 2.0 - self.final_angle) * crate::math::powf(1.0 - s, 1.5);
			let q = 0.5 * at_altitude(r.norm() - R_EARTH).density * speed * speed;
			let max_aoa = rad(20.0) / (1.0 + q / 4_000.0);
			let thrust_angle =
				clamp(cmd + 3.0 * (cmd - gamma), gamma - max_aoa, gamma + max_aoa).min(PI / 2.0);
			return (h_dir * cos(thrust_angle) + r_hat * sin(thrust_angle)).unit();
		}
		// Upper stage: capture the target altitude.
		let v = vel(y);
		let v_up = v.dot(r_hat);
		let v_h_vec = v - r_hat * v_up;
		let v_h = v_h_vec.norm();
		let h_dir = if v_h > 10.0 { v_h_vec.unit() } else { az_dir };
		let h = r.norm() - R_EARTH;
		let dh = self.hold_alt - h;
		let sign = if dh >= 0.0 { 1.0 } else { -1.0 };
		let cmd = if dh.abs() < 100.0 {
			dh * sqrt(2.0 * CAPTURE_DECEL * 100.0) / 100.0
		} else {
			sign * sqrt(2.0 * CAPTURE_DECEL * dh.abs())
		};
		let a_v = (cmd - v_up) / CAPTURE_TAU;
		let g_eff = MU_EARTH / (r.norm() * r.norm()) - v_h * v_h / r.norm();
		let s = clamp((a_v + g_eff) / thrust_accel.max(1e-6), -0.5, 1.0);
		let c = sqrt((1.0 - s * s).max(0.0));
		(h_dir * c + r_hat * s).unit()
	}

	/// Time derivative of the state for the given stage; `burning` says whether the engine is lit.
	fn derivative(&self, stage: usize, burning: bool, t: f64, y: &State) -> State {
		let r = pos(y);
		let rn = r.norm();
		let v = vel(y);
		let m = y[6];
		let alt = rn - R_EARTH;
		let air = at_altitude(alt);
		let mut acc = r * (-MU_EARTH / (rn * rn * rn));
		let v_rel = v - spin().cross(r);
		let speed = v_rel.norm();
		if speed > 0.0 && air.density > 0.0 {
			let mach = speed / air.sound_speed;
			let cd = self.cd0 * interp(&CD_CURVE, mach);
			acc = acc - v_rel * (0.5 * air.density * speed * cd * self.area / m);
		}
		let mut dm = 0.0;
		if burning {
			let s = &self.stages[stage];
			let (thrust, mdot) = stage_thrust(s, air.pressure / P0);
			let a_t = thrust / m;
			acc = acc + self.direction(stage, t, y, a_t) * a_t;
			dm = -mdot;
		}
		[v.x, v.y, v.z, acc.x, acc.y, acc.z, dm]
	}

	fn step(&self, stage: usize, burning: bool, t: f64, y: &State, dt: f64) -> State {
		rk4::<7>(y, t, dt, &|tt, yy| self.derivative(stage, burning, tt, yy))
	}
}

#[derive(Clone, Copy)]
struct Event {
	t: f64,
	alt: f64,
	speed_inertial: f64,
	speed_rel: f64,
	gamma_rel: f64,
	downrange: f64,
	mass: f64,
	lat: f64,
	lon: f64,
}

struct Track {
	points: Vec<GeoPoint>,
	site: (f64, f64),
}

impl Track {
	fn event(&self, t: f64, y: &State) -> Event {
		let r = pos(y);
		let v = vel(y);
		let rn = r.norm();
		let v_rel = v - spin().cross(r);
		let lat = asin((r.z / rn).clamp(-1.0, 1.0));
		let lon = atan2(r.y, r.x) - OMEGA_EARTH * t;
		Event {
			t,
			alt: rn - R_EARTH,
			speed_inertial: v.norm(),
			speed_rel: v_rel.norm(),
			gamma_rel: asin((v_rel.dot(r.unit()) / v_rel.norm().max(1e-9)).clamp(-1.0, 1.0)),
			downrange: distance(self.site.0, self.site.1, lat, lon),
			mass: y[6],
			lat,
			lon,
		}
	}
}

fn orbit_of(y: &State) -> (f64, f64, f64, f64) {
	let r = pos(y);
	let v = vel(y);
	let (rn, vn) = (r.norm(), v.norm());
	let h = r.cross(v);
	let gamma = asin((v.dot(r.unit()) / vn.max(1e-9)).clamp(-1.0, 1.0));
	let c = conic(rn, vn, gamma, h.z / h.norm().max(1e-9));
	(c.r_perigee - R_EARTH, c.r_apogee - R_EARTH, c.a, c.energy)
}

/// What a flight ended with.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Ending {
	Orbit,
	OutOfPropellant,
	Crashed,
	TimedOut,
}

/// What the flight ended with, judged from the orbit it ended on (see the module documentation).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
	/// On a bound orbit whose two extremes meet the target within `ORBIT_TOLERANCE`.
	Reached,
	/// On a bound orbit that stays above the ground but is too low at one extreme.
	Short,
	/// On an escape path: it leaves the Earth for good, which is not the target orbit.
	Escape,
	/// On a path that comes back down through the ground.
	MeetsGround,
	/// Fell back to the ground while the engines were burning.
	Crashed,
	/// The simulated time ran out.
	TimedOut,
}

/// Classify a flight by the orbit it ends on: lowest and highest heights `perigee` and `apogee`
/// (m above the sea, the highest infinite on an escape path) and specific `energy` (J/kg).
fn classify(
	ending: Ending,
	perigee: f64,
	apogee: f64,
	energy: f64,
	target_p: f64,
	target_a: f64,
) -> Outcome {
	match ending {
		Ending::Crashed => Outcome::Crashed,
		Ending::TimedOut => Outcome::TimedOut,
		Ending::Orbit | Ending::OutOfPropellant => {
			if energy >= 0.0 || !apogee.is_finite() {
				Outcome::Escape
			} else if perigee < 0.0 {
				Outcome::MeetsGround
			} else if perigee >= target_p - ORBIT_TOLERANCE && apogee >= target_a - ORBIT_TOLERANCE
			{
				Outcome::Reached
			} else {
				Outcome::Short
			}
		}
	}
}

/// Everything fixed about a flight except the steering plan.
struct Setup<'a> {
	stages: &'a [Stage],
	payload: f64,
	site: (f64, f64),
	target_p: f64,
	target_a: f64,
	cd0: f64,
	area: f64,
	azimuth: f64,
	reserved_stage1: f64,
	staging_delay: f64,
}

/// What one simulated flight produced.
struct Flown {
	lifted: bool,
	ending: Ending,
	y: State,
	t: f64,
	track: Track,
	total_mass: f64,
	tw0: f64,
	max_q: (f64, f64, f64, f64),
	max_accel: f64,
	separations: Vec<Event>,
	liftoff_t: f64,
	g_loss: f64,
	d_loss: f64,
	s_loss: f64,
	cutoff: Option<(Event, usize)>,
	used_in_stage: f64,
}

/// Fly one steering plan: `vertical` seconds straight up, then a path angle that falls to
/// `final_angle` at first-stage burn-out, integrated with step `dt`. `keep_track` stores the path.
fn fly(setup: &Setup<'_>, vertical: f64, final_angle: f64, dt: f64, keep_track: bool) -> Flown {
	let stages = setup.stages;
	let (lat0, lon0) = setup.site;
	let (target_p, target_a) = (setup.target_p, setup.target_a);
	let (staging_delay, reserved_stage1) = (setup.staging_delay, setup.reserved_stage1);
	let payload = setup.payload;
	let flight = Flight {
		stages,
		cd0: setup.cd0,
		area: setup.area,
		azimuth: setup.azimuth,
		vertical,
		final_angle,
		burn1: (stages[0].prop - reserved_stage1).max(1.0)
			/ (stages[0].thrust_vac / (G0 * stages[0].isp_vac)),
		liftoff: Cell::new(0.0),
		hold_alt: target_p,
		dt,
	};
	// Initial state on the pad.
	let r0 = Vec3::new(cos(lat0) * cos(lon0), cos(lat0) * sin(lon0), sin(lat0)) * R_EARTH;
	let v0 = spin().cross(r0);
	let total_mass: f64 = payload + stages.iter().map(|s| s.dry + s.prop).sum::<f64>();
	let mut y: State = [r0.x, r0.y, r0.z, v0.x, v0.y, v0.z, total_mass];
	let mut t = 0.0;
	let mut track = Track {
		points: Vec::new(),
		site: (lat0, lon0),
	};
	let record = |track: &mut Track, t: f64, y: &State| {
		if keep_track {
			let e = track.event(t, y);
			track
				.points
				.push(GeoPoint::from_rad(e.lat, e.lon, e.alt, t));
		}
	};
	record(&mut track, 0.0, &y);

	let (thrust0, _) = stage_thrust(&stages[0], 1.0);
	let pad_gravity = surface_gravity(lat0);
	let tw0 = thrust0 / (total_mass * pad_gravity);
	let mut lifted = false;
	let mut ending = Ending::OutOfPropellant;
	let mut max_q = (0.0_f64, 0.0_f64, 0.0_f64, 0.0_f64);
	let mut max_accel = 0.0_f64;
	let mut separations: Vec<Event> = Vec::new();
	let mut liftoff_t = 0.0;
	let (mut g_loss, mut d_loss, mut s_loss) = (0.0, 0.0, 0.0);
	let mut cutoff: Option<(Event, usize)> = None;
	let mut used_in_stage = 0.0;
	let mut stage_idx = 0;

	'flight: while stage_idx < stages.len() {
		let s = stages[stage_idx];
		let (_, mdot) = stage_thrust(&s, 1.0);
		let reserve = if stage_idx == 0 { reserved_stage1 } else { 0.0 };
		let mut prop_left = s.prop - reserve;
		used_in_stage = 0.0;
		loop {
			if t > MAX_TIME {
				ending = Ending::TimedOut;
				break 'flight;
			}
			let dt = flight.dt.min(prop_left / mdot);
			if dt <= 1e-9 {
				break;
			}
			// A rocket too weak to lift off waits on the pad, burning propellant.
			if !lifted {
				let air = at_altitude(0.0);
				let (th, _) = stage_thrust(&s, air.pressure / P0);
				if th / y[6] <= pad_gravity {
					let ang = OMEGA_EARTH * dt;
					let (c, sn) = (cos(ang), sin(ang));
					let (x, yy) = (y[0], y[1]);
					y[0] = x * c - yy * sn;
					y[1] = x * sn + yy * c;
					let vv = spin().cross(pos(&y));
					y[3] = vv.x;
					y[4] = vv.y;
					y[5] = vv.z;
					y[6] -= mdot * dt;
					prop_left -= mdot * dt;
					used_in_stage += mdot * dt;
					t += dt;
					continue;
				}
				lifted = true;
				liftoff_t = t;
				flight.liftoff.set(t);
			}
			let prev = y;
			let next = flight.step(stage_idx, true, t, &y, dt);
			// Loss accounting (rectangle rule on the step's start values).
			{
				let rn = pos(&prev).norm();
				let v = vel(&prev);
				let g = MU_EARTH / (rn * rn);
				let gamma = asin((v.dot(pos(&prev).unit()) / v.norm().max(1e-9)).clamp(-1.0, 1.0));
				g_loss += g * sin(gamma) * dt;
				let air = at_altitude(rn - R_EARTH);
				let v_rel = v - spin().cross(pos(&prev));
				let sp_rel = v_rel.norm();
				let cd = flight.cd0 * interp(&CD_CURVE, sp_rel / air.sound_speed.max(1.0));
				d_loss += 0.5 * air.density * sp_rel * sp_rel * cd * flight.area / prev[6] * dt;
				let (th, _) = stage_thrust(&s, air.pressure / P0);
				let a_t = th / prev[6];
				let dir = flight.direction(stage_idx, t, &prev, a_t);
				if v.norm() > 1.0 {
					s_loss += a_t * (1.0 - dir.dot(v.unit()).clamp(-1.0, 1.0)) * dt;
				}
				max_accel = max_accel.max(a_t);
				let q = 0.5 * air.density * sp_rel * sp_rel;
				if q > max_q.0 {
					max_q = (q, t, rn - R_EARTH, sp_rel / air.sound_speed.max(1.0));
				}
			}
			let alt = pos(&next).norm() - R_EARTH;
			if alt < -10.0 && lifted && t > liftoff_t + 1.0 {
				ending = Ending::Crashed;
				t += dt;
				y = next;
				record(&mut track, t, &y);
				break 'flight;
			}
			// Orbit reached by an upper stage?
			if stage_idx >= 1 {
				let reached = |yy: &State| {
					let (p, a, _, e) = orbit_of(yy);
					e >= 0.0 || (p >= target_p && a >= target_a)
				};
				if reached(&next) && !reached(&prev) {
					let (mut lo, mut hi) = (0.0, dt);
					for _ in 0..24 {
						let mid = 0.5 * (lo + hi);
						if reached(&flight.step(stage_idx, true, t, &prev, mid)) {
							hi = mid;
						} else {
							lo = mid;
						}
					}
					y = flight.step(stage_idx, true, t, &prev, hi);
					t += hi;
					used_in_stage += mdot * hi;
					record(&mut track, t, &y);
					cutoff = Some((track.event(t, &y), stage_idx));
					ending = Ending::Orbit;
					break 'flight;
				}
			}
			y = next;
			t += dt;
			prop_left -= mdot * dt;
			used_in_stage += mdot * dt;
			record(&mut track, t, &y);
		}
		// Stage burnout. Stage separation belongs to the flight, after the stack has lifted.
		if !lifted {
			break;
		}
		if stage_idx + 1 < stages.len() {
			separations.push(track.event(t, &y));
			y[6] -= s.dry + reserve;
			let mut coast = 0.0;
			while coast < staging_delay - 1e-9 {
				let dt = flight.dt.min(staging_delay - coast);
				y = flight.step(stage_idx, false, t, &y, dt);
				t += dt;
				coast += dt;
				record(&mut track, t, &y);
			}
		}
		stage_idx += 1;
	}
	Flown {
		lifted,
		ending,
		y,
		t,
		track,
		total_mass,
		tw0,
		max_q,
		max_accel,
		separations,
		liftoff_t,
		g_loss,
		d_loss,
		s_loss,
		cutoff,
		used_in_stage,
	}
}

/// How good a flight was, as the share of the last stage's propellant it needed: lower is better,
/// and any flight that reaches orbit scores at most 1. A flight that falls short scores above 1
/// by the extra propellant its shortfall would need; one that falls back to the ground or never
/// finishes scores far above that, earlier falls worse.
fn plan_score(setup: &Setup<'_>, f: &Flown) -> f64 {
	let stages = setup.stages;
	match f.ending {
		Ending::Crashed => return 100.0 - f.t / MAX_TIME,
		Ending::TimedOut => return 50.0,
		Ending::Orbit | Ending::OutOfPropellant => {}
	}
	// An escape path or one that meets the ground is the wrong shape whether the engines were cut off
	// (an escape trips the cut-off) or ran dry.
	let wrong_shape = {
		let (p, _, _, e) = orbit_of(&f.y);
		e >= 0.0 || p < 0.0
	};
	let final_stage = f.cutoff.map_or(stages.len() - 1, |c| c.1);
	let loaded = stages[final_stage].prop;
	let needed = if f.ending == Ending::Orbit {
		f.used_in_stage
	} else {
		let a_t = 0.5 * (2.0 * R_EARTH + setup.target_p + setup.target_a);
		let rn = pos(&f.y).norm();
		let dv = (vis_viva(rn, a_t) - vel(&f.y).norm()).max(0.0);
		f.used_in_stage + f.y[6] * (exp(dv / (G0 * stages[final_stage].isp_vac)) - 1.0)
	};
	// Ending on an escape path or one that meets the ground is worse than just running short, even
	// when the speed shortfall works out to nothing.
	let penalty = if wrong_shape { 0.5 } else { 0.0 };
	let share = needed / loaded;
	if f.ending == Ending::Orbit && !wrong_shape {
		share
	} else {
		share.max(1.0) + penalty
	}
}

/// Steering plans tried when the plan is searched: climb angles at burn-out, radians.
const ANGLE_SCAN: [f64; 6] = [0.20, 0.30, 0.42, 0.56, 0.74, 0.95];
/// Most plans tried per search after the scan.
const REFINE_STEPS: usize = 9;
/// Time step of the flights flown while searching, s. Twice the step of the final flight.
const SEARCH_DT: f64 = 0.5;

/// Re-plan the steering for these inputs: a small, deterministic search for the plan that needs
/// the least propellant, started from the plan the inputs give.
///
/// It scans six final climb angles at the given rise time, then refines the best by pattern
/// search (up and down in rise time and angle, halving the step when nothing improves). The plan it
/// returns is never worse than the one it started from. Without this, a vehicle whose thrust or
/// mass is pushed would keep a plan tuned for the original numbers and fail earlier than it really would.
fn plan_steering(setup: &Setup<'_>, vertical0: f64, angle0: f64) -> (f64, f64) {
	let try_plan = |v: f64, a: f64| plan_score(setup, &fly(setup, v, a, SEARCH_DT, false));
	let clamp_plan = |v: f64, a: f64| (v.clamp(0.0, 40.0), a.clamp(0.12, 1.4));
	let (v0, a0) = clamp_plan(vertical0, angle0);
	let mut best = (v0, a0, try_plan(v0, a0));
	for a in ANGLE_SCAN {
		let s = try_plan(v0, a);
		if s < best.2 {
			best = (v0, a, s);
		}
	}
	let (mut dv, mut da) = (3.0, 0.08);
	let mut tried = 0;
	while tried < REFINE_STEPS && dv > 0.4 {
		let mut improved = false;
		for (v, a) in [
			(best.0 + dv, best.1),
			(best.0 - dv, best.1),
			(best.0, best.1 + da),
			(best.0, best.1 - da),
		] {
			let (v, a) = clamp_plan(v, a);
			if (v, a) == (best.0, best.1) || tried >= REFINE_STEPS {
				continue;
			}
			tried += 1;
			let s = try_plan(v, a);
			if s < best.2 {
				best = (v, a, s);
				improved = true;
			}
		}
		if !improved {
			dv *= 0.5;
			da *= 0.5;
		}
	}
	(best.0, best.1)
}

fn surface_gravity(latitude: f64) -> f64 {
	MU_EARTH / R_EARTH.powi(2) - OMEGA_EARTH.powi(2) * R_EARTH * cos(latitude).powi(2)
}

// Bound any steering in a low shell. In the co-rotating frame, Coriolis does no work and drag
// dissipates energy. The effective potential is lowest at the equatorial surface in this shell.
// Consequently air-relative speed cannot exceed the equivalent starting speed plus the thrust
// impulse per unit mass spent so far.
fn cannot_stay_above_surface(
	setup: &Setup<'_>,
	first: &crate::instruments::stages::StageDv,
) -> bool {
	const SHELL: f64 = 1_000.0;
	const TIME: f64 = 60.0;
	let [lower, upper] = setup.stages else {
		return false;
	};
	let upper_empty_mass = upper.dry + setup.payload;
	if upper_empty_mass <= 0.0 {
		return false;
	}

	let start_speed = OMEGA_EARTH * R_EARTH * sin(setup.site.0).abs();
	let first_time = (lower.prop - setup.reserved_stage1) * G0 * lower.isp_vac / lower.thrust_vac;
	let first_speed = start_speed + first.dv;
	let first_height = first_speed * first_time;
	let upper_acceleration = upper.thrust_vac / upper_empty_mass;
	let speed = first_speed + upper_acceleration * TIME;
	let outer_radius = R_EARTH + SHELL;
	// Outward radial acceleration from the rotating frame, transverse motion and thrust.
	let inward = MU_EARTH / outer_radius.powi(2)
		- OMEGA_EARTH.powi(2) * outer_radius
		- 2.0 * OMEGA_EARTH * speed
		- speed.powi(2) / R_EARTH
		- upper_acceleration;
	if inward <= 0.0 {
		return false;
	}

	let height = first_height + first_speed.powi(2) / (2.0 * inward);
	let descent_time = TIME - first_speed / inward;
	if height >= SHELL || descent_time <= 0.0 {
		return false;
	}

	// Upward drag during descent is at most drag_per_speed times the downward radial speed.
	// Even with this drag, the comparison trajectory must cross the surface within TIME.
	let cd_max = CD_CURVE.iter().map(|&(_, cd)| cd).fold(0.0, f64::max);
	let drag_per_speed =
		0.5 * at_altitude(0.0).density * cd_max * setup.cd0 * setup.area * speed / upper_empty_mass;
	let x = drag_per_speed * descent_time;
	let descent = if x < 1e-4 {
		0.5 * inward * descent_time.powi(2) * (1.0 - x / 3.0)
	} else {
		inward * (x + libm::expm1(-x)) / drag_per_speed.powi(2)
	};
	descent > height
}

pub(crate) fn run(r: &Resolved, limits: &[String]) -> Result<Finding> {
	let stages = read_stages(r);
	if stages.len() < 2 {
		return Err(EngineError::inconsistent(
			"reaching orbit needs at least two stages with propellant: a single stage cannot be flown by this steering plan",
		));
	}
	if stages
		.iter()
		.any(|stage| stage.thrust_vac <= 0.0 || stage.isp_sl > stage.isp_vac)
	{
		return Err(EngineError::inconsistent(
			"each fueled stage needs positive thrust and vacuum efficiency at least as high as at sea level",
		));
	}
	let payload = r.v("payload_mass");
	let (lat0, lon0) = (r.v("launch_latitude"), r.v("launch_longitude"));
	let target_p = r.v("target_perigee_altitude");
	let target_a = r.v("target_apogee_altitude");
	if target_p > target_a {
		return Err(EngineError::inconsistent(
			"the lowest height of the target orbit is above its highest height",
		));
	}
	let setup = Setup {
		stages: &stages,
		payload,
		site: (lat0, lon0),
		target_p,
		target_a,
		cd0: r.v("drag_coefficient"),
		area: PI * r.v("diameter") * r.v("diameter") / 4.0,
		azimuth: r.v("launch_azimuth"),
		reserved_stage1: r
			.v("propellant_at_staging")
			.clamp(0.0, stages[0].prop * 0.95),
		staging_delay: r.v("staging_delay"),
	};
	let sp = spec();
	let (vertical, final_angle) = (r.v("vertical_rise_time"), r.v("final_climb_angle"));
	let (vertical, final_angle) = if r.v("steering_search") >= 0.5 {
		plan_steering(&setup, vertical, final_angle)
	} else {
		(vertical, final_angle)
	};
	let reserved_stage1 = setup.reserved_stage1;
	let Flown {
		lifted,
		ending,
		y,
		t,
		track,
		total_mass,
		tw0,
		max_q,
		max_accel,
		separations,
		liftoff_t,
		g_loss,
		d_loss,
		s_loss,
		cutoff,
		used_in_stage,
	} = fly(&setup, vertical, final_angle, DT, true);
	let last = track.event(t, &y);
	let cutoff_event = cutoff.map_or(last, |c| c.0);
	let (perigee, apogee, a_final, energy) = orbit_of(&y);
	let outcome = classify(ending, perigee, apogee, energy, target_p, target_a);
	let reached = outcome == Outcome::Reached;
	let final_stage = cutoff.map_or(stages.len() - 1, |c| c.1);
	let loaded = stages[final_stage].prop;

	// Propellant the last stage needed: what it burned, plus (if short) what the shortfall needs.
	let (needed, short_dv) = if reached {
		(used_in_stage, 0.0)
	} else {
		let a_t = 0.5 * (2.0 * R_EARTH + target_p + target_a);
		let rn = pos(&y).norm();
		let v_need = vis_viva(rn, a_t);
		let dv = (v_need - vel(&y).norm()).max(0.0);
		let m_end = y[6];
		let extra = m_end * (exp(dv / (G0 * stages[final_stage].isp_vac)) - 1.0);
		(used_in_stage + extra, dv)
	};

	// A bound that no steering plan can beat: the least speed change energy allows for the target
	// orbit (launch.delta_v's floor), against the most the stack could give with every stage at its
	// vacuum efficiency. A flight that ended off the target is only charged with Breaks when even this
	// fails; otherwise the simple steering may be what failed, and the check cannot tell.
	let floor = energy_floor(R_EARTH + 0.5 * (target_p + target_a), lat0);
	let reserve_fraction = reserved_stage1 / stages[0].prop;
	let budget = stage_budget(&stages, payload, 1.0, reserve_fraction);
	let most_dv: f64 = budget.iter().map(|s| s.dv).sum();
	let weight = surface_gravity(lat0);
	let lightest_first = budget[0].m0 - stages[0].prop + reserved_stage1;
	let can_lift = lifted || stage_thrust(&stages[0], 1.0).0 > lightest_first * weight;
	let surface_block = !reached && lifted && cannot_stay_above_surface(&setup, &budget[0]);
	let energy_block = !reached && most_dv < floor;

	let mut b = FindingBuilder::new(InstrumentId::LaunchAscent, &sp.claim);
	if !can_lift && !reached {
		b.margin(Margin::new(
			"Ability to lift off before the usable propellant is exhausted",
			1.0,
			0.0,
			Unit::Ratio,
		));
	}
	if surface_block {
		b.margin(Margin::new(
			"Ability to stay above the surface after first-stage cutoff",
			1.0,
			0.0,
			Unit::Ratio,
		));
	}
	if energy_block {
		b.margin(Margin::new(
			"Lossless orbital energy floor against full vacuum impulse",
			floor,
			most_dv,
			Unit::KilometrePerSecond,
		));
	}
	if reached {
		b.margin(Margin::new(
			"Propellant used by the last stage",
			needed,
			loaded,
			Unit::Tonne,
		));
	} else {
		b.margin(
			Margin::new(
				"Estimated propellant needed by this steering plan",
				needed,
				loaded,
				Unit::Tonne,
			)
			.as_estimate(),
		);
		b.margin(Margin::new(
			"Whether the flown path reaches the target orbit",
			f64::NAN,
			1.0,
			Unit::Ratio,
		));
	}
	b.fact(Fact::new(
		"energy_floor",
		"Least speed change any flight to this orbit needs, with no losses at all",
		floor,
		Unit::KilometrePerSecond,
	));
	b.fact(Fact::new(
		"most_delta_v",
		"Most speed change the stack could give, every stage at its vacuum efficiency",
		most_dv,
		Unit::KilometrePerSecond,
	));
	b.fact(Fact::new(
		"liftoff_thrust_to_weight",
		"Thrust-to-weight at ignition (1 means just able to hover)",
		tw0,
		Unit::Ratio,
	));
	b.fact(Fact::new(
		"propellant_at_staging",
		"Propellant kept in the first stage at burn-out",
		reserved_stage1,
		Unit::Tonne,
	));
	b.fact(Fact::new(
		"liftoff_mass",
		"Mass at liftoff",
		total_mass,
		Unit::Tonne,
	));
	b.fact(Fact::new(
		"liftoff_time",
		"Time the rocket actually leaves the pad",
		liftoff_t,
		Unit::Second,
	));
	b.fact(Fact::new(
		"max_q",
		"Peak push of the air on the rocket (max Q)",
		max_q.0,
		Unit::KiloPascal,
	));
	b.fact(Fact::new(
		"max_q_time",
		"Time of max Q",
		max_q.1,
		Unit::Second,
	));
	b.fact(Fact::new(
		"max_q_altitude",
		"Height at max Q",
		max_q.2,
		Unit::Kilometre,
	));
	b.fact(Fact::new(
		"max_q_mach",
		"Speed at max Q, in multiples of the speed of sound",
		max_q.3,
		Unit::Ratio,
	));
	b.fact(Fact::new(
		"max_acceleration",
		"Strongest push from the engines, in multiples of gravity",
		max_accel,
		Unit::GForce,
	));
	b.fact(Fact::new(
		"gravity_loss",
		"Speed lost to gravity (from the flight)",
		g_loss,
		Unit::MetrePerSecond,
	));
	b.fact(Fact::new(
		"drag_loss",
		"Speed lost to air drag (from the flight)",
		d_loss,
		Unit::MetrePerSecond,
	));
	b.fact(Fact::new(
		"steering_loss",
		"Speed lost to steering (from the flight)",
		s_loss,
		Unit::MetrePerSecond,
	));
	let ideal: f64 = stage_budget(&stages, payload, 1.0, 0.0)
		.iter()
		.map(|s| s.dv)
		.sum();
	b.fact(Fact::new(
		"ideal_delta_v_vacuum",
		"Velocity change the propellant could give in vacuum",
		ideal,
		Unit::KilometrePerSecond,
	));
	if let Some(sep) = separations.first() {
		b.fact(Fact::new(
			"staging_time",
			"Time first stage burns out",
			sep.t,
			Unit::Second,
		));
		b.fact(Fact::new(
			"staging_altitude",
			"Height at first-stage burn-out",
			sep.alt,
			Unit::Kilometre,
		));
		b.fact(Fact::new(
			"staging_speed",
			"Speed against the ground at first-stage burn-out",
			sep.speed_rel,
			Unit::KilometrePerSecond,
		));
		b.fact(Fact::new(
			"staging_speed_inertial",
			"Speed against the stars at first-stage burn-out",
			sep.speed_inertial,
			Unit::KilometrePerSecond,
		));
		b.fact(Fact::new(
			"staging_flight_path_angle",
			"Climb angle against the ground at first-stage burn-out",
			sep.gamma_rel,
			Unit::Radian,
		));
		b.fact(Fact::new(
			"staging_downrange",
			"Distance from the pad along the ground at first-stage burn-out",
			sep.downrange,
			Unit::Kilometre,
		));
		b.fact(Fact::new(
			"staging_mass",
			"Mass at first-stage burn-out",
			sep.mass,
			Unit::Tonne,
		));
	}
	b.fact(Fact::new(
		"cutoff_time",
		"Time engines stop",
		cutoff_event.t,
		Unit::Second,
	));
	b.fact(Fact::new(
		"cutoff_altitude",
		"Height when engines stop",
		cutoff_event.alt,
		Unit::Kilometre,
	));
	b.fact(Fact::new(
		"cutoff_speed_inertial",
		"Speed against the stars when engines stop",
		cutoff_event.speed_inertial,
		Unit::KilometrePerSecond,
	));
	b.fact(Fact::new(
		"cutoff_speed",
		"Speed against the ground when engines stop",
		cutoff_event.speed_rel,
		Unit::KilometrePerSecond,
	));
	b.fact(Fact::new(
		"cutoff_flight_path_angle",
		"Climb angle against the ground when engines stop",
		cutoff_event.gamma_rel,
		Unit::Radian,
	));
	b.fact(Fact::new(
		"cutoff_downrange",
		"Distance from the pad along the ground when engines stop",
		cutoff_event.downrange,
		Unit::Kilometre,
	));
	b.fact(Fact::new(
		"cutoff_perigee_altitude",
		"Lowest point of the path after cut-off",
		perigee,
		Unit::Kilometre,
	));
	b.fact(Fact::new(
		"cutoff_apogee_altitude",
		"Highest point of the path after cut-off",
		apogee,
		Unit::Kilometre,
	));
	b.fact(Fact::new(
		"circular_speed_at_cutoff",
		"Speed of a circular orbit at the cut-off height",
		crate::math::circular_speed(R_EARTH + cutoff_event.alt),
		Unit::KilometrePerSecond,
	));
	b.fact(Fact::new(
		"last_stage_propellant_needed",
		"Propellant the last stage needed",
		needed,
		Unit::Tonne,
	));
	b.fact(Fact::new(
		"speed_shortfall",
		"Speed still missing when the propellant ran out",
		short_dv,
		Unit::MetrePerSecond,
	));
	b.fact(Fact::new(
		"reached_orbit",
		"Reached the target orbit (1 yes, 0 no)",
		f64::from(u8::from(reached)),
		Unit::Flag,
	));
	let _ = (a_final, energy);

	b.assume(None, "The rocket flies the simple steering plan described in the limits, with no wind and standard air.");
	b.assume(
		Some("target_perigee_altitude"),
		&format!(
			"Engines cut off once the path's lowest point reaches {} and its highest {}.",
			Unit::Kilometre.show(target_p),
			Unit::Kilometre.show(target_a)
		),
	);
	b.assume(None, "Each stage burns all its propellant (the first keeps back only the reserve asked for) at a constant rate; the dry stage is dropped the moment its propellant is gone.");
	b.assume(
		None,
		&format!(
			"The target orbit counts as reached when the flight ends on a bound path (not an escape path) that stays above the ground, with its lowest and highest points each at least as high as the target's, to within {}.",
			Unit::Kilometre.show(ORBIT_TOLERANCE)
		),
	);

	// Difficulties from what the flight actually lost.
	let v_orbit = crate::math::circular_speed(R_EARTH + target_p);
	b.difficulty("Orbital speed", "A craft must reach about 7.8 km/s sideways to stay up; the Earth's spin supplies at most 0.46 km/s of that at the equator.", v_orbit);
	b.difficulty("Fighting gravity on the way up", "While the engines accelerate the rocket they must also hold it up. Time spent climbing slowly costs speed (gravity loss).", g_loss);
	b.difficulty("Air drag and max Q", "The air pushes back hardest around a minute into flight, when the rocket is fast but the air is still thick (max Q, the moment of maximum dynamic pressure). The structure must survive it.", d_loss + 0.001 * max_q.0);
	b.difficulty("Steering", "Turning the rocket from vertical to horizontal costs speed because the engines do not always push exactly along the direction of travel (steering loss).", s_loss);
	b.difficulty("Lifting off at all", "A rocket must push harder than its own weight (thrust-to-weight above 1) before it moves; the closer to 1, the longer it hovers near the ground wasting propellant.", 1500.0 / tw0.max(0.1).powi(2));

	let summary = move |verdict: Verdict, _m: &[Margin]| {
		let height = |h: f64| {
			if h < 0.0 {
				format!("{} below the ground", Unit::Kilometre.show(-h))
			} else {
				Unit::Kilometre.show(h)
			}
		};
		let target = format!(
			"{} by {}",
			Unit::Kilometre.show(target_p),
			Unit::Kilometre.show(target_a)
		);
		let tail = if !can_lift {
			" The vehicle cannot lift itself off the pad: the first stage cannot overcome its weight before its usable propellant runs out.".to_owned()
		} else if surface_block {
			" Even the most favourable near-surface motion returns to the ground. The upper stage cannot sustain flight with the thrust it has.".to_owned()
		} else if energy_block {
			format!(
				" Whatever the steering, even a lossless flight needs at least {} of speed change for this orbit. The stack can give at most {} at vacuum efficiency.",
				Unit::KilometrePerSecond.show(floor),
				Unit::KilometrePerSecond.show(most_dv)
			)
		} else {
			format!(
				" The stack could give up to {} against the lossless energy floor of {}. This steering plan cannot say what another flight could do, so the check cannot tell.",
				Unit::KilometrePerSecond.show(most_dv),
				Unit::KilometrePerSecond.show(floor)
			)
		};
		match outcome {
			Outcome::Reached => {
				format!(
					"Flown with a simple steering plan, the vehicle reaches the target orbit minimums ({target}, with {} of tolerance below each minimum): its engines cut off {} up after {}, moving at {} against the stars, on a path from {} to {}; the last stage used {} of its propellant{}.",
					Unit::Kilometre.show(ORBIT_TOLERANCE),
					Unit::Kilometre.show(cutoff_event.alt),
					Unit::Second.show(cutoff_event.t),
					Unit::KilometrePerSecond.show(cutoff_event.speed_inertial),
					Unit::Kilometre.show(perigee),
					Unit::Kilometre.show(apogee),
					pct(needed / loaded),
					if verdict == Verdict::Strained {
						", so it only just gets there"
					} else {
						""
					}
				)
			}
			Outcome::Short => {
				format!(
					"The vehicle does not reach the target orbit ({target}): it ends {} up with a path from {} to {}.{}",
					Unit::Kilometre.show(cutoff_event.alt),
					height(perigee),
					Unit::Kilometre.show(apogee),
					if short_dv > 0.0 {
						format!(
							" It runs out of propellant {} short of the speed the orbit needs.{tail}",
							Unit::MetrePerSecond.show(short_dv)
						)
					} else {
						tail
					}
				)
			}
			Outcome::Escape => {
				format!(
					"The vehicle does not end up on the target orbit ({target}): when its engines stop, {} up, it is on an escape path, moving fast enough to leave the Earth's pull for good, which is not an orbit.{tail}",
					Unit::Kilometre.show(cutoff_event.alt),
				)
			}
			Outcome::MeetsGround => {
				format!(
					"The vehicle does not reach the target orbit ({target}): when its engines stop, {} up, its path comes back down to {}, through the ground, rather than staying up.{tail}",
					Unit::Kilometre.show(cutoff_event.alt),
					height(perigee),
				)
			}
			Outcome::Crashed => {
				format!(
					"Flown with a simple steering plan, the vehicle does not keep climbing: it falls back to the ground {} after the start (initial thrust-to-weight is {}).{tail}",
					Unit::Second.show(cutoff_event.t),
					crate::unit::sig4(tw0)
				)
			}
			Outcome::TimedOut => {
				format!(
					"The flight was not finished within 40 minutes of simulated time, so the target orbit was not reached.{tail}"
				)
			}
		}
	};

	// Geometry.
	b.geometry.paths.push(Path {
		role: GeometryRole::Ascent,
		label: "Ascent".to_owned(),
		points: thin(track.points.clone(), 400),
	});
	let mk = |label: &str, e: &Event, role: GeometryRole| {
		Marker {
			role,
			label: label.to_owned(),
			at: GeoPoint::from_rad(e.lat, e.lon, e.alt, e.t),
		}
	};
	b.geometry.points.push(Marker {
		role: GeometryRole::Place,
		label: "Launch site".to_owned(),
		at: GeoPoint::from_rad(lat0, lon0, 0.0, 0.0),
	});
	let at_max_q = track
		.points
		.iter()
		.min_by(|a, c| (a.t_s - max_q.1).abs().total_cmp(&(c.t_s - max_q.1).abs()));
	if let (true, Some(p)) = (max_q.0 > 0.0, at_max_q) {
		b.geometry.points.push(Marker {
			role: GeometryRole::Event,
			label: "Max Q (peak push of the air)".to_owned(),
			at: *p,
		});
	}

	for (i, sep) in separations.iter().enumerate() {
		b.geometry.points.push(mk(
			&format!("Stage {} burns out", i + 1),
			sep,
			GeometryRole::Event,
		));
	}
	b.geometry.points.push(mk(
		if reached {
			"Engines cut off in orbit"
		} else {
			"Last stage out of propellant"
		},
		&cutoff_event,
		GeometryRole::Event,
	));

	Ok(b.finish(summary, limits, r))
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::rng::Sampler;

	fn falcon_stages() -> Vec<Stage> {
		vec![
			Stage {
				dry: 22_200.0,
				prop: 410_900.0,
				thrust_vac: 8_227_000.0,
				isp_sl: 282.0,
				isp_vac: 311.0,
			},
			Stage {
				dry: 4_000.0,
				prop: 107_500.0,
				thrust_vac: 934_000.0,
				isp_sl: 348.0,
				isp_vac: 348.0,
			},
		]
	}

	fn flight(stages: &[Stage]) -> Flight<'_> {
		Flight {
			dt: DT,
			stages,
			cd0: 0.3,
			area: 10.5,
			azimuth: PI / 2.0,
			vertical: 9.0,
			final_angle: 0.5,
			burn1: 150.0,
			liftoff: Cell::new(0.0),
			hold_alt: 200_000.0,
		}
	}

	#[test]
	fn mass_never_increases_anywhere() {
		let stages = falcon_stages();
		let f = flight(&stages);
		let mut rng = Sampler::new(11);
		for _ in 0..2_000 {
			let alt = rng.next_f64() * 600_000.0;
			let r = R_EARTH + alt;
			let (lat, lon) = (rng.next_f64() - 0.5, rng.next_f64() * 6.0);
			let pos_v = Vec3::new(cos(lat) * cos(lon), cos(lat) * sin(lon), sin(lat)) * r;
			let vel_v = Vec3::new(
				rng.next_f64() * 8_000.0 - 4_000.0,
				rng.next_f64() * 8_000.0,
				rng.next_f64() * 2_000.0,
			);
			let y: State = [
				pos_v.x,
				pos_v.y,
				pos_v.z,
				vel_v.x,
				vel_v.y,
				vel_v.z,
				5.0e5 * (0.1 + rng.next_f64()),
			];
			for stage in 0..2 {
				for burning in [false, true] {
					let d = f.derivative(stage, burning, rng.next_f64() * 500.0, &y);
					assert!(d[6] <= 0.0, "mass rate {} would raise the mass", d[6]);
					assert!(d.iter().all(|x| x.is_finite()));
				}
			}
		}
	}

	#[test]
	fn energy_is_conserved_in_a_coast() {
		// In vacuum (above 1 000 km the air density is zero) with the engines off, specific orbital
		// energy v²/2 − μ/r must stay constant. RK4 at 1 s steps over two laps keeps it to a few parts per billion.
		let stages = falcon_stages();
		let f = flight(&stages);
		let r0 = R_EARTH + 1_500_000.0;
		let a = 1.2 * r0;
		let v0 = vis_viva(r0, a);
		let mut y: State = [
			r0,
			0.0,
			0.0,
			0.0,
			v0 * 0.9,
			v0 * 0.436_f64.min(1.0),
			1_000.0,
		];
		let energy = |y: &State| 0.5 * vel(y).dot(vel(y)) - MU_EARTH / pos(y).norm();
		let e0 = energy(&y);
		let mut t = 0.0;
		for _ in 0..20_000 {
			y = f.step(0, false, t, &y, 1.0);
			t += 1.0;
		}
		assert!(
			((energy(&y) - e0) / e0).abs() < 1e-8,
			"energy drifted by {}",
			(energy(&y) - e0) / e0
		);
		assert!((y[6] - 1_000.0).abs() < 1e-12, "mass changed in a coast");
	}

	#[test]
	fn thrust_falls_with_air_pressure_and_never_goes_negative() {
		let s = falcon_stages()[0];
		let (sea, _) = stage_thrust(&s, 1.0);
		let (space, mdot) = stage_thrust(&s, 0.0);
		assert!(sea < space);
		// Sea-level thrust is vacuum thrust scaled by the ratio of specific impulses.
		assert!((sea / space - 282.0 / 311.0).abs() < 1e-9);
		assert!((mdot * G0 * 311.0 - space).abs() < 1e-6);
	}
}
