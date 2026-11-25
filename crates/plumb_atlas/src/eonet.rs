//! NASA Earth Observatory Natural Event Tracker (EONET v3) adapter.
//!
//! Open NASA data, keyless, subject to a 60 requests/minute rate limit
//! advertised via `X-RateLimit-Limit`.

use chrono::DateTime;
use chrono::Utc;
use leptoskit_db::geo::Geography;
use leptoskit_db::geo::Point;
use serde::Deserialize;
use serde_json::Value;

use crate::events::EventKind;
use crate::events::TimePrecision;
use crate::events::truncate_chars;
use crate::types::SourceRecord;

/// Source slug registered in `atlas_sources` for NASA EONET natural events.
pub const SOURCE_NASA_EONET: &str = "nasa-eonet";

/// Default NASA EONET v3 events endpoint.
pub const DEFAULT_EONET_URL: &str = "https://eonet.gsfc.nasa.gov/api/v3/events";

/// The maximum number of catalogue events requested in one response.
pub const EONET_PAGE_LIMIT: u32 = 1_000;

/// Built-in catalogue entry for NASA EONET.
pub fn eonet_source_record() -> SourceRecord {
	SourceRecord {
		slug: SOURCE_NASA_EONET.to_owned(),
		name: "NASA Earth Observatory Natural Event Tracker (EONET v3)".to_owned(),
		publisher: "NASA Earth Observatory / Goddard Space Flight Center".to_owned(),
		licence: "NASA Open Data".to_owned(),
		attribution_text: "Natural event metadata courtesy of NASA EONET (Earth Observatory Natural Event Tracker).".to_owned(),
		terms_summary: "Open NASA public-domain event catalogue (keyless, 60 req/min rate limit). Links to upstream hazard bulletins (GDACS, NOAA, Smithsonian GVP, InciWeb) remain subject to those sources' credits.".to_owned(),
		url: "https://eonet.gsfc.nasa.gov/docs/v3".to_owned(),
		kind: "events".to_owned(),
	}
}

/// Normalized event parsed from a NASA EONET v3 response.
#[derive(Clone, Debug, PartialEq)]
pub struct ParsedEonetEvent {
	/// EONET event identifier (for example `EONET_6447`).
	pub source_event_id: String,
	/// Mapped Plumb [`EventKind`].
	pub kind: EventKind,
	/// Event title.
	pub title: String,
	/// Concise summary combining EONET description, categories, and source labels.
	pub summary: String,
	/// Representative timestamp within or closest to the requested window.
	pub occurred_at: DateTime<Utc>,
	/// Precision of `occurred_at`.
	pub time_precision: TimePrecision,
	/// Representative WGS 84 point (or polygon centroid).
	pub location: Option<Geography<Point>>,
	/// Place label when derivable from the event title.
	pub place_label: Option<String>,
	/// Link to the EONET event or first upstream source bulletin.
	pub url: Option<String>,
	/// Optional numeric magnitude (for example wind speed in knots).
	pub magnitude: Option<f64>,
	/// Optional unit for `magnitude`.
	pub magnitude_unit: Option<String>,
}

/// Builds a NASA EONET v3 query URL for the inclusive calendar-date window `[from, to]`.
///
/// # Errors
///
/// Returns an error if `base_url` is not a valid URL.
pub fn build_eonet_query_url(
	base_url: &str,
	from: DateTime<Utc>,
	to: DateTime<Utc>,
	limit: u32,
) -> Result<String, String> {
	let params = [
		("start", from.format("%Y-%m-%d").to_string()),
		("end", to.format("%Y-%m-%d").to_string()),
		("status", "all".to_owned()),
		("limit", limit.clamp(1, 2_000).to_string()),
	];

	let url = reqwest::Url::parse_with_params(base_url, &params)
		.map_err(|e| format!("invalid EONET URL `{base_url}`: {e}"))?;
	Ok(url.into())
}

#[derive(Debug, Deserialize)]
struct EonetResponse {
	events: Vec<EonetEvent>,
}

#[derive(Debug, Deserialize)]
struct EonetEvent {
	id: String,
	title: String,
	description: Option<String>,
	link: Option<String>,
	closed: Option<String>,
	#[serde(default)]
	categories: Vec<EonetCategory>,
	#[serde(default)]
	sources: Vec<EonetSource>,
	#[serde(default)]
	geometry: Vec<EonetGeometry>,
}

#[derive(Debug, Deserialize)]
struct EonetCategory {
	id: String,
	title: String,
}

#[derive(Debug, Deserialize)]
struct EonetSource {
	id: String,
	url: Option<String>,
}

#[derive(Debug, Deserialize)]
struct EonetGeometry {
	#[serde(rename = "magnitudeValue")]
	magnitude_value: Option<f64>,
	#[serde(rename = "magnitudeUnit")]
	magnitude_unit: Option<String>,
	date: String,
	#[serde(rename = "type")]
	geom_type: String,
	coordinates: Value,
}

/// Parses a NASA EONET v3 JSON payload into normalized events.
///
/// # Errors
///
/// Returns an error if the payload cannot be decoded as EONET v3 JSON.
pub fn parse_eonet_json(
	body: &[u8],
	window_from: DateTime<Utc>,
	window_to: DateTime<Utc>,
) -> Result<Vec<ParsedEonetEvent>, String> {
	let parsed: EonetResponse = serde_json::from_slice(body)
		.map_err(|e| format!("failed to parse NASA EONET JSON: {e}"))?;
	if parsed.events.len() >= EONET_PAGE_LIMIT as usize {
		return Err("EONET response reached the event limit; collect a shorter window".to_owned());
	}

	let mut observations = Vec::new();
	for event in &parsed.events {
		parse_eonet_event(event, window_from, window_to, &mut observations)?;
	}
	Ok(observations)
}

fn parse_eonet_event(
	event: &EonetEvent,
	window_from: DateTime<Utc>,
	window_to: DateTime<Utc>,
	observations: &mut Vec<ParsedEonetEvent>,
) -> Result<(), String> {
	if event.id.trim().is_empty() || event.title.trim().is_empty() {
		return Err("EONET event is missing its ID or title".to_owned());
	}
	if event.geometry.is_empty() {
		return Err(format!(
			"EONET event {} has no dated observations",
			event.id
		));
	}

	for geom in &event.geometry {
		let occurred_at = DateTime::parse_from_rfc3339(&geom.date)
			.map_err(|error| {
				format!(
					"EONET event {} has an invalid observation time: {error}",
					event.id
				)
			})?
			.with_timezone(&Utc);
		if occurred_at < window_from || occurred_at > window_to {
			continue;
		}
		observations.push(observation(event, geom, occurred_at));
	}

	Ok(())
}

fn observation(
	event: &EonetEvent,
	geom: &EonetGeometry,
	occurred_at: DateTime<Utc>,
) -> ParsedEonetEvent {
	let location = extract_eonet_point(&geom.geom_type, &geom.coordinates);
	let magnitude = geom.magnitude_value.filter(|value| value.is_finite());
	let magnitude_unit = geom
		.magnitude_unit
		.as_deref()
		.filter(|unit| !unit.trim().is_empty());
	let summary = build_eonet_summary(event, magnitude, magnitude_unit);
	let url = event
		.sources
		.iter()
		.find_map(|s| s.url.clone().filter(|u| !u.trim().is_empty()))
		.or_else(|| event.link.clone())
		.map(|u| truncate_chars(&u, 1000));

	let time_precision = if occurred_at.format("%H:%M:%S").to_string() == "00:00:00" {
		TimePrecision::Day
	} else if occurred_at.format("%M:%S").to_string() == "00:00" {
		TimePrecision::Hour
	} else {
		TimePrecision::Second
	};

	ParsedEonetEvent {
		source_event_id: format!("{}@{occurred_at}", truncate_chars(&event.id, 110)),
		kind: map_eonet_categories(&event.categories),
		title: truncate_chars(&event.title, 400),
		summary,
		occurred_at,
		time_precision,
		location,
		place_label: Some(truncate_chars(&event.title, 300)),
		url,
		magnitude,
		magnitude_unit: magnitude_unit.map(|u| truncate_chars(u, 32)),
	}
}

fn build_eonet_summary(
	event: &EonetEvent,
	magnitude: Option<f64>,
	magnitude_unit: Option<&str>,
) -> String {
	let cat_labels: Vec<&str> = event.categories.iter().map(|c| c.title.as_str()).collect();
	let src_labels: Vec<&str> = event.sources.iter().map(|s| s.id.as_str()).collect();
	let mut parts = Vec::new();

	if let Some(desc) = event.description.as_deref()
		&& !desc.trim().is_empty()
	{
		parts.push(desc.trim().to_owned());
	}
	if !cat_labels.is_empty() {
		parts.push(format!("Categories: {}", cat_labels.join(", ")));
	}
	if let Some(mag) = magnitude {
		let unit = magnitude_unit.unwrap_or("");
		parts.push(format!("Observed value: {mag} {unit}").trim().to_owned());
	}
	if !src_labels.is_empty() {
		parts.push(format!("Reported via: {}", src_labels.join(", ")));
	}
	if let Some(closed) = event.closed.as_deref()
		&& !closed.trim().is_empty()
	{
		parts.push(format!("Closed: {closed}"));
	}
	truncate_chars(&parts.join("; "), 1200)
}

fn map_eonet_categories(categories: &[EonetCategory]) -> EventKind {
	for cat in categories {
		match cat.id.as_str() {
			"earthquakes" => return EventKind::Earthquake,
			"severeStorms" => return EventKind::Storm,
			"wildfires" => return EventKind::Wildfire,
			"volcanoes" => return EventKind::VolcanicActivity,
			"floods" | "landslides" | "drought" | "dustHaze" | "manmade" | "snow"
			| "tempExtremes" => return EventKind::Disaster,
			_ => {}
		}
	}

	EventKind::Other
}

fn extract_eonet_point(geom_type: &str, coords: &Value) -> Option<Geography<Point>> {
	match geom_type {
		"Point" => {
			let arr = coords.as_array()?;
			let lon = arr.first()?.as_f64()?;
			let lat = arr.get(1)?.as_f64()?;
			valid_point(lon, lat)
		}
		"Polygon" => {
			let ring = coords.as_array()?.first()?.as_array()?;
			let mut sum_sin = 0.0_f64;
			let mut sum_cos = 0.0_f64;
			let mut sum_lat = 0.0_f64;
			let mut count = 0_usize;

			let mut vertices = ring.as_slice();
			if vertices.len() > 1 && vertices.first() == vertices.last() {
				vertices = &vertices[..vertices.len() - 1];
			}
			for vertex in vertices {
				let Some(pair) = vertex.as_array() else {
					continue;
				};
				let (Some(lon), Some(lat)) = (
					pair.first().and_then(Value::as_f64),
					pair.get(1).and_then(Value::as_f64),
				) else {
					continue;
				};
				if valid_point(lon, lat).is_some() {
					let (sin, cos) = lon.to_radians().sin_cos();
					sum_sin += sin;
					sum_cos += cos;
					sum_lat += lat;
					count += 1;
				}
			}

			if count == 0 || sum_sin.hypot(sum_cos) < 1e-10 {
				return None;
			}
			valid_point(sum_sin.atan2(sum_cos).to_degrees(), sum_lat / count as f64)
		}
		_ => None,
	}
}

fn valid_point(lon: f64, lat: f64) -> Option<Geography<Point>> {
	if lon.is_finite()
		&& lat.is_finite()
		&& (-180.0..=180.0).contains(&lon)
		&& (-90.0..=90.0).contains(&lat)
	{
		Some(Geography(Point::new(lon, lat)))
	} else {
		None
	}
}
