//! The standard atmosphere: temperature, pressure, density and speed of sound by altitude.
//!
//! Below 86 km this is the 1976 U.S. Standard Atmosphere (layers of constant
//! temperature gradient). Above it, density is interpolated in log space between
//! tabulated values of the same standard. Winds, weather and seasons are not modelled.

use crate::math::R_EARTH;
use crate::math::exp;
use crate::math::ln;
use crate::math::powf;
use crate::math::sqrt;

/// Sea-level pressure of the standard atmosphere, Pa.
pub const P0: f64 = 101_325.0;
/// Sea-level temperature of the standard atmosphere, K.
pub const T0: f64 = 288.15;
/// Sea-level density of the standard atmosphere, kg/m³.
pub const RHO0: f64 = 1.225;
/// Specific gas constant of dry air, J/(kg·K).
pub const R_AIR: f64 = 287.052_87;
/// Ratio of specific heats of air.
pub const GAMMA_AIR: f64 = 1.4;
const G_STD: f64 = 9.806_65;
/// Radius used by the standard atmosphere to convert to geopotential height, m.
const R_GEOPOT: f64 = 6_356_766.0;

/// Layer table: base geopotential height (m), base temperature (K), lapse rate (K/m).
const LAYERS: [(f64, f64, f64); 7] = [
	(0.0, 288.15, -0.0065),
	(11_000.0, 216.65, 0.0),
	(20_000.0, 216.65, 0.001),
	(32_000.0, 228.65, 0.0028),
	(47_000.0, 270.65, 0.0),
	(51_000.0, 270.65, -0.0028),
	(71_000.0, 214.65, -0.002),
];
/// Geopotential height of 86 km geometric.
const TOP_GEOPOT: f64 = 84_852.0;

/// Density above 86 km: (geometric altitude m, density kg/m³), 1976 standard.
const HIGH_DENSITY: [(f64, f64); 11] = [
	(86_000.0, 6.958e-6),
	(100_000.0, 5.604e-7),
	(120_000.0, 2.222e-8),
	(150_000.0, 2.076e-9),
	(200_000.0, 2.541e-10),
	(250_000.0, 6.073e-11),
	(300_000.0, 1.916e-11),
	(400_000.0, 2.803e-12),
	(500_000.0, 5.215e-13),
	(700_000.0, 3.614e-14),
	(1_000_000.0, 3.561e-15),
];

/// The state of the air at one altitude.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Air {
	/// Temperature, K.
	pub temperature: f64,
	/// Pressure, Pa.
	pub pressure: f64,
	/// Density, kg/m³.
	pub density: f64,
	/// Speed of sound, m/s.
	pub sound_speed: f64,
}

/// Speed of sound in dry air at `temperature_k`, m/s.
pub fn speed_of_sound(temperature_k: f64) -> f64 {
	sqrt(GAMMA_AIR * R_AIR * temperature_k.max(1.0))
}

fn layer_state(h: f64) -> (f64, f64) {
	// Walk the layers, carrying pressure from the base of each to the next.
	let mut p_base = P0;
	for (i, &(hb, tb, lapse)) in LAYERS.iter().enumerate() {
		let top = LAYERS.get(i + 1).map_or(TOP_GEOPOT, |l| l.0);
		let dh = h.min(top) - hb;
		let (t, p) = if lapse == 0.0 {
			(tb, p_base * exp(-G_STD * dh / (R_AIR * tb)))
		} else {
			let t = tb + lapse * dh;
			(t, p_base * powf(t / tb, -G_STD / (R_AIR * lapse)))
		};
		if h <= top {
			return (t, p);
		}
		p_base = p;
	}
	(LAYERS[6].1 - 0.002 * (TOP_GEOPOT - 71_000.0), p_base)
}

/// The standard atmosphere at a geometric altitude `h` metres above sea level.
/// Negative altitudes are treated as sea level; above 1000 km the air is taken as vacuum.
pub fn at_altitude(h: f64) -> Air {
	let h = h.max(0.0);
	if h <= 86_000.0 {
		let geopot = R_GEOPOT * h / (R_GEOPOT + h);
		let (t, p) = layer_state(geopot);
		let density = p / (R_AIR * t);
		return Air {
			temperature: t,
			pressure: p,
			density,
			sound_speed: speed_of_sound(t),
		};
	}
	let density = if h >= 1_000_000.0 {
		0.0
	} else {
		let mut d = HIGH_DENSITY[0].1;
		for w in HIGH_DENSITY.windows(2) {
			let (ha, da) = w[0];
			let (hb, db) = w[1];
			if h <= hb {
				let f = (h - ha) / (hb - ha);
				d = exp(ln(da) + f * (ln(db) - ln(da)));
				break;
			}
		}
		d
	};
	// Pressure from the ideal-gas law with a nominal thermosphere temperature; only
	// the density matters for drag, so this is for completeness.
	let t = 186.87 + (h - 86_000.0).min(150_000.0) * 0.004;
	Air {
		temperature: t,
		pressure: density * R_AIR * t,
		density,
		sound_speed: speed_of_sound(t),
	}
}

/// Pressure ratio to sea level at geometric altitude `h` (used to blend sea-level and vacuum thrust).
pub fn pressure_ratio(h: f64) -> f64 {
	at_altitude(h).pressure / P0
}

/// Gravitational acceleration at geometric altitude `h` above the mean sphere, m/s².
pub fn gravity(h: f64) -> f64 {
	let r = R_EARTH + h;
	crate::math::MU_EARTH / (r * r)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn sea_level() {
		let a = at_altitude(0.0);
		assert!((a.pressure - 101_325.0).abs() < 1.0);
		assert!((a.density - 1.225).abs() < 1e-3);
		assert!((a.sound_speed - 340.29).abs() < 0.05);
	}

	#[test]
	fn published_standard_values() {
		// 1976 U.S. Standard Atmosphere: 11 km 22 632 Pa, 20 km 5 474.9 Pa, 47 km 110.91 Pa.
		let p = |h_geom: f64| at_altitude(h_geom).pressure;
		// Convert geopotential to geometric altitude for the table heights.
		let geom = |h: f64| R_GEOPOT * h / (R_GEOPOT - h);
		assert!((p(geom(11_000.0)) / 22_632.0 - 1.0).abs() < 2e-3);
		assert!((p(geom(20_000.0)) / 5_474.9 - 1.0).abs() < 3e-3);
		assert!((p(geom(47_000.0)) / 110.91 - 1.0).abs() < 5e-3);
	}

	#[test]
	fn density_decreases_with_height() {
		let mut last = f64::MAX;
		let mut h = 0.0;
		while h < 1_200_000.0 {
			let d = at_altitude(h).density;
			assert!(d <= last, "density rose at {h}");
			last = d;
			h += 1_000.0;
		}
	}

	#[test]
	fn speed_of_sound_at_20_celsius() {
		// 343.2 m/s at 20 °C in dry air (e.g. NPL, "Speed of sound in air").
		assert!((speed_of_sound(293.15) - 343.2).abs() < 0.1);
	}
}
