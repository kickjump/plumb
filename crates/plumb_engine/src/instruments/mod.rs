//! The fifteen instruments. Each module documents its formulas and exposes `spec` and `run`.

pub mod blast_effects;
pub mod booster_return;
pub mod fall_ballistic;
pub mod flow_capacity;
pub mod launch_ascent;
pub mod launch_delta_v;
pub mod motion_travel;
pub mod orbit_state;
pub mod reentry_heating;
pub mod route_time;
pub mod sight_horizon;
pub mod sight_obstruction;
pub mod sound_arrival;
mod stages;
pub mod sun_shadow;
pub mod timeline_order;

use crate::input::InputSpec;
use crate::input::Source;
use crate::unit::Unit;

/// Latitude and longitude inputs shared by several instruments.
pub(crate) fn place_inputs(
	prefix: &str,
	label: &str,
	lat_deg: f64,
	lon_deg: f64,
) -> Vec<InputSpec> {
	let k = |s: &str| {
		if prefix.is_empty() {
			s.to_owned()
		} else {
			format!("{prefix}_{s}")
		}
	};
	vec![
		InputSpec::setting(
			&k("latitude"),
			&format!("{label}: latitude"),
			Unit::Radian,
			(-core::f64::consts::FRAC_PI_2, core::f64::consts::FRAC_PI_2),
			crate::math::rad(lat_deg),
		)
		.help("How far north (positive) or south (negative) of the equator. Stored in radians; shown in degrees."),
		InputSpec::setting(
			&k("longitude"),
			&format!("{label}: longitude"),
			Unit::Radian,
			(-core::f64::consts::PI, core::f64::consts::PI),
			crate::math::rad(lon_deg),
		)
		.help("How far east (positive) or west (negative) of the Greenwich meridian. Stored in radians; shown in degrees."),
	]
}

pub(crate) fn wikipedia(page: &str) -> Source {
	Source::new(
		&format!("Wikipedia: {}", page.replace('_', " ")),
		&format!("https://en.wikipedia.org/wiki/{page}"),
	)
}
