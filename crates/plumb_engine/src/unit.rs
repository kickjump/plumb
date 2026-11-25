//! Units. Every value inside the engine is SI; a [`Unit`] only says how to *show* a value.

use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;

use crate::math::PI;

/// How to show an SI value to a person: `shown = si * scale + offset`, followed by `symbol`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DisplayUnit {
	/// The symbol to print after the number, for example `km`.
	pub symbol: String,
	/// Multiply the SI value by this.
	pub scale: f64,
	/// Then add this.
	pub offset: f64,
}

/// The units the engine uses. Each has an SI symbol and a friendlier way to show it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Unit {
	/// Metres, shown as metres.
	Metre,
	/// Metres, shown as kilometres.
	Kilometre,
	/// Seconds.
	Second,
	/// Seconds, shown as minutes.
	Minute,
	/// Metres per second.
	MetrePerSecond,
	/// Metres per second, shown as kilometres per second.
	KilometrePerSecond,
	/// Kilograms.
	Kilogram,
	/// Kilograms, shown as tonnes.
	Tonne,
	/// Newtons, shown as meganewtons.
	MegaNewton,
	/// Newtons, shown as kilonewtons.
	KiloNewton,
	/// Radians, shown as degrees.
	Radian,
	/// A plain ratio with no unit.
	Ratio,
	/// A fraction, shown as a percentage.
	Fraction,
	/// Metres per second squared, shown in multiples of standard gravity.
	GForce,
	/// Pascals, shown as kilopascals.
	KiloPascal,
	/// Kelvin, shown as degrees Celsius.
	Celsius,
	/// Seconds since 1970-01-01 00:00 UTC.
	EpochSeconds,
	/// A count of things.
	Count,
	/// Specific impulse in seconds (a measure of how efficient an engine is).
	SpecificImpulse,
	/// Kilograms per second.
	KilogramPerSecond,
	/// Square metres.
	SquareMetre,
	/// A switch stored as 0 or 1.
	Flag,
	/// Watts per square metre, shown as watts per square centimetre.
	HeatFlux,
	/// Joules per square metre, shown as megajoules per square metre.
	HeatLoad,
	/// Joules, shown as gigajoules.
	Joule,
	/// Pascals, shown as pascals (for very small overpressures and sound levels).
	Pascal,
}

impl Unit {
	/// The SI symbol of the stored value.
	pub fn symbol(self) -> &'static str {
		match self {
			Self::Metre | Self::Kilometre => "m",
			Self::Second | Self::Minute | Self::SpecificImpulse => "s",
			Self::MetrePerSecond | Self::KilometrePerSecond => "m/s",
			Self::Kilogram | Self::Tonne => "kg",
			Self::MegaNewton | Self::KiloNewton => "N",
			Self::Radian => "rad",
			Self::Ratio | Self::Count | Self::Flag | Self::Fraction => "1",
			Self::GForce => "m/s²",
			Self::KiloPascal | Self::Pascal => "Pa",
			Self::HeatFlux => "W/m²",
			Self::HeatLoad => "J/m²",
			Self::Joule => "J",
			Self::Celsius => "K",
			Self::EpochSeconds => "s since 1970-01-01T00:00Z",
			Self::KilogramPerSecond => "kg/s",
			Self::SquareMetre => "m²",
		}
	}

	/// How to show a value of this unit, or `None` when the SI form is already friendly.
	pub fn display(self) -> Option<DisplayUnit> {
		let (symbol, scale, offset) = match self {
			Self::Kilometre => ("km", 1e-3, 0.0),
			Self::Minute => ("min", 1.0 / 60.0, 0.0),
			Self::KilometrePerSecond => ("km/s", 1e-3, 0.0),
			Self::Tonne => ("t", 1e-3, 0.0),
			Self::MegaNewton => ("MN", 1e-6, 0.0),
			Self::KiloNewton => ("kN", 1e-3, 0.0),
			Self::Radian => ("°", 180.0 / PI, 0.0),
			Self::Fraction => ("%", 100.0, 0.0),
			Self::GForce => ("g", 1.0 / crate::math::G0, 0.0),
			Self::KiloPascal => ("kPa", 1e-3, 0.0),
			Self::Celsius => ("°C", 1.0, -273.15),
			Self::HeatFlux => ("W/cm²", 1e-4, 0.0),
			Self::HeatLoad => ("MJ/m²", 1e-6, 0.0),
			Self::Joule => ("GJ", 1e-9, 0.0),
			_ => return None,
		};
		Some(DisplayUnit {
			symbol: symbol.to_owned(),
			scale,
			offset,
		})
	}

	/// The value as a person would read it, with its unit, to about four significant figures.
	pub fn show(self, si: f64) -> String {
		if !si.is_finite() {
			return "unbounded".to_owned();
		}
		let (v, sym) = self.display().map_or((si, self.symbol().to_owned()), |d| {
			(si * d.scale + d.offset, d.symbol)
		});
		let sym = if sym == "1" {
			String::new()
		} else {
			format!(" {sym}")
		};
		format!("{}{sym}", sig4(v))
	}
}

/// Format to four significant figures without scientific notation for ordinary sizes.
pub fn sig4(v: f64) -> String {
	if v == 0.0 {
		return "0".to_owned();
	}
	let mag = crate::math::ln(v.abs()) / core::f64::consts::LN_10;
	let decimals = (3.0 - mag.floor()).clamp(0.0, 6.0) as usize;
	let s = format!("{v:.decimals$}");
	if s.contains('.') {
		s.trim_end_matches('0').trim_end_matches('.').to_owned()
	} else {
		s
	}
}

/// "3.4%" style percentage for a fraction.
pub fn pct(fraction: f64) -> String {
	format!("{}%", sig4(fraction * 100.0))
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn shows_friendly_units() {
		assert_eq!(Unit::Kilometre.show(2_316_000.0), "2316 km");
		assert_eq!(Unit::Radian.show(core::f64::consts::FRAC_PI_2), "90 °");
		assert_eq!(Unit::Celsius.show(293.15), "20 °C");
		assert_eq!(Unit::MegaNewton.show(7.607e6), "7.607 MN");
		assert_eq!(Unit::Fraction.show(0.31), "31 %");
	}
}
