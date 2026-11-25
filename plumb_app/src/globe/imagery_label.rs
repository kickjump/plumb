use plumb_globe::ImagerySource;
use plumb_globe::web::GroundReadout;
use wasm_bindgen::JsValue;

use super::ImageryLabel;

pub(super) fn format_imagery(
	ground: &GroundReadout,
	satellite: Option<&ImagerySource>,
) -> ImageryLabel {
	let selected_day = ground.selected_seconds.div_euclid(86_400);
	let mut caption = if let Some(photo) = ground
		.photograph
		.as_ref()
		.filter(|_| ground.displayed_metres.is_some())
	{
		let acquired = iso_time(photo.captured);
		let (date, offset) = if let Some(through) = photo.capture_through {
			let end = iso_time(through);
			let relative = ground
				.selected_seconds
				.saturating_sub(ground.selected_seconds.clamp(photo.captured, through));
			let offset = if relative == 0 {
				"selected moment within the date range".to_owned()
			} else {
				format!("{} from the date range", duration(relative.unsigned_abs()))
			};
			(
				format!(
					"{} to {} · exact flight date unknown",
					day(&acquired),
					day(&end)
				),
				offset,
			)
		} else if photo.date_only {
			(
				format!("{} · flight time unknown", day(&acquired)),
				day_offset(photo.captured.div_euclid(86_400) - selected_day),
			)
		} else {
			(
				format!(
					"{} UTC",
					acquired.get(..19).unwrap_or(&acquired).replace('T', " ")
				),
				instant_offset(photo.captured.saturating_sub(ground.selected_seconds)),
			)
		};
		format!(
			"{} · {date} · {offset} · edges blend into satellite context",
			photo.source
		)
	} else {
		match satellite {
			Some(ImagerySource::Daily { observation, .. }) => {
				let observed = i64::from(observation.date.to_julian_day()) - 2_440_588;
				let instrument = if observation.layer.starts_with("MODIS") {
					"Terra MODIS"
				} else if observation.layer.starts_with("VIIRS_NOAA20") {
					"NOAA-20 VIIRS"
				} else {
					"Suomi NPP VIIRS"
				};
				format!(
					"NASA GIBS {instrument} · {} · {}",
					observation.date,
					day_offset(observed - selected_day)
				)
			}
			Some(ImagerySource::BlackMarble { observation, .. }) => {
				let year = observation.date.year();
				format!(
					"NASA GIBS Black Marble · {year} annual night composite{}",
					year_offset(ground.selected_seconds, year),
				)
			}
			Some(ImagerySource::NightComposite) => {
				format!(
					"Bundled NASA night imagery · 2016 composite{}",
					year_offset(ground.selected_seconds, 2016)
				)
			}
			_ => {
				format!(
					"Bundled NASA Blue Marble · July 2004{}",
					year_offset(ground.selected_seconds, 2004)
				)
			}
		}
	};
	if ground.loading {
		caption.push_str(" · loading ground imagery");
	} else if ground.failed {
		caption.push_str(" · ground imagery unavailable");
	} else if ground.searched && ground.photograph.is_none() {
		caption.push_str(" · no ground photograph collected here");
	}
	ImageryLabel {
		caption,
		previous: ground.previous,
		next: ground.next,
	}
}

fn iso_time(seconds: i64) -> String {
	js_sys::Date::new(&JsValue::from_f64(seconds as f64 * 1000.0))
		.to_iso_string()
		.as_string()
		.unwrap_or_default()
}

fn day(iso: &str) -> &str {
	iso.get(..10).unwrap_or(iso)
}

fn duration(seconds: u64) -> String {
	match seconds {
		0..=59 => format!("{seconds} s"),
		60..=3599 => format!("{} min", seconds / 60),
		3600..=86_399 => format!("{} h {} min", seconds / 3600, seconds % 3600 / 60),
		_ => format!("{} d {} h", seconds / 86_400, seconds % 86_400 / 3600),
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

fn instant_offset(seconds: i64) -> String {
	if seconds == 0 {
		"selected moment".to_owned()
	} else {
		let direction = if seconds < 0 { "before" } else { "after" };
		format!(
			"{} {direction} selected moment",
			duration(seconds.unsigned_abs())
		)
	}
}

fn year_offset(seconds: i64, year: i32) -> String {
	let date = js_sys::Date::new(&JsValue::from_f64(seconds as f64 * 1000.0));
	let selected = date.get_utc_full_year();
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
