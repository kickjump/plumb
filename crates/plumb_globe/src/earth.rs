//! Earth-fixed geometry and the apparent position of the Sun.

use glam::DVec3;

/// WGS84 equatorial radius in metres.
pub const EQUATORIAL_RADIUS: f64 = 6_378_137.0;
/// WGS84 polar radius in metres.
pub const POLAR_RADIUS: f64 = EQUATORIAL_RADIUS * (1.0 - 1.0 / 298.257_223_563);

pub(crate) const AXIS_RATIO: f64 = POLAR_RADIUS / EQUATORIAL_RADIUS;
pub(crate) const SCALE: DVec3 = DVec3::new(1.0, 1.0, AXIS_RATIO);
const ECCENTRICITY_SQUARED: f64 = 1.0 - AXIS_RATIO * AXIS_RATIO;

/// A geodetic WGS84 position. Angles are in degrees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Position {
	/// Latitude north of the equator, from −90 to 90.
	pub latitude: f64,
	/// Longitude east of Greenwich.
	pub longitude: f64,
	/// Height above the WGS84 ellipsoid in metres.
	pub altitude: f64,
}

impl Position {
	/// Creates a position from latitude, longitude and ellipsoidal height.
	pub const fn new(latitude: f64, longitude: f64, altitude: f64) -> Self {
		Self {
			latitude,
			longitude,
			altitude,
		}
	}

	/// Converts to ECEF metres. X crosses Greenwich, Y crosses 90° E, Z points north.
	pub fn to_ecef(self) -> DVec3 {
		let normal = direction(self.latitude, self.longitude);
		let radius = EQUATORIAL_RADIUS / (1.0 - ECCENTRICITY_SQUARED * normal.z.powi(2)).sqrt();
		(radius * SCALE * SCALE + DVec3::splat(self.altitude)) * normal
	}

	/// Converts ECEF metres to geodetic angles and height.
	///
	/// Returns `None` for a non-finite point or the centre of the Earth.
	pub fn from_ecef(point: DVec3) -> Option<Self> {
		if !point.is_finite() || point == DVec3::ZERO {
			return None;
		}

		let horizontal = point.x.hypot(point.y);
		let mut latitude = point.z.atan2(horizontal * (1.0 - ECCENTRICITY_SQUARED));

		for _ in 0..8 {
			let sin = latitude.sin();
			let radius = EQUATORIAL_RADIUS / (1.0 - ECCENTRICITY_SQUARED * sin * sin).sqrt();
			latitude = (point.z + radius * ECCENTRICITY_SQUARED * sin).atan2(horizontal);
		}

		let (sin, cos) = latitude.sin_cos();
		let altitude = horizontal * cos + point.z * sin
			- EQUATORIAL_RADIUS * (1.0 - ECCENTRICITY_SQUARED * sin * sin).sqrt();
		Some(Self::new(
			latitude.to_degrees(),
			point.y.atan2(point.x).to_degrees(),
			altitude,
		))
	}
}

pub(crate) fn direction(latitude: f64, longitude: f64) -> DVec3 {
	let (sin_lat, cos_lat) = latitude.to_radians().sin_cos();
	let (sin_lon, cos_lon) = longitude.to_radians().sin_cos();
	DVec3::new(cos_lat * cos_lon, cos_lat * sin_lon, sin_lat)
}

/// Returns the apparent geocentric Sun direction in the WGS84 Earth-fixed frame.
///
/// The input is Unix seconds in UTC, including fractional seconds. Based on the
/// NOAA/Meeus apparent longitude, obliquity and equation-of-time expressions.
/// UTC approximates UT1 within about 0.004° during modern leap-second operation.
pub fn sun_direction(unix_seconds: f64) -> DVec3 {
	let days = unix_seconds / 86_400.0 - 10_957.5;
	let centuries = days / 36_525.0;
	let mean_longitude = (280.466_46 + centuries * (36_000.769_83 + 0.000_303_2 * centuries))
		.rem_euclid(360.0)
		.to_radians();
	let anomaly = (357.529_11 + centuries * (35_999.050_29 - 0.000_153_7 * centuries)).to_radians();
	let eccentricity = 0.016_708_634 - centuries * (0.000_042_037 + 0.000_000_126_7 * centuries);
	let centre = anomaly.sin() * (1.914_602 - centuries * (0.004_817 + 0.000_014 * centuries))
		+ (2.0 * anomaly).sin() * (0.019_993 - 0.000_101 * centuries)
		+ (3.0 * anomaly).sin() * 0.000_289;
	let omega = (125.04 - 1934.136 * centuries).to_radians();
	let apparent_longitude =
		mean_longitude + (centre - 0.005_69 - 0.004_78 * omega.sin()).to_radians();
	let obliquity = (23.0
		+ (26.0
			+ (21.448 - centuries * (46.815 + centuries * (0.000_59 - 0.001_813 * centuries)))
				/ 60.0)
			/ 60.0
		+ 0.002_56 * omega.cos())
	.to_radians();

	let declination = (obliquity.sin() * apparent_longitude.sin()).asin();
	let y = (obliquity / 2.0).tan().powi(2);
	let (sin_l, cos_l) = (2.0 * mean_longitude).sin_cos();
	let equation_of_time = y * sin_l - 2.0 * eccentricity * anomaly.sin()
		+ 4.0 * eccentricity * y * anomaly.sin() * cos_l
		- 0.5 * y * y * (4.0 * mean_longitude).sin()
		- 1.25 * eccentricity * eccentricity * (2.0 * anomaly).sin();
	let utc_angle = unix_seconds.rem_euclid(86_400.0) / 240.0;
	direction(
		declination.to_degrees(),
		180.0 - utc_angle - equation_of_time.to_degrees(),
	)
}
