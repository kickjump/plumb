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
	/// A rate of things per second, shown per hour (vehicles per hour).
	PerHour,
	/// Things per square metre (people in a crowd).
	PerSquareMetre,
	/// Things per second for each metre of width, shown per minute (people through an exit).
	PerSecondPerMetre,
	/// People or vehicles per second, shown per minute.
	PerMinute,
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
			Self::PerHour | Self::PerMinute => "1/s",
			Self::PerSquareMetre => "1/m²",
			Self::PerSecondPerMetre => "1/(s·m)",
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
			Self::PerHour => ("per hour", 3600.0, 0.0),
			Self::PerMinute => ("per minute", 60.0, 0.0),
			Self::PerSecondPerMetre => ("per minute per metre", 60.0, 0.0),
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

/// A length of time as a person reads it: seconds below two minutes, then minutes and seconds,
/// then hours and minutes (`"1 h 2 min"`), then days and hours. Used in sentences, never in numbers
/// that are stored.
pub fn duration(seconds: f64) -> String {
	if !seconds.is_finite() {
		return "an unbounded time".to_owned();
	}
	let sign = if seconds < 0.0 { "minus " } else { "" };
	let s = seconds.abs();
	// Whole units only: "30 min" and not "30 min 0 s".
	let parts = |big: f64, big_name: &str, small: f64, small_name: &str| {
		if small == 0.0 {
			format!("{big:.0} {big_name}")
		} else {
			format!("{big:.0} {big_name} {small:.0} {small_name}")
		}
	};
	// Each form rounds the whole time to its smaller unit first and then splits it, so a time just
	// under a boundary reads "2 h" and not "1 h 60 min".
	let split = |small: f64, per_big: f64| {
		let total = (s / small).round();
		let big = (total / per_big).floor();
		(big, total - big * per_big)
	};
	let text = if s < 120.0 {
		format!("{} s", sig4(s))
	} else if s < 7_200.0 {
		let (m, sec) = split(1.0, 60.0);
		parts(m, "min", sec, "s")
	} else if s < 172_800.0 {
		let (h, m) = split(60.0, 60.0);
		parts(h, "h", m, "min")
	} else {
		let (d, h) = split(3_600.0, 24.0);
		parts(d, "days", h, "h")
	};
	format!("{sign}{text}")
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
		assert_eq!(Unit::PerHour.show(2.0 / 3.0), "2400 per hour");
	}

	#[test]
	fn durations_read_like_a_person_would_say_them() {
		assert_eq!(duration(42.0), "42 s");
		assert_eq!(duration(143.0), "2 min 23 s");
		assert_eq!(duration(1_800.0), "30 min");
		assert_eq!(duration(3_600.0), "60 min");
		assert_eq!(duration(10_379.0), "2 h 53 min");
		assert_eq!(duration(129_240.0), "35 h 54 min");
		assert_eq!(duration(-30.0), "minus 30 s");
		// Just under a boundary the remainder rounds up into the larger unit, never to 60.
		assert_eq!(duration(7_199.7), "120 min");
		assert_eq!(duration(3_599.6), "60 min");
		assert_eq!(duration(172_799.0), "48 h");
		assert_eq!(duration(5_399.9), "90 min");
	}
}
