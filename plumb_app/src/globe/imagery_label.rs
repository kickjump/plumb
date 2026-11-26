use plumb_globe::GroundCapture;
use plumb_globe::GroundLighting;
use plumb_globe::ImagerySource;
use plumb_globe::Position;
use plumb_globe::web::GroundCaptureMark;
use plumb_globe::web::GroundReadout;
use wasm_bindgen::JsValue;

use super::CaptureStrip;
use super::ImageryLabel;
use super::MixedImages;
use super::PhotoReadout;

const DAY: i64 = 86_400;
const MONTHS: [&str; 12] = [
	"Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

pub(super) fn format_imagery(
	ground: &GroundReadout,
	satellite: Option<&ImagerySource>,
	focus: Position,
) -> ImageryLabel {
	let photograph = ground
		.photograph
		.as_ref()
		.zip(ground.displayed_metres)
		.map(|(photo, metres)| format_photo(ground, photo, metres, focus));
	let missing = ground.searched
		&& !ground.loading
		&& !ground.failed
		&& ground.captures.is_empty()
		&& ground.photograph.is_none();
	let mut caption = satellite_label(satellite, ground.selected_seconds);
	if ground.loading {
		caption.push_str(" · loading ground imagery");
	} else if ground.failed {
		caption.push_str(" · ground imagery unavailable");
	}
	ImageryLabel {
		caption,
		photograph,
		missing,
	}
}

fn format_photo(
	ground: &GroundReadout,
	photo: &GroundCapture,
	metres: f32,
	focus: Position,
) -> PhotoReadout {
	let selected = ground.selected_seconds;
	let acquired = date_at(photo.captured);
	let short_date = capture_date(photo.captured, photo.capture_through);
	let date = if photo.capture_through.is_some() {
		format!("{short_date} · exact flight dates unknown · time of day not published")
	} else if photo.date_only {
		format!("{short_date} · time of day not published")
	} else {
		format!("{short_date}, {}", clock(&acquired, true))
	};
	let (gap, relation) = photo_gap(photo, selected);
	let step = |later| {
		ground
			.captures
			.iter()
			.filter(|mark| {
				if later {
					mark.captured > photo.captured
				} else {
					mark.captured < photo.captured
				}
			})
			.min_by_key(|mark| mark.captured.abs_diff(photo.captured))
			.map(|mark| capture_date(mark.captured, mark.capture_through))
	};
	let cloud = if metres == photo.detail.metres_per_pixel {
		photo.cloud_percent
	} else {
		photo.overview_cloud_percent
	};
	let moment = date_at(selected);
	PhotoReadout {
		gap,
		relation,
		date,
		source: photo.source.clone(),
		sharpness: if (photo.native_metres - metres).abs() < 0.05 {
			format!("{metres:.1} m a pixel").replace(".0 m", " m")
		} else {
			format!("{:.1} m a pixel as acquired · shown at {metres:.1} m", photo.native_metres)
				.replace(".0 m", " m")
		},
		cloud: cloud.map_or_else(|| "Cloud not published".to_owned(), |p| format!("{p:.1}% cloud over this cut-out")),
		credit: photo.credit.clone(),
		moment: format!("{} · {}", clock(&moment, true), short_day(&moment)),
		shadow_time: clock(&moment, false),
		solar_position: solar_position(selected, focus),
		shadows: ground.lighting == GroundLighting::ComputedShadows,
		earlier: step(false),
		later: step(true),
		timeline: capture_strip(
			&ground.captures,
			selected,
			selected.clamp(photo.captured, photo.capture_through.unwrap_or(photo.captured)),
		),
		mixed: ground.surrounding_imagery.as_ref().and_then(|surrounding| {
			let same_day = matches!(
				surrounding,
				ImagerySource::Daily { observation, .. }
					if photo.capture_through.is_none() && unix_day(observation.date.to_julian_day()) == photo.captured.div_euclid(DAY)
			);
			(!same_day).then(|| MixedImages {
				inside: format!("{short_date} · {}", photo.source),
				outside: satellite_label(Some(surrounding), selected),
			})
		}),
	}
}

fn solar_position(selected: i64, focus: Position) -> String {
	let sun = plumb_globe::sun_direction(selected as f64);
	let (sin_lat, cos_lat) = focus.latitude.to_radians().sin_cos();
	let (sin_lon, cos_lon) = focus.longitude.to_radians().sin_cos();
	let along = sun.x * cos_lon + sun.y * sin_lon;
	let up = cos_lat * along + sin_lat * sun.z;
	let north = cos_lat * sun.z - sin_lat * along;
	let east = cos_lon * sun.y - sin_lon * sun.x;
	let altitude = up.atan2(north.hypot(east)).to_degrees();
	if altitude < 0.0 {
		return format!("Sun {:.0}° below the horizon", -altitude);
	}
	let bearing = east.atan2(north).to_degrees();
	let sector = ((bearing / 45.0).round() as i32).rem_euclid(8) as usize;
	let direction = [
		"north",
		"north-east",
		"east",
		"south-east",
		"south",
		"south-west",
		"west",
		"north-west",
	][sector];
	format!("Sun {altitude:.0}° up in the {direction}")
}

fn photo_gap(photo: &GroundCapture, selected: i64) -> (String, String) {
	let start = photo.captured;
	let end = photo.capture_through.unwrap_or(start);
	let mut offset = selected.clamp(start, end) - selected;
	if photo.date_only {
		offset = (selected.clamp(start, end).div_euclid(DAY) - selected.div_euclid(DAY)) * DAY;
	}
	let magnitude = offset.unsigned_abs();
	let days = magnitude / 86_400;
	let gap = if days > 0 {
		format!("{days} {}", if days == 1 { "day" } else { "days" })
	} else if magnitude == 0 && photo.capture_through.is_some() {
		"Within range".to_owned()
	} else {
		duration(magnitude)
	};
	let mut relation = if magnitude == 0 {
		if photo.capture_through.is_some() {
			"Selected moment within the published date range".to_owned()
		} else if photo.date_only {
			"Same UTC day".to_owned()
		} else {
			"At the selected moment".to_owned()
		}
	} else {
		let direction = if offset < 0 { "before" } else { "after" };
		let exact = if photo.date_only {
			gap.clone()
		} else {
			duration(magnitude)
		};
		let from = if photo.capture_through.is_some() {
			" · nearest end of the date range"
		} else {
			""
		};
		format!("{exact} {direction} the moment{from}")
	};
	if offset < -365 * DAY {
		relation.push_str(". Anything built since is not in this picture.");
	}
	(gap, relation)
}

fn capture_strip(captures: &[GroundCaptureMark], selected: i64, photo: i64) -> CaptureStrip {
	let first = captures
		.iter()
		.map(|mark| mark.captured)
		.fold(selected.min(photo), i64::min);
	let last = captures
		.iter()
		.map(|mark| mark.capture_through.unwrap_or(mark.captured))
		.fold(selected.max(photo), i64::max);
	let span = last.saturating_sub(first).max(1);
	let at = |time| 15 + (290 * (time - first) / span) as u16;
	CaptureStrip {
		marks: captures
			.iter()
			.map(|mark| {
				let height = (41.0 - 7.0 * mark.metres_per_pixel.log2()).clamp(9.0, 42.0) as u16;
				(
					at(mark.captured),
					at(mark.capture_through.unwrap_or(mark.captured)),
					height,
				)
			})
			.collect(),
		moment: at(selected),
		photo: at(photo),
		start: month_year(&date_at(first)),
		end: month_year(&date_at(last)),
	}
}

fn satellite_label(satellite: Option<&ImagerySource>, selected: i64) -> String {
	match satellite {
		Some(ImagerySource::Daily {
			observation, level, ..
		}) => {
			let observed = unix_day(observation.date.to_julian_day());
			let instrument = if observation.layer.starts_with("MODIS") {
				"Terra MODIS"
			} else if observation.layer.starts_with("VIIRS_NOAA20") {
				"NOAA-20 VIIRS"
			} else {
				"Suomi NPP VIIRS"
			};
			let equatorial_metres = 62_617.0 / f64::from(1_u32 << level);
			format!(
				"NASA GIBS {instrument} · {} · {} · about {equatorial_metres:.0} m a pixel at the equator",
				short_day(&date_at(observed * DAY)),
				day_offset(observed - selected.div_euclid(DAY)),
			)
		}
		Some(ImagerySource::BlackMarble { observation, .. }) => {
			let year = observation.date.year();
			format!(
				"NASA GIBS Black Marble · {year} annual night composite{}",
				year_offset(selected, year)
			)
		}
		Some(ImagerySource::NightComposite) => {
			format!(
				"Bundled NASA night imagery · 2016 composite{}",
				year_offset(selected, 2016)
			)
		}
		_ => {
			format!(
				"Bundled NASA Blue Marble · July 2004{}",
				year_offset(selected, 2004)
			)
		}
	}
}

fn unix_day(julian: i32) -> i64 {
	i64::from(julian) - 2_440_588
}

fn date_at(seconds: i64) -> js_sys::Date {
	js_sys::Date::new(&JsValue::from_f64(seconds as f64 * 1000.0))
}

fn capture_date(captured: i64, through: Option<i64>) -> String {
	let date = date_at(captured);
	let start = short_day(&date);
	through.map_or_else(
		|| start.clone(),
		|end| {
			format!(
				"{} mosaic · published window {start} to {}",
				date.get_utc_full_year(),
				short_day(&date_at(end))
			)
		},
	)
}

fn month_year(date: &js_sys::Date) -> String {
	format!(
		"{} {}",
		MONTHS[date.get_utc_month() as usize],
		date.get_utc_full_year()
	)
}

fn short_day(date: &js_sys::Date) -> String {
	format!("{} {}", date.get_utc_date(), month_year(date))
}

fn clock(date: &js_sys::Date, seconds: bool) -> String {
	let hour = date.get_utc_hours();
	let minute = date.get_utc_minutes();
	if seconds {
		format!("{hour:02}:{minute:02}:{:02} UTC", date.get_utc_seconds())
	} else {
		format!("{hour:02}:{minute:02} UTC")
	}
}

fn duration(seconds: u64) -> String {
	match seconds {
		0..=59 => format!("{seconds} s"),
		60..=3599 => format!("{} min", seconds / 60),
		3600..=86_399 => format!("{} h {} m", seconds / 3600, seconds % 3600 / 60),
		_ => {
			format!(
				"{} d {} h {} m",
				seconds / 86_400,
				seconds % 86_400 / 3600,
				seconds % 3600 / 60
			)
		}
	}
}

fn day_offset(days: i64) -> String {
	if days == 0 {
		"selected UTC day".to_owned()
	} else {
		let direction = if days < 0 { "before" } else { "after" };
		format!("{} d {direction} selected day", days.unsigned_abs())
	}
}

fn year_offset(seconds: i64, year: i32) -> String {
	let selected = date_at(seconds).get_utc_full_year();
	let difference = i64::from(year) - i64::from(selected);
	if selected == 0 || difference == 0 {
		return String::new();
	}
	let direction = if difference < 0 { "before" } else { "after" };
	format!(
		" · {} y {direction} selected year",
		difference.unsigned_abs()
	)
}
