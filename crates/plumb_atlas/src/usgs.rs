//! US Geological Survey (USGS) Earthquake Catalogue FDSNWS `GeoJSON` adapter.
//!
//! Public domain US Government work (17 U.S.C. § 105), keyless, with credit
//! requested to the U.S. Geological Survey.

use chrono::DateTime;
use chrono::TimeZone;
use chrono::Utc;
use leptoskit_db::geo::Geography;
use leptoskit_db::geo::Point;
use serde::Deserialize;

use crate::events::EventKind;
use crate::events::TimePrecision;
use crate::events::truncate_chars;
use crate::types::SourceRecord;

/// Source slug registered in `atlas_sources` for USGS earthquake records.
pub const SOURCE_USGS_EARTHQUAKES: &str = "usgs-earthquakes";

/// Default FDSNWS `GeoJSON` endpoint for the USGS Earthquake Hazards Program.
pub const DEFAULT_USGS_URL: &str = "https://earthquake.usgs.gov/fdsnws/event/1/query";

/// Maximum events USGS returns in a single FDSNWS page.
pub const USGS_MAX_PAGE_LIMIT: u32 = 20_000;

/// Built-in catalogue entry for the USGS Earthquake Catalogue.
pub fn usgs_source_record() -> SourceRecord {
	SourceRecord {
		slug: SOURCE_USGS_EARTHQUAKES.to_owned(),
		name: "USGS Earthquake Hazards Program (FDSNWS Event Catalogue)".to_owned(),
		publisher: "U.S. Geological Survey".to_owned(),
		licence: "Public Domain (US Government Work, 17 U.S.C. § 105)".to_owned(),
		attribution_text: "Earthquake data courtesy of the U.S. Geological Survey (USGS).".to_owned(),
		terms_summary: "Public domain US Government seismic catalogue; free to reuse and redistribute with credit to USGS. Responses cap at 20,000 events per query.".to_owned(),
		url: "https://earthquake.usgs.gov/fdsnws/event/1/".to_owned(),
		kind: "events".to_owned(),
	}
}

/// Spatial filter optionally passed to USGS FDSNWS queries.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UsgsRadiusFilter {
	/// Center latitude in WGS 84 degrees.
	pub lat: f64,
	/// Center longitude in WGS 84 degrees.
	pub lon: f64,
	/// Search radius in kilometres.
	pub radius_km: f64,
}

/// Normalized event parsed from a USGS FDSNWS `GeoJSON` feature.
#[derive(Clone, Debug, PartialEq)]
pub struct ParsedUsgsEvent {
	/// USGS event identifier (for example `us6000ldqf`).
	pub source_event_id: String,
	/// Event kind (always [`EventKind::Earthquake`]).
	pub kind: EventKind,
	/// Concise title (for example `M 6.9 - 48 km SE of Madang, Papua New Guinea`).
	pub title: String,
	/// Short summary including magnitude, depth, status, and alert if present.
	pub summary: String,
	/// Origin time (UTC).
	pub occurred_at: DateTime<Utc>,
	/// Timestamp precision (USGS origin times are millisecond-resolved -> `Second`).
	pub time_precision: TimePrecision,
	/// Epicenter point in WGS 84.
	pub location: Option<Geography<Point>>,
	/// Human-readable place description from USGS.
	pub place_label: Option<String>,
	/// Best-effort country or region extracted from the trailing segment of `place`.
	pub country: Option<String>,
	/// Link to the USGS event page.
	pub url: Option<String>,
	/// Reported earthquake magnitude.
	pub magnitude: Option<f64>,
	/// Magnitude type/unit (for example `mww`, `ml`, or `mag`).
	pub magnitude_unit: Option<String>,
}

/// Builds a USGS FDSNWS `GeoJSON` query URL.
///
/// # Errors
///
/// Returns an error if `base_url` is not a valid URL.
pub fn build_usgs_query_url(
	base_url: &str,
	from: DateTime<Utc>,
	to: DateTime<Utc>,
	min_magnitude: Option<f64>,
	area: Option<UsgsRadiusFilter>,
	limit: u32,
	offset: u32,
) -> Result<String, String> {
	let mut params: Vec<(String, String)> = vec![
		("format".to_owned(), "geojson".to_owned()),
		(
			"starttime".to_owned(),
			from.format("%Y-%m-%dT%H:%M:%S%.f").to_string(),
		),
		(
			"endtime".to_owned(),
			to.format("%Y-%m-%dT%H:%M:%S%.f").to_string(),
		),
		("orderby".to_owned(), "time".to_owned()),
		(
			"limit".to_owned(),
			limit.clamp(1, USGS_MAX_PAGE_LIMIT).to_string(),
		),
		("offset".to_owned(), offset.max(1).to_string()),
	];

	if let Some(mag) = min_magnitude {
		let formatted = format!("{mag:.2}");
		params.push((
			"minmagnitude".to_owned(),
			if formatted.parse::<f64>() == Ok(mag) {
				formatted
			} else {
				mag.to_string()
			},
		));
	}

	if let Some(filter) = area {
		params.push(("latitude".to_owned(), format!("{:.6}", filter.lat)));
		params.push(("longitude".to_owned(), format!("{:.6}", filter.lon)));
		params.push((
			"maxradiuskm".to_owned(),
			format!("{:.3}", filter.radius_km.clamp(0.1, 20_001.6)),
		));
	}

	let url = reqwest::Url::parse_with_params(base_url, &params)
		.map_err(|e| format!("invalid USGS URL `{base_url}`: {e}"))?;
	Ok(url.into())
}

#[derive(Debug, Deserialize)]
struct UsgsResponse {
	features: Vec<UsgsFeature>,
}

#[derive(Debug, Deserialize)]
struct UsgsFeature {
	id: Option<String>,
	properties: UsgsProperties,
	geometry: Option<UsgsGeometry>,
}

#[derive(Debug, Deserialize)]
struct UsgsProperties {
	mag: Option<f64>,
	#[serde(rename = "magType")]
	mag_type: Option<String>,
	place: Option<String>,
	time: Option<i64>,
	url: Option<String>,
	title: Option<String>,
	status: Option<String>,
	alert: Option<String>,
	tsunami: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct UsgsGeometry {
	coordinates: Option<Vec<f64>>,
}

/// Parses a USGS FDSNWS `GeoJSON` payload into normalized earthquake events.
///
/// # Errors
///
/// Returns an error if the bytes are not valid JSON matching the USGS `GeoJSON` structure.
pub fn parse_usgs_geojson(body: &[u8]) -> Result<Vec<ParsedUsgsEvent>, String> {
	let parsed: UsgsResponse = serde_json::from_slice(body)
		.map_err(|e| format!("failed to parse USGS GeoJSON response: {e}"))?;
	parsed
		.features
		.into_iter()
		.map(|feature| {
			parse_usgs_feature(feature)
				.ok_or_else(|| "USGS feature has no usable ID or origin timestamp".to_owned())
		})
		.collect()
}

fn parse_usgs_feature(feature: UsgsFeature) -> Option<ParsedUsgsEvent> {
	let source_event_id = feature.id.filter(|s| !s.trim().is_empty())?;
	let time_ms = feature.properties.time?;
	let occurred_at = Utc.timestamp_millis_opt(time_ms).single()?;

	let (location, depth_km) = match feature.geometry.and_then(|g| g.coordinates).as_deref() {
		Some([lon, lat, rest @ ..])
			if lon.is_finite()
				&& lat.is_finite()
				&& (-180.0..=180.0).contains(lon)
				&& (-90.0..=90.0).contains(lat) =>
		{
			let depth = rest.first().copied().filter(|d| d.is_finite());
			(Some(Geography(Point::new(*lon, *lat))), depth)
		}
		_ => (None, None),
	};

	let place_label = feature
		.properties
		.place
		.as_deref()
		.map(|s| truncate_chars(s, 300))
		.filter(|s| !s.is_empty());

	let country = place_label
		.as_deref()
		.and_then(extract_usgs_country)
		.map(|s| truncate_chars(&s, 120));

	let title = feature
		.properties
		.title
		.as_deref()
		.filter(|s| !s.trim().is_empty())
		.map_or_else(
			|| {
				match (feature.properties.mag, place_label.as_deref()) {
					(Some(m), Some(place)) => truncate_chars(&format!("M {m:.1} - {place}"), 400),
					(Some(m), None) => format!("M {m:.1} earthquake"),
					(None, Some(place)) => truncate_chars(&format!("Earthquake - {place}"), 400),
					(None, None) => format!("Earthquake {source_event_id}"),
				}
			},
			|s| truncate_chars(s, 400),
		);

	let summary = build_usgs_summary(&feature.properties, depth_km, place_label.as_deref());
	let magnitude_unit = feature.properties.mag.map(|_| {
		feature
			.properties
			.mag_type
			.filter(|s| !s.trim().is_empty())
			.map_or_else(|| "mag".to_owned(), |s| truncate_chars(&s, 32))
	});

	Some(ParsedUsgsEvent {
		source_event_id: truncate_chars(&source_event_id, 160),
		kind: EventKind::Earthquake,
		title,
		summary,
		occurred_at,
		time_precision: TimePrecision::Second,
		location,
		place_label,
		country,
		url: feature
			.properties
			.url
			.filter(|u| !u.trim().is_empty())
			.map(|u| truncate_chars(&u, 1000)),
		magnitude: feature.properties.mag.filter(|m| m.is_finite()),
		magnitude_unit,
	})
}

fn build_usgs_summary(
	props: &UsgsProperties,
	depth_km: Option<f64>,
	place_label: Option<&str>,
) -> String {
	let mut parts = Vec::new();
	if let Some(mag) = props.mag {
		let unit = props.mag_type.as_deref().unwrap_or("mag");
		parts.push(format!("Magnitude {mag:.2} ({unit})"));
	}
	if let Some(depth) = depth_km {
		parts.push(format!("depth {depth:.1} km"));
	}
	if let Some(place) = place_label {
		parts.push(place.to_owned());
	}
	if let Some(status) = props.status.as_deref()
		&& !status.is_empty()
	{
		parts.push(format!("status: {status}"));
	}
	if let Some(alert) = props.alert.as_deref()
		&& !alert.is_empty()
	{
		parts.push(format!("PAGER alert: {alert}"));
	}
	if props.tsunami == Some(1) {
		parts.push("tsunami flag set".to_owned());
	}
	truncate_chars(&parts.join("; "), 1200)
}

fn extract_usgs_country(place: &str) -> Option<String> {
	let (_, tail) = place.rsplit_once(", ")?;
	let trimmed = tail.trim();
	if trimmed.is_empty() {
		return None;
	}
	if trimmed.len() == 2 && trimmed.bytes().all(|b| b.is_ascii_uppercase()) {
		return Some(format!("United States ({trimmed})"));
	}
	Some(trimmed.to_owned())
}
