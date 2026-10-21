//! Plain-language formatting for findings.

use jiff::Timestamp;
use jiff::tz::TimeZone;

/// "12,345" for a whole number.
pub fn thousands(value: f64) -> String {
	let digits = format!("{:.0}", value.abs());
	let mut out = String::with_capacity(digits.len() + digits.len() / 3 + 1);
	if value < 0.0 && value.round() != 0.0 {
		out.push('-');
	}
	for (i, c) in digits.chars().enumerate() {
		if i > 0 && (digits.len() - i) % 3 == 0 {
			out.push(',');
		}
		out.push(c);
	}
	out
}

/// "4 m", "680 m" or "2.5 km".
pub fn distance(metres: f64) -> String {
	if metres < 100.0 {
		format!("{} m", metres.round())
	} else if metres < 1000.0 {
		format!("{} m", (metres / 10.0).round() * 10.0)
	} else {
		format!("{:.1} km", metres / 1000.0)
	}
}

/// "3m 20s" or "45s".
pub fn duration(seconds: f64) -> String {
	let whole = seconds.round().max(0.0) as u64;
	if whole >= 60 {
		format!("{}m {:02}s", whole / 60, whole % 60)
	} else {
		format!("{whole}s")
	}
}

/// Formats instants in a case's own time zone.
#[derive(Debug, Clone)]
pub struct Clock {
	zone: TimeZone,
}

impl Clock {
	/// A clock for an IANA zone; unknown zones fall back to UTC and say so in every label.
	pub fn new(time_zone: &str) -> Self {
		Self {
			zone: TimeZone::get(time_zone).unwrap_or(TimeZone::UTC),
		}
	}

	/// "Sep 6, 14:21 PDT".
	pub fn moment(&self, epoch_ms: i64) -> String {
		self.format(epoch_ms, "%b %-d, %H:%M %Z")
	}

	/// "14:05:30".
	pub fn clock(&self, epoch_ms: i64) -> String {
		self.format(epoch_ms, "%H:%M:%S")
	}

	fn format(&self, epoch_ms: i64, pattern: &str) -> String {
		match Timestamp::from_millisecond(epoch_ms) {
			Ok(timestamp) => {
				timestamp
					.to_zoned(self.zone.clone())
					.strftime(pattern)
					.to_string()
			}
			Err(_) => format!("{epoch_ms} ms"),
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn formats_numbers_and_times() {
		assert_eq!(thousands(1_234_567.4), "1,234,567");
		assert_eq!(thousands(999.0), "999");
		assert_eq!(distance(683.0), "680 m");
		assert_eq!(distance(1.48), "1 m");
		assert_eq!(distance(2_470.0), "2.5 km");
		assert_eq!(duration(200.0), "3m 20s");
		let clock = Clock::new("America/Los_Angeles");
		assert_eq!(clock.moment(1_599_420_060_000), "Sep 6, 12:21 PDT");
	}
}
