//! `sun.shadow`: where is the sun for a time and place, what shadow does it cast, and at what
//! times of day would an observed shadow be consistent?
//!
//! # Formulas
//!
//! Solar position follows the NOAA Solar Calculator equations (Meeus, *Astronomical Algorithms*,
//! 2nd ed., ch. 25 and 28): geometric mean longitude and anomaly of the Sun, equation of centre,
//! apparent longitude, obliquity, declination, equation of time, hour angle, then
//! `cos z = sin φ sin δ + cos φ cos δ cos H`. A shadow of a vertical object of height `h` is
//! `h / tan(elevation)` long and points directly away from the sun. Accuracy is about 0.01°
//! for dates within a century of 2000; atmospheric refraction (under 0.6° at the horizon, about
//! 0.02° at 40° elevation) is not included. Checked against NREL's Solar Position Algorithm
//! worked example (Reda & Andreas, 2004).
//!
//! # Low sun
//!
//! [`LOW_SUN_ELEVATION`] is the one threshold for whether a shadow can be judged. The verdict, the
//! summary and the search for times of day all use it. Within it of the horizon, on either side,
//! the check says "can't tell": the bending of light by the air, which is not modelled, moves the
//! sun by about half a degree there, and a shadow that long changes greatly with a small change in
//! the sun's angle.

use crate::error::EngineError;
use crate::error::Result;
use crate::finding::Fact;
use crate::finding::Finding;
use crate::finding::FindingBuilder;
use crate::finding::Margin;
use crate::finding::TimeWindow;
use crate::finding::Verdict;
use crate::geo::GeoPoint;
use crate::geo::GeometryRole;
use crate::geo::Path;
use crate::geo::destination;
use crate::geo::marker;
use crate::input::InputSpec;
use crate::input::Resolved;
use crate::input::Source;
use crate::instrument::Formula;
use crate::instrument::InstrumentId;
use crate::instrument::InstrumentSpec;
use crate::instruments::place_inputs;
use crate::instruments::wikipedia;
use crate::math::DAY;
use crate::math::PI;
use crate::math::TAU;
use crate::math::asin;
use crate::math::atan2;
use crate::math::cos;
use crate::math::rad;
use crate::math::sin;
use crate::math::tan;
use crate::math::wrap_pi;
use crate::math::wrap_tau;
use crate::unit::Unit;

/// The least height of the sun above the horizon at which this model will judge a shadow, radians
/// (one degree). It is the one threshold that the verdict, the summary and the search for times of
/// day share.
///
/// Below it a vertical object's shadow is longer than about 57 times its height, and how far the
/// air bends the sun's light near the horizon, which is not modelled, changes the length by more
/// than a measurement allowance. For the same reason the sun may still be in view up to the same
/// distance below the horizon. The check says "can't tell" throughout that band.
pub const LOW_SUN_ELEVATION: f64 = core::f64::consts::PI / 180.0;

/// Where the sun is, all angles in radians.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SunPosition {
	/// Compass direction of the sun, clockwise from north.
	pub azimuth: f64,
	/// Angle of the sun above the horizon.
	pub elevation: f64,
	/// The sun's declination: the latitude at which it is directly overhead.
	pub declination: f64,
	/// Longitude at which the sun is directly overhead.
	pub subsolar_longitude: f64,
}

/// Seconds since 1970-01-01T00:00Z for a civil date (proleptic Gregorian calendar, UTC).
pub fn epoch_seconds(year: i64, month: i64, day: i64, hour: i64, minute: i64, second: i64) -> f64 {
	// Howard Hinnant's days_from_civil algorithm.
	let y = if month <= 2 { year - 1 } else { year };
	let era = y.div_euclid(400);
	let yoe = y - era * 400;
	let mp = (month + 9) % 12;
	let doy = (153 * mp + 2) / 5 + day - 1;
	let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
	let days = era * 146_097 + doe - 719_468;
	(days * 86_400 + hour * 3600 + minute * 60 + second) as f64
}

/// The sun's position for `epoch` seconds (UTC) at latitude `lat` and longitude `lon` (radians).
#[allow(clippy::inconsistent_digit_grouping, clippy::unreadable_literal)]
pub fn sun_position(epoch: f64, lat: f64, lon: f64) -> SunPosition {
	let jd = epoch / DAY + 2_440_587.5;
	let t = (jd - 2_451_545.0) / 36_525.0;
	let l0 = wrap_deg(280.46646 + t * (36_000.76983 + t * 0.000_303_2));
	let m_deg = 357.52911 + t * (35_999.05029 - 0.000_153_7 * t);
	let ecc = 0.016_708_634 - t * (0.000_042_037 + 0.000_000_126_7 * t);
	let m = rad(m_deg);
	let centre = sin(m) * (1.914_602 - t * (0.004_817 + 0.000_014 * t))
		+ sin(2.0 * m) * (0.019_993 - 0.000_101 * t)
		+ sin(3.0 * m) * 0.000_289;
	let omega = rad(125.04 - 1934.136 * t);
	let lambda = rad(l0 + centre - 0.00569 - 0.00478 * sin(omega));
	let mean_obliquity =
		23.0 + (26.0 + (21.448 - t * (46.815 + t * (0.00059 - t * 0.001_813))) / 60.0) / 60.0;
	let eps = rad(mean_obliquity + 0.00256 * cos(omega));
	let dec = asin(sin(eps) * sin(lambda));

	let y = tan(eps / 2.0).powi(2);
	let l0r = rad(l0);
	let eot_min = 4.0
		* crate::math::deg(
			y * sin(2.0 * l0r) - 2.0 * ecc * sin(m) + 4.0 * ecc * y * sin(m) * cos(2.0 * l0r)
				- 0.5 * y * y * sin(4.0 * l0r)
				- 1.25 * ecc * ecc * sin(2.0 * m),
		);
	let minutes = epoch.rem_euclid(DAY) / 60.0;
	let lon_deg = crate::math::deg(lon);
	let true_solar = (minutes + eot_min + 4.0 * lon_deg).rem_euclid(1440.0);
	let hour_angle = rad(true_solar / 4.0 - 180.0);
	let cos_zenith = sin(lat) * sin(dec) + cos(lat) * cos(dec) * cos(hour_angle);
	let zenith = crate::math::acos(cos_zenith.clamp(-1.0, 1.0));
	let az_from_south = atan2(
		sin(hour_angle),
		cos(hour_angle) * sin(lat) - tan(dec) * cos(lat),
	);
	let subsolar_deg = (720.0 - minutes - eot_min) / 4.0;
	SunPosition {
		azimuth: wrap_tau(az_from_south + PI),
		elevation: PI / 2.0 - zenith,
		declination: dec,
		subsolar_longitude: wrap_pi(rad(subsolar_deg)),
	}
}

fn wrap_deg(d: f64) -> f64 {
	d.rem_euclid(360.0)
}

pub(crate) fn spec() -> InstrumentSpec {
	let noaa = || {
		Source::new(
			"NOAA Global Monitoring Laboratory, Solar Calculator equations",
			"https://gml.noaa.gov/grad/solcalc/calcdetails.html",
		)
	};
	let mut inputs = vec![
		InputSpec::setting("time", "Date and time (UTC)", Unit::EpochSeconds, (-2.2e9, 4.1e9), epoch_seconds(2026, 6, 21, 12, 0, 0))
			.help("The moment of the observation, as seconds since 1 January 1970 at 00:00 UTC (Coordinated Universal Time, the world's reference clock). Local time must be converted to UTC first."),
	];
	inputs.extend(place_inputs("", "Place", 28.5, -80.6));
	inputs.extend([
		InputSpec::quantity("object_height", "Height of the object casting the shadow", Unit::Metre, (0.0, 1.0e5), (0.9, 1.0, 1.1))
			.help("How tall the vertical object is. Only used to give the length of its shadow.")
			.source(Source::note("Example: a 1 m post")),
		InputSpec::setting("observed_shadow_length", "Observed shadow length", Unit::Metre, (0.0, 1.0e6), 0.0)
			.help("The length of the shadow that was seen. Use 0 if the length is not part of the claim."),
		InputSpec::setting("observed_shadow_bearing", "Observed shadow direction", Unit::Radian, (0.0, TAU), 0.0)
			.help("The compass direction the shadow points, clockwise from north (a shadow pointing north is 0°, east is 90°)."),
		InputSpec::setting("bearing_tolerance", "How exactly the direction was measured", Unit::Radian, (0.0, PI), 0.0)
			.help("How far the observed direction may be off. Use 0 if the direction is not part of the claim."),
		InputSpec::quantity("length_tolerance", "How exactly the length was measured", Unit::Fraction, (0.0, 1.0), (0.03, 0.08, 0.15))
			.help("The fraction by which the observed length may be off, for example from perspective in a photo.")
			.source(Source::note("Typical error when scaling a shadow from a photo")),
	]);
	InstrumentSpec {
		id: InstrumentId::SunShadow,
		title: "Where was the sun?".to_owned(),
		question: "For a time and a place, where is the sun, what shadow would a vertical object cast, and at what times of that day would an observed shadow be consistent?".to_owned(),
		claim: "The observed shadow matches where the sun was at that time and place.".to_owned(),
		inputs,
		limits: vec![
			"Atmospheric refraction is ignored, so the sun appears up to half a degree higher near the horizon than computed.".to_owned(),
			"Shadows are those of a vertical object on level ground; sloped ground, tilted objects and the sun's size (which blurs shadow edges) are ignored.".to_owned(),
			"Accuracy of the sun's position is about 0.01° within a century of the year 2000.".to_owned(),
			"With the sun lower than 1° above the horizon this check does not judge shadows: they are longer than about 57 times the object's height, and how air bends light near the horizon, which is not worked out here, changes them by more than the measurement allowance. It says \"can't tell\" there, and down to 1° below the horizon, rather than that no shadow was cast.".to_owned(),
			"Time zones and daylight saving must be converted to UTC by the caller; a clock error shifts the answer at 15° of sun direction per hour.".to_owned(),
		],
		formulas: vec![
			Formula::new("cos z = sin φ sin δ + cos φ cos δ cos H", "Sun's angle from straight overhead", noaa()),
			Formula::new("L = h / tan(elevation)", "Shadow length of a vertical object", wikipedia("Shadow")),
			Formula::new("Meeus, Astronomical Algorithms, 2nd ed., ch. 25, 28", "Declination and equation of time", Source::new("Willmann-Bell", "https://en.wikipedia.org/wiki/Astronomical_Algorithms")),
		],
	}
}

pub(crate) fn run(r: &Resolved, limits: &[String]) -> Result<Finding> {
	let t = r.v("time");
	let (lat, lon) = (r.v("latitude"), r.v("longitude"));
	let height = r.v("object_height");
	let obs_len = r.v("observed_shadow_length");
	let obs_bearing = r.v("observed_shadow_bearing");
	let bearing_tol = r.v("bearing_tolerance");
	let len_tol = r.v("length_tolerance");
	if !(t.is_finite() && lat.is_finite() && lon.is_finite()) {
		return Err(EngineError::inconsistent(
			"the time and place must be finite numbers",
		));
	}
	let sp = spec();
	let sun = sun_position(t, lat, lon);
	let up = sun.elevation >= LOW_SUN_ELEVATION;
	let sun_up = sun.elevation > 0.0;
	// Within the threshold of the horizon on either side, nothing here can be tested.
	let near_horizon = !up && sun.elevation > -LOW_SUN_ELEVATION;
	let shadow_len = if sun_up {
		height / tan(sun.elevation)
	} else {
		f64::NAN
	};
	let shadow_dir = wrap_tau(sun.azimuth + PI);
	let claims_length = obs_len > 0.0;
	let claims_bearing = bearing_tol > 0.0;

	let mut b = FindingBuilder::new(InstrumentId::SunShadow, &sp.claim);
	b.fact(Fact::new(
		"sun_azimuth",
		"Compass direction of the sun (clockwise from north)",
		sun.azimuth,
		Unit::Radian,
	));
	b.fact(Fact::new(
		"sun_elevation",
		"Height of the sun above the horizon",
		sun.elevation,
		Unit::Radian,
	));
	b.fact(Fact::new(
		"declination",
		"Latitude where the sun is directly overhead (declination)",
		sun.declination,
		Unit::Radian,
	));
	b.fact(Fact::new(
		"subsolar_longitude",
		"Longitude where the sun is directly overhead",
		sun.subsolar_longitude,
		Unit::Radian,
	));
	if up {
		b.fact(Fact::new(
			"shadow_length",
			"Shadow length of the object",
			shadow_len,
			Unit::Metre,
		));
		b.fact(Fact::new(
			"shadow_bearing",
			"Compass direction the shadow points",
			shadow_dir,
			Unit::Radian,
		));
	}

	if claims_length || claims_bearing {
		match (up, near_horizon) {
			// No margin is added, so the verdict is "can't tell" and the summary says why.
			(false, true) => {}
			// Clearly below the horizon: there is no sun shadow.
			(false, false) => {
				b.margin(Margin::new(
					"Sunlight needed to cast a shadow against sunlight available",
					1.0,
					0.0,
					Unit::Ratio,
				));
			}
			(true, _) => {
				if claims_length {
					b.margin(Margin::new(
						"Gap between the observed shadow length and the computed one, against the measurement allowance",
						(shadow_len - obs_len).abs(),
						len_tol * obs_len,
						Unit::Metre,
					));
				}
				if claims_bearing {
					let gap = wrap_pi(shadow_dir - obs_bearing).abs();
					b.margin(Margin::new("Gap between the observed shadow direction and the computed one, against the measurement allowance", gap, bearing_tol, Unit::Radian));
				}
			}
		}
	}

	// Which times of the local solar day would give this shadow?
	let mut windows = Vec::new();
	if claims_length || claims_bearing {
		let lon_s = lon / TAU * DAY;
		let day_start = ((t + lon_s) / DAY).floor() * DAY - lon_s;
		let step = 30.0;
		let mut open: Option<f64> = None;
		let mut last = day_start;
		let n = (DAY / step) as i64;
		for i in 0..=n {
			let ts = day_start + step * i as f64;
			let s = sun_position(ts, lat, lon);
			let mut ok = s.elevation >= LOW_SUN_ELEVATION;
			if ok && claims_bearing {
				ok = wrap_pi(wrap_tau(s.azimuth + PI) - obs_bearing).abs() <= bearing_tol;
			}
			if ok && claims_length {
				ok = (height / tan(s.elevation) - obs_len).abs() <= len_tol * obs_len;
			}
			match (ok, open) {
				(true, None) => open = Some(ts),
				(false, Some(start)) => {
					windows.push(TimeWindow {
						label: "Times of day this shadow would fit".to_owned(),
						start_s: start,
						end_s: last,
					});
					open = None;
				}
				_ => {}
			}
			last = ts;
		}
		if let Some(start) = open {
			windows.push(TimeWindow {
				label: "Times of day this shadow would fit".to_owned(),
				start_s: start,
				end_s: last,
			});
		}
	}
	b.windows = windows;

	b.assume(None, "The object is vertical and stands on level ground; the sun is a point; air does not bend its light.");
	b.assume(
		Some("time"),
		"The time you gave is in UTC (Coordinated Universal Time).",
	);

	b.difficulty(
		"Getting the clock right",
		"The sun moves 15° across the sky every hour, so a clock that is off by 4 minutes shifts the sun by a degree, and a time zone error of one hour turns every shadow by 15°.",
		0.4,
	);
	b.difficulty(
		"Measuring a shadow",
		"Shadow lengths from photos depend on camera angle and ground slope, and long shadows near sunrise and sunset change length quickly with time.",
		if claims_length { 0.4 } else { 0.1 },
	);
	b.difficulty(
		"Many times fit one shadow",
		"The same shadow direction occurs at a similar time on other dates, and the same length twice a day (morning and afternoon). Direction and length together narrow it down.",
		0.2,
	);

	if up {
		let reach = shadow_len.min(2_000.0);
		let end = destination(lat, lon, shadow_dir, reach);
		b.geometry.paths.push(Path {
			role: GeometryRole::Direction,
			label: "Direction of the shadow (drawn up to 2 km)".to_owned(),
			points: vec![
				GeoPoint::from_rad(lat, lon, 0.0, 0.0),
				GeoPoint::from_rad(end.0, end.1, 0.0, 0.0),
			],
		});
	}
	b.geometry
		.points
		.push(marker(GeometryRole::Place, "Place", lat, lon, 0.0, 0.0));
	b.geometry.points.push(marker(
		GeometryRole::Event,
		"Point on Earth directly under the sun",
		sun.declination,
		sun.subsolar_longitude,
		0.0,
		0.0,
	));

	let n_windows = b.windows.len();
	let summary = move |verdict: Verdict, _m: &[Margin]| {
		if near_horizon {
			let claimed = claims_length || claims_bearing;
			return if sun_up {
				format!(
					"The sun was only {} above the horizon at that time and place. Shadows with the sun that low depend on how air bends its light, which this check does not work out, so {}. By straight lines alone a vertical object would cast a shadow {} long, pointing {}.",
					Unit::Radian.show(sun.elevation),
					if claimed {
						"it cannot say whether the observed shadow fits"
					} else {
						"no shadow length can be relied on"
					},
					Unit::Metre.show(shadow_len),
					Unit::Radian.show(shadow_dir)
				)
			} else {
				format!(
					"The sun was {} below the horizon at that time and place, close enough to it that the bending of light by the air, which this check does not work out, may still have kept it in view. {}",
					Unit::Radian.show(-sun.elevation),
					if claimed {
						"It cannot say whether a shadow would have been cast."
					} else {
						"It cannot say whether there was a sun shadow."
					}
				)
			};
		}
		if !(claims_length || claims_bearing) {
			return if up {
				format!(
					"The sun is {} above the horizon, in the direction {} (clockwise from north). A vertical object would cast a shadow {} per metre of height, pointing {}. No observed shadow was given to compare against.",
					Unit::Radian.show(sun.elevation),
					Unit::Radian.show(sun.azimuth),
					Unit::Metre.show(1.0 / tan(sun.elevation)),
					Unit::Radian.show(shadow_dir)
				)
			} else {
				"The sun is below the horizon at that time and place, so there is no sun shadow. No observed shadow was given to compare against.".to_owned()
			};
		}
		match verdict {
			Verdict::Holds | Verdict::Strained => format!(
				"The observed shadow fits the sun's position: the sun was {} up and the shadow should point {}{}. {}",
				Unit::Radian.show(sun.elevation),
				Unit::Radian.show(shadow_dir),
				if up && claims_length { format!(" and be {} long", Unit::Metre.show(shadow_len)) } else { String::new() },
				if verdict == Verdict::Strained { "The match uses most of the measurement allowance." } else { "" }
			),
			Verdict::Breaks if !up => "The sun was below the horizon at that time and place, so no sun shadow would exist.".to_owned(),
			Verdict::Breaks => format!(
				"The observed shadow does not fit: at that time and place the shadow should point {}{}. {}",
				Unit::Radian.show(shadow_dir),
				if claims_length { format!(" and be {} long", Unit::Metre.show(shadow_len)) } else { String::new() },
				if n_windows > 0 { format!("It would fit at other times of that day ({} window{}, see the list of times).", n_windows, if n_windows == 1 { "" } else { "s" }) } else { "It would not fit at any time that day.".to_owned() }
			),
			Verdict::CantTell => "The sun's position could not be worked out from these values.".to_owned(),
		}
	};
	Ok(b.finish(summary, limits, r))
}
