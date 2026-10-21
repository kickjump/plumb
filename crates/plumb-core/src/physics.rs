//! The limits of bodies, sound and the sun.

use crate::geo::angular_difference;
use crate::geo::normalise_degrees;
use crate::model::LngLat;
use crate::model::Mode;

/// Fastest plausible average speed over `distance_m` for `mode`, metres per second.
///
/// On foot this is an all-out effort by a fit, untrained adult: 6.5 m/s over 100 m, decaying
/// with a Riegel-style power law (≈5.5 m/s over 400 m, ≈4.7 m/s over 1.5 km). Wheeled modes use
/// urban averages that already include junctions and stops.
pub fn max_speed(mode: Mode, distance_m: f64) -> f64 {
	match mode {
		Mode::Foot => 6.5 * (distance_m.max(100.0) / 100.0).powf(-0.12),
		Mode::Bicycle => 8.0,
		Mode::Transit => 13.0,
		Mode::Vehicle => 11.0,
	}
}

/// How hard a claimed movement pulls on the physics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tension {
	/// Under 60% of the limit.
	Slack,
	/// 60–85% of the limit.
	Taut,
	/// 85–100% of the limit.
	Strained,
	/// Beyond the limit.
	Broken,
}

/// Grades the share of the physical limit a claim uses.
pub fn tension_of(ratio: f64) -> Tension {
	if ratio > 1.0 {
		Tension::Broken
	} else if ratio > 0.85 {
		Tension::Strained
	} else if ratio > 0.6 {
		Tension::Taut
	} else {
		Tension::Slack
	}
}

/// One claimed movement tested against the clock.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LegPhysics {
	/// Length of the fastest route, metres.
	pub route_length: f64,
	/// Route length stretched by crowd slow-downs, metres of free-flow travel.
	pub effective_length: f64,
	/// Seconds between the two claimed sightings.
	pub available: f64,
	/// Seconds the route takes at the fastest plausible speed.
	pub minimum_time: f64,
	/// `minimum_time / available`. Above 1 the claim cannot be true for this mode.
	pub ratio: f64,
	/// Average speed the claim demands, metres per second.
	pub required_speed: f64,
	/// The grade.
	pub tension: Tension,
}

/// Tests a leg: can `mode` cover `effective_length` in `available_s`?
pub fn leg_physics(
	route_length: f64,
	effective_length: f64,
	available_s: f64,
	mode: Mode,
) -> LegPhysics {
	let minimum_time = effective_length / max_speed(mode, route_length);
	let ratio = if available_s > 0.0 {
		minimum_time / available_s
	} else {
		f64::INFINITY
	};
	let required_speed = if available_s > 0.0 {
		effective_length / available_s
	} else {
		f64::INFINITY
	};
	LegPhysics {
		route_length,
		effective_length,
		available: available_s,
		minimum_time,
		ratio,
		required_speed,
		tension: tension_of(ratio),
	}
}

/// Plain-language gait for a sustained average speed on foot.
pub fn gait_for(speed: f64) -> &'static str {
	match speed {
		s if s <= 1.6 => "a walk",
		s if s <= 2.4 => "a brisk walk",
		s if s <= 3.6 => "a jog",
		s if s <= 5.0 => "a hard run",
		s if s <= 7.0 => "a flat-out sprint",
		_ => "nothing human",
	}
}

const WEIDMANN_GAMMA: f64 = 1.913;
const JAM_DENSITY: f64 = 5.4;

/// Fraction of free walking speed possible at a crowd density (people per m²), from
/// Weidmann's (1993) fundamental diagram. Optimistic for someone trying to run.
pub fn crowd_speed_factor(density_per_m2: f64) -> f64 {
	if density_per_m2 <= 0.0 {
		return 1.0;
	}
	if density_per_m2 >= JAM_DENSITY {
		return 0.0;
	}
	1.0 - (-WEIDMANN_GAMMA * (1.0 / density_per_m2 - 1.0 / JAM_DENSITY)).exp()
}

/// Speed of sound in dry air, metres per second.
pub fn speed_of_sound(temperature_c: f64) -> f64 {
	331.3 * (1.0 + temperature_c / 273.15).sqrt()
}

/// Distance band implied by a flash-to-bang delay.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SoundRange {
	/// Distance from camera to source, metres.
	pub radius: f64,
	/// Half-width of the band, metres.
	pub uncertainty: f64,
	/// Speed of sound used, m/s.
	pub speed: f64,
}

/// Light arrives effectively instantly, so the flash-to-bang gap is the sound's travel time.
pub fn sound_range(delay_s: f64, delay_uncertainty_s: f64, temperature_c: f64) -> SoundRange {
	let speed = speed_of_sound(temperature_c);
	SoundRange {
		radius: delay_s * speed,
		uncertainty: delay_uncertainty_s * speed,
		speed,
	}
}

const RAD: f64 = std::f64::consts::PI / 180.0;
const MS_PER_DAY: f64 = 86_400_000.0;

/// Where the sun is: azimuth clockwise from north, altitude above the horizon, degrees.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SunPosition {
	/// Degrees clockwise from north.
	pub azimuth: f64,
	/// Degrees above the horizon.
	pub altitude: f64,
}

/// Solar position from the NOAA solar calculator equations (Meeus, simplified). Accurate to
/// about 0.1° between 1800 and 2100. Refraction is ignored.
pub fn sun_position(epoch_ms: i64, at: LngLat) -> SunPosition {
	let (lng, lat) = (at.lng(), at.lat());
	let epoch_ms = epoch_ms as f64;
	let julian_day = epoch_ms / MS_PER_DAY + 2_440_587.5;
	let t = (julian_day - 2_451_545.0) / 36_525.0;

	let mean_longitude = normalise_degrees(280.46646 + t * (36_000.769_83 + t * 0.000_303_2));
	let mean_anomaly = 357.52911 + t * (35_999.050_29 - 0.000_153_7 * t);
	let eccentricity = 0.016_708_634 - t * (0.000_042_037 + 0.000_000_126_7 * t);
	let m = mean_anomaly * RAD;

	let equation_of_centre = m.sin() * (1.914_602 - t * (0.004_817 + 0.000_014 * t))
		+ (2.0 * m).sin() * (0.019_993 - 0.000_101 * t)
		+ (3.0 * m).sin() * 0.000_289;
	let omega = (125.04 - 1934.136 * t) * RAD;
	let apparent_longitude =
		(mean_longitude + equation_of_centre - 0.00569 - 0.00478 * omega.sin()) * RAD;

	let mean_obliquity =
		23.0 + (26.0 + (21.448 - t * (46.815 + t * (0.00059 - t * 0.001_813))) / 60.0) / 60.0;
	let obliquity = (mean_obliquity + 0.00256 * omega.cos()) * RAD;
	let declination = (obliquity.sin() * apparent_longitude.sin()).asin();

	let y = (obliquity / 2.0).tan().powi(2);
	let l0 = mean_longitude * RAD;
	let equation_of_time_minutes = 4.0
		* (y * (2.0 * l0).sin() - 2.0 * eccentricity * m.sin()
			+ 4.0 * eccentricity * y * m.sin() * (2.0 * l0).cos()
			- 0.5 * y * y * (4.0 * l0).sin()
			- 1.25 * eccentricity * eccentricity * (2.0 * m).sin())
		/ RAD;

	let minutes_into_utc_day = (((epoch_ms % MS_PER_DAY) + MS_PER_DAY) % MS_PER_DAY) / 60_000.0;
	let true_solar_minutes =
		(((minutes_into_utc_day + equation_of_time_minutes + 4.0 * lng) % 1440.0) + 1440.0)
			% 1440.0;
	let hour_angle = (true_solar_minutes / 4.0 - 180.0) * RAD;

	let phi = lat * RAD;
	let cos_zenith =
		phi.sin() * declination.sin() + phi.cos() * declination.cos() * hour_angle.cos();
	let zenith = cos_zenith.clamp(-1.0, 1.0).acos();
	let azimuth_from_south = hour_angle
		.sin()
		.atan2(hour_angle.cos() * phi.sin() - declination.tan() * phi.cos());

	SunPosition {
		azimuth: normalise_degrees(azimuth_from_south / RAD + 180.0),
		altitude: 90.0 - zenith / RAD,
	}
}

/// Direction a vertical object's shadow points along the ground.
pub fn shadow_bearing(sun: SunPosition) -> f64 {
	normalise_degrees(sun.azimuth + 180.0)
}

/// Shadow length of a vertical object of height 1.
pub fn shadow_length_ratio(sun: SunPosition) -> f64 {
	if sun.altitude <= 0.0 {
		f64::INFINITY
	} else {
		1.0 / (sun.altitude * RAD).tan()
	}
}

/// Every daylight window in `[from, to]` during which a vertical object at `at` casts a shadow
/// within `tolerance_deg` of `observed_bearing`: chronolocation, recovering when footage was
/// filmed from its shadows.
pub fn shadow_time_windows(
	from: i64,
	to: i64,
	at: LngLat,
	observed_bearing: f64,
	tolerance_deg: f64,
	step_ms: i64,
) -> Vec<crate::model::TimeRange> {
	let mut windows = Vec::new();
	let mut open: Option<i64> = None;
	let mut time = from;
	while time <= to {
		let sun = sun_position(time, at);
		let matches = sun.altitude > 1.0
			&& angular_difference(shadow_bearing(sun), observed_bearing) <= tolerance_deg;
		match (matches, open) {
			(true, None) => open = Some(time),
			(false, Some(start)) => {
				windows.push(crate::model::TimeRange {
					start,
					end: time - step_ms,
				});
				open = None;
			}
			_ => {}
		}
		time += step_ms;
	}
	if let Some(start) = open {
		windows.push(crate::model::TimeRange { start, end: to });
	}
	windows
}

#[cfg(test)]
mod tests {
	use super::*;

	const GREENWICH: LngLat = LngLat(0.0, 51.4779);

	fn utc(y: i32, mo: u8, d: u8, h: u8, mi: u8) -> i64 {
		jiff::civil::datetime(y as i16, mo as i8, d as i8, h as i8, mi as i8, 0, 0)
			.to_zoned(jiff::tz::TimeZone::UTC)
			.unwrap()
			.timestamp()
			.as_millisecond()
	}

	#[test]
	fn decays_running_speed_with_distance() {
		assert!((max_speed(Mode::Foot, 50.0) - 6.5).abs() < 1e-12);
		assert!((max_speed(Mode::Foot, 400.0) - 5.5).abs() < 0.05);
		assert!((max_speed(Mode::Foot, 1500.0) - 4.7).abs() < 0.05);
	}

	#[test]
	fn grades_tension() {
		assert_eq!(tension_of(0.3), Tension::Slack);
		assert_eq!(tension_of(0.7), Tension::Taut);
		assert_eq!(tension_of(1.0), Tension::Strained);
		assert_eq!(tension_of(1.01), Tension::Broken);
		let easy = leg_physics(683.0, 683.0, 200.0, Mode::Foot);
		assert!((easy.required_speed - 3.415).abs() < 0.005);
		assert_eq!(easy.tension, Tension::Taut);
		assert_eq!(
			leg_physics(1447.0, 1447.0, 210.0, Mode::Foot).tension,
			Tension::Broken
		);
		assert_eq!(
			leg_physics(1447.0, 1447.0, 210.0, Mode::Transit).tension,
			Tension::Slack
		);
		assert_eq!(
			leg_physics(500.0, 500.0, -30.0, Mode::Transit).tension,
			Tension::Broken
		);
		assert_eq!(gait_for(3.4), "a jog");
	}

	#[test]
	fn slows_walkers_per_weidmann() {
		assert!((crowd_speed_factor(0.0) - 1.0).abs() < f64::EPSILON);
		assert!((1.34 * crowd_speed_factor(2.0) - 0.61).abs() < 0.005);
		assert!(crowd_speed_factor(5.4).abs() < f64::EPSILON);
	}

	#[test]
	fn sound_bands() {
		assert!((speed_of_sound(20.0) - 343.2).abs() < 0.5);
		let range = sound_range(3.0, 0.05, 20.0);
		assert!((range.radius - 1029.6).abs() < 0.5);
		assert!((range.uncertainty - 17.2).abs() < 0.05);
	}

	#[test]
	fn the_sun_rises_east_and_shadows_date_footage() {
		assert!(sun_position(utc(2024, 3, 20, 7, 0), GREENWICH).azimuth < 180.0);
		assert!(sun_position(utc(2024, 3, 20, 17, 0), GREENWICH).azimuth > 180.0);
		assert!(sun_position(utc(2024, 3, 20, 0, 0), GREENWICH).altitude < 0.0);
		let filmed = utc(2026, 3, 14, 14, 40);
		let observed = shadow_bearing(sun_position(filmed, GREENWICH));
		let day = utc(2026, 3, 14, 0, 0);
		let windows = shadow_time_windows(day, day + 86_400_000, GREENWICH, observed, 2.0, 30_000);
		assert_eq!(windows.len(), 1);
		assert!(windows[0].start <= filmed && windows[0].end >= filmed);
		assert!(
			(shadow_length_ratio(SunPosition {
				azimuth: 180.0,
				altitude: 45.0
			}) - 1.0)
				.abs() < 1e-9
		);
	}
}
