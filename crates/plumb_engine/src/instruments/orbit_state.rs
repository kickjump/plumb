//! `orbit.state`: given an altitude, a speed and a flight-path angle, what trajectory is this?
//!
//! # Formulas
//!
//! * Specific orbital energy `ε = v²/2 − μ/r`; semi-major axis `a = −μ/(2ε)`.
//! * Angular momentum `h = r·v·cos γ` (γ is the flight-path angle above the horizontal);
//!   semi-latus rectum `p = h²/μ`; eccentricity `e = sqrt(1 + 2εh²/μ²)`.
//! * Perigee radius `p/(1+e)`, apogee radius `p/(1−e)`, period `2π·sqrt(a³/μ)`.
//! * Position along the path `r(θ) = p / (1 + e·cos(ν₀+θ))`; time from Kepler's equation.
//!
//! Source: Bate, Mueller and White, *Fundamentals of Astrodynamics* (1971), chapters 1–2;
//! Vallado, *Fundamentals of Astrodynamics and Applications*, 4th ed., chapter 2.
//!
//! # Near-orbital
//!
//! A path is *orbital* if its lowest point stays above the "orbit floor" (default 150 km,
//! roughly where thin air stops dragging a craft down within about a day). It is
//! *near-orbital* if it is not, but a burn of at most [`NEAR_ORBITAL_DV`] at its highest point
//! would make it orbital. Anything else is *suborbital*; an unbound path is *escaping*.
//!
//! A path that meets the ground is never orbital, whatever the floor is set to: its lowest point
//! is underground, so the craft never gets round. A craft with no sideways motion is on a
//! straight line, a flattened ellipse whose high point follows from energy alone (`r_a = 2a`).

use crate::error::EngineError;
use crate::error::Result;
use crate::finding::Fact;
use crate::finding::Finding;
use crate::finding::FindingBuilder;
use crate::finding::Margin;
use crate::finding::Verdict;
use crate::geo::GeoPoint;
use crate::geo::GeometryRole;
use crate::geo::Path;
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
use crate::math::MU_EARTH;
use crate::math::OMEGA_EARTH;
use crate::math::PI;
use crate::math::R_EARTH;
use crate::math::TAU;
use crate::math::Vec3;
use crate::math::asin;
use crate::math::atan2;
use crate::math::cos;
use crate::math::sin;
use crate::math::sqrt;
use crate::math::vis_viva;
use crate::math::wrap_tau;
use crate::unit::Unit;
use crate::unit::pct;

/// The most speed a burn at the highest point may add for a path to count as *near-orbital*, m/s.
/// About 6% of orbital speed; a reviewable choice.
pub const NEAR_ORBITAL_DV: f64 = 500.0;

/// A path that comes this close to the Earth's centre (m) has no sideways motion to speak of:
/// it is a straight line up or down. Less than about 13 m/s of sideways speed at low height is
/// needed to pass this near the centre.
const STRAIGHT_UP_AND_DOWN_WITHIN_M: f64 = 1.0;

/// The kind of trajectory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Class {
	Orbital,
	NearOrbital,
	Suborbital,
	Escaping,
}

pub(crate) fn spec() -> InstrumentSpec {
	let mut inputs = vec![
		InputSpec::quantity("altitude", "Height above the ground", Unit::Kilometre, (0.0, 4.0e8), (395e3, 408e3, 420e3))
			.help("How high the craft is above sea level at the moment you describe.")
			.source(Source::note("Example values: the International Space Station's typical height")),
		InputSpec::quantity("speed", "Speed", Unit::KilometrePerSecond, (0.0, 2.5e4), (7.62e3, 7.66e3, 7.70e3))
			.help("How fast the craft is moving. Whether this is measured against the ground or against the stars is set by \"speed frame\".")
			.source(Source::note("Example values: the International Space Station's typical speed")),
		InputSpec::quantity("flight_path_angle", "Climb angle", Unit::Radian, (-core::f64::consts::FRAC_PI_2, core::f64::consts::FRAC_PI_2), (-0.002, 0.0, 0.002))
			.help("The angle of the direction of travel above the horizon (the flight-path angle). Zero is level flight, 90° is straight up, negative is descending.")
			.source(Source::note("Example value: a craft in a circular orbit moves level")),
		InputSpec::setting("speed_frame", "Speed measured against", Unit::Flag, (0.0, 1.0), 1.0)
			.help("1 means the speed is measured against the stars (a non-rotating frame, the one orbits are defined in). 0 means measured against the ground, which is what launch broadcasts usually show; the Earth's own spin then adds up to about 465 m/s toward the east."),
		InputSpec::setting("heading", "Direction of travel", Unit::Radian, (0.0, TAU), core::f64::consts::FRAC_PI_2)
			.help("Compass direction the craft is heading, clockwise from north: 90° is due east. It sets which way the ground track runs."),
		InputSpec::setting("orbit_floor", "Lowest height that counts as an orbit", Unit::Kilometre, (0.0, 1.0e6), 150e3)
			.help("A path whose lowest point is under this height is dragged down by thin air within about a day, so it does not count as a stable orbit. 100 km is the conventional edge of space; 150 km is used here by default.")
			.source(Source::note("Modelling choice; satellite lifetimes at low heights are in Vallado, Fundamentals of Astrodynamics, ch. 8")),
	];
	inputs.extend(place_inputs("", "Where the craft is", 0.0, 0.0));
	InstrumentSpec {
		id: InstrumentId::OrbitState,
		title: "What path is this?".to_owned(),
		question: "Given a height, a speed and a direction of travel, what path is the craft on: a stable orbit, a path just short of one, or an arc that comes back down?".to_owned(),
		claim: "The craft is in a real orbit: the lowest point of its path stays above the thin upper air, so it keeps going round.".to_owned(),
		inputs,
		limits: vec![
			"Earth is treated as a perfect sphere with gravity pulling to its centre; the real Earth's bulge slowly twists orbits and shifts speeds by a fraction of a percent.".to_owned(),
			"Air drag and engine thrust are ignored: the path is what would happen if the engines stopped now.".to_owned(),
			"The Moon, the Sun and other bodies are ignored.".to_owned(),
			"A speed measured against the ground needs the direction of travel to be converted; the conversion assumes a perfectly steady Earth spin.".to_owned(),
		],
		formulas: vec![
			Formula::new("ε = v²/2 − μ/r;  a = −μ/(2ε);  h = r·v·cos γ;  e = √(1 + 2εh²/μ²)", "Size and shape of the path from one height and speed", Source::new("Vallado, Fundamentals of Astrodynamics and Applications, 4th ed., ch. 2", "https://celestrak.org/software/vallado-sw.php")),
			Formula::new("T = 2π·√(a³/μ)", "Time to go round once (Kepler's third law)", wikipedia("Orbital_period")),
			Formula::new("v = √(μ(2/r − 1/a))", "Speed at any point (the vis-viva equation)", wikipedia("Vis-viva_equation")),
		],
	}
}

/// Radius of the geostationary orbit, m: the radius at which the period equals one sidereal day.
pub fn geostationary_radius() -> f64 {
	crate::math::powf(MU_EARTH / (OMEGA_EARTH * OMEGA_EARTH), 1.0 / 3.0)
}

/// Everything the conic needs, shared with other instruments.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Conic {
	pub energy: f64,
	pub h: f64,
	pub p: f64,
	pub e: f64,
	pub a: f64,
	pub r_perigee: f64,
	pub r_apogee: f64,
	pub inclination: f64,
	pub period: f64,
}

/// The conic through radius `r`, inertial speed `v`, flight-path angle `gamma` and inclination from `hz_over_h`.
pub(crate) fn conic(r: f64, v: f64, gamma: f64, hz_over_h: f64) -> Conic {
	let energy = 0.5 * v * v - MU_EARTH / r;
	let h = r * v * cos(gamma);
	let p = h * h / MU_EARTH;
	let e = sqrt((1.0 + 2.0 * energy * h * h / (MU_EARTH * MU_EARTH)).max(0.0));
	let bound = energy < 0.0;
	let a = if bound {
		-MU_EARTH / (2.0 * energy)
	} else {
		f64::INFINITY
	};
	let r_perigee = p / (1.0 + e);
	// The low point and the high point sit a semi-major axis either side of the middle. Written
	// as p / (1 − e) instead, a path with no sideways motion has e = 1 to rounding, so 0 over 0
	// and an unbounded high point; this way it is the height the craft falls back from.
	let r_apogee = if bound {
		2.0 * a - r_perigee
	} else {
		f64::INFINITY
	};
	let period = if a.is_finite() {
		TAU * sqrt(a * a * a / MU_EARTH)
	} else {
		f64::INFINITY
	};
	Conic {
		energy,
		h,
		p,
		e,
		a,
		r_perigee,
		r_apogee,
		inclination: crate::math::acos(hz_over_h.clamp(-1.0, 1.0)),
		period,
	}
}

/// The burn at apogee that lifts the perigee radius to `r_target`, m/s. `None` if the
/// apogee is below `r_target` or the path is unbound.
pub(crate) fn dv_to_raise_perigee(c: &Conic, r_target: f64) -> Option<f64> {
	if !c.r_apogee.is_finite() || c.r_apogee < r_target {
		return None;
	}
	let v_apo = vis_viva(c.r_apogee, c.a);
	let a_new = 0.5 * (c.r_apogee + r_target);
	Some((vis_viva(c.r_apogee, a_new) - v_apo).max(0.0))
}

pub(crate) fn run(inp: &Resolved, limits: &[String]) -> Result<Finding> {
	let alt = inp.v("altitude");
	let speed_in = inp.v("speed");
	let gamma_in = inp.v("flight_path_angle");
	let ground_relative = inp.v("speed_frame") < 0.5;
	let heading = inp.v("heading");
	let floor_alt = inp.v("orbit_floor");
	let lat = inp.v("latitude");
	let lon = inp.v("longitude");
	if !(alt.is_finite() && speed_in.is_finite() && gamma_in.is_finite()) {
		return Err(EngineError::inconsistent(
			"the height, speed and climb angle must all be finite numbers",
		));
	}
	let r0 = R_EARTH + alt;

	// Build the inertial state vector.
	let r_hat = Vec3::new(cos(lat) * cos(lon), cos(lat) * sin(lon), sin(lat));
	let east = Vec3::new(-sin(lon), cos(lon), 0.0);
	let north = Vec3::new(-sin(lat) * cos(lon), -sin(lat) * sin(lon), cos(lat));
	let horizontal = east * sin(heading) + north * cos(heading);
	let mut v_vec = horizontal * (speed_in * cos(gamma_in)) + r_hat * (speed_in * sin(gamma_in));
	if ground_relative {
		v_vec = v_vec + east * (OMEGA_EARTH * r0 * cos(lat));
	}
	let v = v_vec.norm();
	let r_vec = r_hat * r0;
	let h_vec = r_vec.cross(v_vec);
	let v_radial = v_vec.dot(r_hat);
	let gamma = asin((v_radial / v.max(f64::MIN_POSITIVE)).clamp(-1.0, 1.0));
	let c = conic(r0, v, gamma, h_vec.z / h_vec.norm().max(f64::MIN_POSITIVE));
	let v_circ = sqrt(MU_EARTH / r0);
	let v_esc = sqrt(2.0 * MU_EARTH / r0);

	let perigee_alt = c.r_perigee - R_EARTH;
	let apogee_alt = c.r_apogee - R_EARTH;
	let floor_r = R_EARTH + floor_alt;
	let dv = dv_to_raise_perigee(&c, floor_r);
	let bound = c.energy < 0.0;
	let descending = v_radial < 0.0;
	let straight = c.r_perigee < STRAIGHT_UP_AND_DOWN_WITHIN_M;
	// A path that meets the ground is no orbit, whatever the floor says. A bound path meets it at
	// its low point; an unbound one only can while it is still coming in.
	let meets_ground = c.r_perigee < R_EARTH && (bound || descending);
	let class = if !bound && !meets_ground {
		Class::Escaping
	} else if !meets_ground && perigee_alt >= floor_alt {
		Class::Orbital
	} else if dv.is_some_and(|d| d <= NEAR_ORBITAL_DV) {
		Class::NearOrbital
	} else {
		Class::Suborbital
	};

	let mut b = FindingBuilder::new(
		InstrumentId::OrbitState,
		"The craft is in a real orbit: the lowest point of its path stays above the thin upper air, so it keeps going round.",
	);
	if !bound {
		// An exact parabola (energy zero) is not a bound orbit, but its speed is escape speed to
		// the last bit, so the comparison would read 1.00 and only strain. A path that never
		// closes cannot be called consistent: count it as above escape speed rather than as
		// equal to it.
		b.margin(Margin::new(
			"Speed against escape speed",
			v.max(v_esc.next_up()),
			v_esc,
			Unit::KilometrePerSecond,
		));
	}
	if meets_ground {
		b.margin(Margin::new(
			"Keeping the lowest point of the path above the ground",
			1.0,
			0.0,
			Unit::Ratio,
		));
	}
	// With the floor at the ground, the margin below would read 0 over a negative number, which
	// the verdict rule counts as room to spare; the margin above says it instead.
	if !meets_ground || floor_alt > 0.0 {
		b.margin(Margin::new(
			"Lowest point of the path against the orbit floor",
			floor_alt,
			perigee_alt,
			Unit::Kilometre,
		));
	}

	b.fact(Fact::new(
		"speed_inertial",
		"Speed against the stars",
		v,
		Unit::KilometrePerSecond,
	));
	b.fact(Fact::new(
		"flight_path_angle_inertial",
		"Climb angle against the stars",
		gamma,
		Unit::Radian,
	));
	b.fact(Fact::new(
		"circular_speed",
		"Speed of a circular orbit at this height",
		v_circ,
		Unit::KilometrePerSecond,
	));
	b.fact(Fact::new(
		"escape_speed",
		"Speed needed to leave Earth from this height",
		v_esc,
		Unit::KilometrePerSecond,
	));
	b.fact(Fact::new(
		"eccentricity",
		"How stretched the path is (0 is a circle)",
		c.e,
		Unit::Ratio,
	));
	b.fact(Fact::new(
		"perigee_altitude",
		"Lowest point of the path (perigee), height above ground",
		perigee_alt,
		Unit::Kilometre,
	));
	if c.r_apogee.is_finite() {
		b.fact(Fact::new(
			"apogee_altitude",
			"Highest point of the path (apogee), height above ground",
			apogee_alt,
			Unit::Kilometre,
		));
		b.fact(Fact::new(
			"semi_major_axis",
			"Average radius of the path (semi-major axis)",
			c.a,
			Unit::Kilometre,
		));
		// A straight line has no going round.
		if !straight {
			b.fact(Fact::new(
				"period",
				"Time to go round once",
				c.period,
				Unit::Minute,
			));
		}
	}
	// A straight line has no plane, so no tilt.
	if !straight {
		b.fact(Fact::new(
			"inclination",
			"Tilt of the path against the equator",
			c.inclination,
			Unit::Radian,
		));
	}
	b.fact(Fact::new(
		"specific_energy",
		"Orbital energy per kilogram",
		c.energy,
		Unit::Ratio,
	));
	if let Some(d) = dv {
		b.fact(Fact::new(
			"speed_shortfall",
			"Speed to add at the highest point to lift the lowest point to the orbit floor",
			d,
			Unit::MetrePerSecond,
		));
	}

	b.assume(Some("speed_frame"), if ground_relative {
		"The speed you gave is measured against the ground, so the Earth's spin was added to get the speed against the stars."
	} else {
		"The speed you gave is measured against the stars, the frame orbits are defined in."
	});
	// The tilt of the orbit is not an input: it follows from where the craft is and which way it
	// moves. Say so, and say when those were never given, so a tilt of 0 degrees from the defaults
	// is not read as a finding.
	let unset: Vec<&str> = ["latitude", "heading"]
		.into_iter()
		.filter(|k| inp.defaulted.iter().any(|d| d == k))
		.collect();
	b.assume(
		Some("heading"),
		&format!(
			"The orbit's tilt to the equator, {}, follows from the latitude ({}) and the direction of travel ({}) through cos(tilt) = cos(latitude) × sin(direction).{}",
			Unit::Radian.show(c.inclination),
			Unit::Radian.show(lat),
			Unit::Radian.show(heading),
			if unset.is_empty() {
				String::new()
			} else {
				format!(
					" The {} {} not given and took {} default ({}), so this tilt says nothing about the real orbit: give the craft's latitude and direction, or a direction that solves the formula for the reported tilt.",
					unset.join(" and the "),
					if unset.len() == 1 { "was" } else { "were" },
					if unset.len() == 1 { "its" } else { "their" },
					if unset.len() == 1 && unset[0] == "latitude" {
						"the equator"
					} else if unset.len() == 1 {
						"due east"
					} else {
						"the equator, due east"
					}
				)
			}
		),
	);
	b.assume(None, "The Earth is a perfect sphere and nothing but Earth's gravity acts on the craft from this moment on.");
	b.assume(
		Some("orbit_floor"),
		&format!(
			"A path counts as an orbit only if its lowest point is at least {} above the sea, and a path that meets the ground never counts.",
			Unit::Kilometre.show(floor_alt)
		),
	);

	// Difficulties: how far each ingredient is from an orbit.
	let speed_gap = ((v_circ - v) / v_circ).max(0.0);
	let height_gap = if perigee_alt < floor_alt {
		((floor_alt - perigee_alt) / (floor_alt + R_EARTH)).min(1.0)
	} else {
		0.0
	};
	b.difficulty(
		"Speed, not height, keeps a craft up",
		"Going up is easy compared with going sideways fast enough: at 7.8 km/s sideways the ground curves away as fast as the craft falls, so it never lands. Everything short of that speed comes back down.",
		0.15 + speed_gap * 4.0,
	);
	b.difficulty(
		"The lowest point of the path",
		"What matters is the lowest point of the path, not the current height. A craft can be high now and still be on a path that dips into the air or the ground on the far side of the Earth.",
		0.1 + height_gap * 4.0,
	);

	// Geometry: ground track, perigee and apogee. A craft going straight up or down has no
	// ground track beyond the spot it is over.
	if !straight {
		let arc = Arc::new(&c, r0, v_radial, h_vec, r_hat, lon, lat);
		b.geometry.paths.push(Path {
			role: GeometryRole::GroundTrack,
			label: "Ground track (the point on the ground below the craft)".to_owned(),
			points: arc.ground_track(),
		});
		if arc.theta_perigee < arc.theta_end && perigee_alt > 0.0 {
			b.geometry.points.push(marker_at(
				&arc,
				arc.theta_perigee,
				"Lowest point of the path",
			));
		}
		if c.r_apogee.is_finite() && arc.theta_apogee < arc.theta_end {
			b.geometry.points.push(marker_at(
				&arc,
				arc.theta_apogee,
				"Highest point of the path",
			));
		}
	}
	b.geometry.points.push(marker(
		GeometryRole::Place,
		"Where the craft is now",
		lat,
		lon,
		alt,
		0.0,
	));

	let class_name = match class {
		Class::Orbital => "orbital",
		Class::NearOrbital => "near-orbital",
		Class::Suborbital => "suborbital",
		Class::Escaping => "escaping",
	};
	b.fact(Fact::new(
		"class",
		&format!(
			"Kind of path: {class_name} (0 suborbital, 1 near-orbital, 2 orbital, 3 escaping)"
		),
		match class {
			Class::Suborbital => 0.0,
			Class::NearOrbital => 1.0,
			Class::Orbital => 2.0,
			Class::Escaping => 3.0,
		},
		Unit::Count,
	));

	let summary = move |verdict: Verdict, _m: &[Margin]| {
		match class {
			Class::Orbital => {
				let tail = if verdict == Verdict::Strained {
					" Its lowest point is only just above the floor, so thin air would pull it down soon."
				} else {
					""
				};
				format!(
					"This is an orbital path: it runs between {} and {} above the sea and goes round once every {}.{tail}",
					Unit::Kilometre.show(perigee_alt),
					Unit::Kilometre.show(apogee_alt),
					Unit::Minute.show(c.period)
				)
			}
			Class::NearOrbital => {
				format!(
					"This path is just short of an orbit: it climbs to {} but its lowest point is {}, so the craft comes back down within one lap unless it fires its engine again. About {} more speed at the top would make it a real orbit.",
					Unit::Kilometre.show(apogee_alt),
					if perigee_alt < 0.0 {
						format!("{} below the ground", Unit::Kilometre.show(-perigee_alt))
					} else {
						Unit::Kilometre.show(perigee_alt)
					},
					Unit::MetrePerSecond.show(dv.unwrap_or(0.0)),
				)
			}
			// Unbound and on its way in: faster than escape speed, but headed for the ground.
			Class::Suborbital if !bound => {
				format!(
					"This craft is on its way in, not orbiting: it moves at {}, faster than the {} needed to leave Earth, but it is coming down and its path meets the ground.",
					Unit::KilometrePerSecond.show(v),
					Unit::KilometrePerSecond.show(v_esc),
				)
			}
			Class::Suborbital if straight => {
				if descending {
					format!(
						"This craft is falling straight toward the ground: it has no sideways motion, so its path is a straight line from a highest point of {} that is already behind it. Staying up takes sideways speed.",
						Unit::Kilometre.show(apogee_alt)
					)
				} else {
					format!(
						"This craft has no sideways motion, so it goes no higher than {} and then falls straight back to the ground. Staying up takes sideways speed.",
						Unit::Kilometre.show(apogee_alt)
					)
				}
			}
			Class::Suborbital => {
				if descending {
					format!(
						"This is a suborbital arc: it is past its highest point, {}, and is coming back down; it is {} short of the speed for a circular orbit at this height.",
						Unit::Kilometre.show(apogee_alt),
						pct(speed_gap)
					)
				} else {
					format!(
						"This is a suborbital arc: it reaches {} and then comes back down; it is {} short of the speed for a circular orbit at this height.",
						Unit::Kilometre.show(apogee_alt),
						pct(speed_gap)
					)
				}
			}
			Class::Escaping => {
				let relation = if v > v_esc {
					"faster than"
				} else {
					"at or above"
				};
				format!(
					"This craft is moving at {}, {relation} the {} needed to leave Earth, so its path never closes into an orbit.",
					Unit::KilometrePerSecond.show(v),
					Unit::KilometrePerSecond.show(v_esc),
				)
			}
		}
	};
	Ok(b.finish(summary, limits, inp))
}

/// A conic arc swept from the starting point, with helpers to place points on the globe.
struct Arc {
	p: f64,
	ec: f64,
	es: f64,
	e: f64,
	nu0: f64,
	n: f64,
	m0: f64,
	h: f64,
	p_hat: Vec3,
	q_hat: Vec3,
	lon0: f64,
	theta_end: f64,
	theta_perigee: f64,
	theta_apogee: f64,
}

impl Arc {
	#[allow(clippy::too_many_arguments)]
	fn new(
		c: &Conic,
		r0: f64,
		v_radial: f64,
		h_vec: Vec3,
		r_hat: Vec3,
		lon0: f64,
		_lat: f64,
	) -> Self {
		let h_hat = h_vec.unit();
		let q_hat = h_hat.cross(r_hat);
		let ec = c.p / r0 - 1.0;
		let es = v_radial * c.h / MU_EARTH;
		let nu0 = atan2(es, ec);
		let (n, m0) = if c.e < 1.0 && c.a.is_finite() {
			let n = sqrt(MU_EARTH / (c.a * c.a * c.a));
			(n, mean_anomaly(c.e, nu0))
		} else {
			(0.0, 0.0)
		};
		let mut arc = Self {
			p: c.p,
			ec,
			es,
			e: c.e,
			nu0,
			n,
			m0,
			h: c.h,
			p_hat: r_hat,
			q_hat,
			lon0,
			theta_end: TAU,
			theta_perigee: wrap_tau(-nu0),
			theta_apogee: wrap_tau(PI - nu0),
		};
		// Walk until the path hits the ground or goes round once (or, for escape, gets far away).
		let steps = 2880;
		let limit = if c.e < 1.0 { TAU } else { 3.0 };
		let mut end = limit;
		for i in 1..=steps {
			let th = limit * f64::from(i) / f64::from(steps);
			let r = arc.radius(th);
			if r <= R_EARTH || r > 30.0 * R_EARTH {
				end = th;
				break;
			}
		}
		arc.theta_end = end;
		arc
	}

	fn radius(&self, theta: f64) -> f64 {
		let d = 1.0 + self.ec * cos(theta) - self.es * sin(theta);
		if d <= 1e-12 {
			f64::INFINITY
		} else {
			self.p / d
		}
	}

	/// Time since the start at swept angle `theta`, s.
	fn time(&self, theta: f64) -> f64 {
		if self.e < 1.0 && self.n > 0.0 {
			let m = mean_anomaly(self.e, self.nu0 + theta);
			wrap_tau(m - self.m0) / self.n
		} else {
			// Open path: integrate dt = r² / h dθ with the midpoint rule.
			let steps = 400;
			let dth = theta / f64::from(steps);
			(0..steps)
				.map(|i| {
					let r = self.radius((f64::from(i) + 0.5) * dth);
					r * r / self.h * dth
				})
				.sum()
		}
	}

	fn point(&self, theta: f64, clamp_to_ground: bool) -> GeoPoint {
		let r = self.radius(theta);
		let pos = (self.p_hat * cos(theta) + self.q_hat * sin(theta)) * r;
		let t = self.time(theta);
		let lat = asin((pos.z / r).clamp(-1.0, 1.0));
		let lon = atan2(pos.y, pos.x) - OMEGA_EARTH * t;
		let alt = if clamp_to_ground {
			(r - R_EARTH).max(0.0)
		} else {
			r - R_EARTH
		};
		let _ = self.lon0;
		GeoPoint::from_rad(lat, lon, alt, t)
	}

	fn ground_track(&self) -> Vec<GeoPoint> {
		let n = 360;
		let pts: Vec<GeoPoint> = (0..=n)
			.map(|i| self.point(self.theta_end * f64::from(i) / f64::from(n), true))
			.collect();
		thin(pts, 361)
	}
}

fn marker_at(arc: &Arc, theta: f64, label: &str) -> crate::geo::Marker {
	crate::geo::Marker {
		role: GeometryRole::Event,
		label: label.to_owned(),
		at: arc.point(theta, true),
	}
}

/// Mean anomaly for an elliptical orbit at true anomaly `nu`.
fn mean_anomaly(e: f64, nu: f64) -> f64 {
	let ecc = atan2(sqrt((1.0 - e * e).max(0.0)) * sin(nu), e + cos(nu));
	ecc - e * sin(ecc)
}
