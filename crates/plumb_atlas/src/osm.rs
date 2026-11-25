//! OpenStreetMap history adapter using Overpass API attic snapshots and
//! augmented diffs (`[date:...]` + `[adiff:...,...]`).
//!
//! # Why Overpass attic instead of ohsome API
//!
//! As verified against live endpoints in November 2026:
//! - Legacy ohsome API v1 (`api.ohsome.org/v1`) is frozen at July 2026, returns
//!   `403 Forbidden` on `/v1/elements/geometry`, times out on
//!   `/v1/elementsFullHistory/geometry`, and shuts down on 30 November 2026.
//! - ohsome API v2 (`api.heigit.org/ohsome-api/v2`) requires a registered API key.
//! - The FOSSGIS Overpass API (`https://overpass-api.de/api/interpreter`) is
//!   public, current, requires no key, and supports attic queries (`[date:...]`)
//!   and augmented diffs (`[adiff:...,...]`) back to the `ODbL` relicensing epoch
//!   (`2012-09-12T06:55:00Z`).
//!
//! # Validity interval semantics
//!
//! Every feature version produced by this adapter carries
//! [`ValidityMeaning::RecordEdit`]: `valid_from` is the OSM version timestamp
//! (or window boundary when only a member node moved without incrementing the
//! way's own version), and `valid_to` is the timestamp of the superseding edit
//! or deletion. This records when mappers edited OpenStreetMap, not necessarily
//! when a physical structure was constructed or demolished.

use std::collections::BTreeMap;

use chrono::DateTime;
use chrono::TimeDelta;
use chrono::Utc;
use leptoskit_db::geo::Coord;
use leptoskit_db::geo::Geography;
use leptoskit_db::geo::Geometry;
use leptoskit_db::geo::LineString;
use leptoskit_db::geo::MultiLineString;
use leptoskit_db::geo::MultiPolygon;
use leptoskit_db::geo::Point;
use leptoskit_db::geo::Polygon;
use serde::Deserialize;

use crate::types::BBox;
use crate::types::FeatureKind;
use crate::types::FeatureProperties;

/// Default public Overpass API interpreter endpoint with attic support.
pub const DEFAULT_OVERPASS_URL: &str = "https://overpass-api.de/api/interpreter";

/// Earliest timestamp generally available in FOSSGIS Overpass attic files
/// (OpenStreetMap `ODbL` relicensing cutover).
pub const OSM_ATTIC_EARLIEST_ISO: &str = "2012-09-12T06:55:00Z";

/// Default step size in days for Overpass augmented diff windows.
pub const DEFAULT_ADIFF_WINDOW_DAYS: i64 = 365;

/// Parsed OpenStreetMap feature version ready for storage.
#[derive(Clone, Debug, PartialEq)]
pub struct ParsedOsmFeature {
	/// Stable source feature id (`node/<id>`, `way/<id>`, or `relation/<id>`).
	pub source_feature_id: String,
	/// OSM element version number.
	pub source_version: i64,
	/// OSM version timestamp.
	pub timestamp: DateTime<Utc>,
	/// Classified atlas feature kind.
	pub kind: FeatureKind,
	/// Finer subtype derived from the primary tag.
	pub subtype: Option<String>,
	/// Feature name when tagged.
	pub name: Option<String>,
	/// Parsed physical height in metres.
	pub height_m: Option<f64>,
	/// Parsed building level count.
	pub levels: Option<f64>,
	/// WGS 84 geometry.
	pub geometry: Geography<Geometry>,
	/// Structured typed properties.
	pub properties: FeatureProperties,
	/// Raw unmodified OSM tags.
	pub raw_tags: BTreeMap<String, String>,
}

/// One change record parsed from an Overpass `[adiff:"t1","t2"]` XML document.
#[derive(Clone, Debug, PartialEq)]
pub enum OsmDiffAction {
	/// A feature appeared during the window.
	Create {
		/// Newly created feature version.
		new: Box<ParsedOsmFeature>,
	},
	/// A feature's tags or geometry changed during the window.
	Modify {
		/// Previous state at window start (if it matched our feature kinds).
		old: Option<Box<ParsedOsmFeature>>,
		/// New state at window end (if it matches our feature kinds).
		new: Option<Box<ParsedOsmFeature>>,
		/// Source feature id (needed when `old` existed and `new` no longer matches).
		source_feature_id: String,
		/// Effective timestamp when the modification took effect.
		effective_at: DateTime<Utc>,
	},
	/// A feature was deleted during the window.
	Delete {
		/// Previous state before deletion (if it matched our feature kinds).
		old: Option<Box<ParsedOsmFeature>>,
		/// Source feature id.
		source_feature_id: String,
		/// Deletion timestamp reported by Overpass (or window end fallback).
		deleted_at: DateTime<Utc>,
	},
}

/// One step in a multi-year OSM history ingestion plan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HistoryStep {
	/// Snapshot of all matching features existing at `at`.
	Baseline {
		/// Snapshot timestamp.
		at: DateTime<Utc>,
	},
	/// Augmented diff covering changes between `from` and `to`.
	Adiff {
		/// Window start (exclusive/baseline).
		from: DateTime<Utc>,
		/// Window end (inclusive).
		to: DateTime<Utc>,
	},
}

impl HistoryStep {
	/// Stable checkpoint step name for resumable background jobs.
	pub fn step_name(&self, index: usize) -> String {
		match self {
			Self::Baseline { at } => {
				format!("osm_baseline_{index}_{}", at.format("%Y%m%dT%H%M%SZ"))
			}
			Self::Adiff { from, to } => {
				format!(
					"osm_adiff_{index}_{}_{}",
					from.format("%Y%m%d"),
					to.format("%Y%m%d")
				)
			}
		}
	}
}

/// Splits `[from, to]` into a baseline snapshot at `from` followed by sequential
/// augmented-diff windows of at most `window_days` days.
pub fn plan_history_steps(
	from: DateTime<Utc>,
	to: DateTime<Utc>,
	window_days: i64,
) -> Vec<HistoryStep> {
	let mut steps = vec![HistoryStep::Baseline { at: from }];

	if to <= from {
		return steps;
	}

	let step_delta = TimeDelta::days(window_days.max(1));
	let mut cursor = from;

	while cursor < to {
		let next = (cursor + step_delta).min(to);
		steps.push(HistoryStep::Adiff {
			from: cursor,
			to: next,
		});
		cursor = next;
	}

	steps
}

/// Builds the Overpass QL body shared by baseline and augmented-diff queries.
///
/// Uses `way` for linear/area themes that also participate in continent-scale
/// relations (such as `type=waterway` river super-relations or `place=state`
/// administrative boundaries), while keeping `relation` for `building`
/// multipolygons and `node` for point barriers (`gate`, `bollard`) and places.
fn overpass_feature_clauses(bbox: BBox) -> String {
	let b = bbox.overpass_bbox();
	format!(
		"(\n\
		  wr[\"building\"]({b});\n\
		  way[\"highway\"]({b});\n\
		  way[\"railway\"]({b});\n\
		  nw[\"barrier\"]({b});\n\
		  way[\"waterway\"]({b});\n\
		  way[\"natural\"~\"^(water|wetland|wood|scrub|grassland|sand|beach)$\"]({b});\n\
		  way[\"landuse\"]({b});\n\
		  nw[\"place\"]({b});\n\
		);"
	)
}

/// Builds an Overpass QL `[out:json][date:"..."]` baseline snapshot query.
pub fn build_baseline_query(bbox: BBox, at: DateTime<Utc>, timeout_secs: u32) -> String {
	let ts = at.format("%Y-%m-%dT%H:%M:%SZ");
	let clauses = overpass_feature_clauses(bbox);
	format!("[out:json][timeout:{timeout_secs}][date:\"{ts}\"];{clauses}out meta geom;")
}

/// Builds an Overpass QL `[out:xml][adiff:"...","..."]` augmented diff query.
pub fn build_adiff_query(
	bbox: BBox,
	from: DateTime<Utc>,
	to: DateTime<Utc>,
	timeout_secs: u32,
) -> String {
	let t1 = from.format("%Y-%m-%dT%H:%M:%SZ");
	let t2 = to.format("%Y-%m-%dT%H:%M:%SZ");
	let clauses = overpass_feature_clauses(bbox);
	format!("[out:xml][timeout:{timeout_secs}][adiff:\"{t1}\",\"{t2}\"];{clauses}out meta geom;")
}

/// URL-encodes an Overpass QL query into a `data=...` form payload.
pub fn encode_overpass_form(query: &str) -> String {
	let mut encoded = String::with_capacity(query.len() + 16);
	encoded.push_str("data=");

	for byte in query.bytes() {
		match byte {
			b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
				encoded.push(char::from(byte));
			}
			b' ' => encoded.push('+'),
			other => {
				use std::fmt::Write as _;
				let _ = write!(encoded, "%{other:02X}");
			}
		}
	}

	encoded
}

/// Classifies raw OSM tags into one of the seven atlas [`FeatureKind`]s.
pub fn classify_tags(tags: &BTreeMap<String, String>) -> Option<(FeatureKind, Option<String>)> {
	if let Some(val) = tags
		.get("building")
		.filter(|v| !v.eq_ignore_ascii_case("no"))
	{
		return Some((FeatureKind::Building, Some(val.clone())));
	}

	if let Some(val) = tags
		.get("highway")
		.filter(|v| !v.eq_ignore_ascii_case("no"))
	{
		return Some((FeatureKind::Road, Some(val.clone())));
	}

	if let Some(val) = tags
		.get("railway")
		.filter(|v| !v.eq_ignore_ascii_case("no"))
	{
		return Some((FeatureKind::Railway, Some(val.clone())));
	}

	if let Some(val) = tags
		.get("barrier")
		.filter(|v| !v.eq_ignore_ascii_case("no"))
	{
		return Some((FeatureKind::Barrier, Some(val.clone())));
	}

	if let Some(val) = tags
		.get("waterway")
		.filter(|v| !v.eq_ignore_ascii_case("no"))
	{
		return Some((FeatureKind::Water, Some(val.clone())));
	}

	if let Some(val) = tags.get("water") {
		return Some((FeatureKind::Water, Some(val.clone())));
	}

	if let Some(val) = tags.get("natural") {
		match val.as_str() {
			"water" | "coastline" | "wetland" | "bay" | "strait" => {
				return Some((FeatureKind::Water, Some(val.clone())));
			}
			"wood" | "scrub" | "heath" | "grassland" | "sand" | "beach" | "bare_rock" | "scree"
			| "mud" | "glacier" | "fell" | "meadow" => {
				return Some((FeatureKind::LandUse, Some(val.clone())));
			}
			_ => {}
		}
	}

	if let Some(val) = tags.get("landuse") {
		if matches!(val.as_str(), "reservoir" | "basin") {
			return Some((FeatureKind::Water, Some(val.clone())));
		}

		return Some((FeatureKind::LandUse, Some(val.clone())));
	}

	if let Some(val) = tags.get("place") {
		return Some((FeatureKind::Place, Some(val.clone())));
	}

	if tags.contains_key("name") {
		for key in ["amenity", "man_made", "aeroway", "leisure", "industrial"] {
			if let Some(val) = tags.get(key) {
				return Some((FeatureKind::Place, Some(format!("{key}:{val}"))));
			}
		}
	}

	None
}

/// Parses an OSM height string (`"12"`, `"12.5 m"`, `"40 ft"`, `"12'6\""`, `"14,2"`) into metres.
pub fn parse_height_m(raw: &str) -> Option<f64> {
	let trimmed = raw.trim();

	if trimmed.is_empty() {
		return None;
	}

	// Feet and inches form like `12'6"` or `12' 6"`.
	if let Some((feet_str, rest)) = trimmed.split_once('\'') {
		let feet = parse_decimal(feet_str)?;
		let inches_str = rest.trim().trim_end_matches('"').trim();
		let inches = if inches_str.is_empty() {
			0.0
		} else {
			parse_decimal(inches_str)?
		};
		let metres = feet * 0.3048 + inches * 0.0254;
		return valid_height(metres);
	}

	let lower = trimmed.to_ascii_lowercase();
	let (num_part, factor) = if let Some(prefix) = lower.strip_suffix("km") {
		(prefix, 1000.0)
	} else if let Some(prefix) = lower.strip_suffix("cm") {
		(prefix, 0.01)
	} else if let Some(prefix) = lower.strip_suffix("mm") {
		(prefix, 0.001)
	} else if let Some(prefix) = lower
		.strip_suffix("meters")
		.or_else(|| lower.strip_suffix("metres"))
		.or_else(|| lower.strip_suffix("meter"))
		.or_else(|| lower.strip_suffix("metre"))
		.or_else(|| lower.strip_suffix('m'))
	{
		(prefix, 1.0)
	} else if let Some(prefix) = lower
		.strip_suffix("feet")
		.or_else(|| lower.strip_suffix("foot"))
		.or_else(|| lower.strip_suffix("ft"))
	{
		(prefix, 0.3048)
	} else {
		(lower.as_str(), 1.0)
	};

	let value = parse_decimal(num_part)?;
	valid_height(value * factor)
}

/// Parses an OSM level count (`"4"`, `"2.5"`, `"3;4"`).
pub fn parse_levels(raw: &str) -> Option<f64> {
	let first = raw.split(';').next()?.trim();
	let value = parse_decimal(first)?;

	if value.is_finite() && (0.0..=250.0).contains(&value) {
		Some(value)
	} else {
		None
	}
}

fn parse_decimal(raw: &str) -> Option<f64> {
	let cleaned = raw.trim().replace(',', ".");
	let value = cleaned.parse::<f64>().ok()?;
	value.is_finite().then_some(value)
}

fn valid_height(metres: f64) -> Option<f64> {
	if metres.is_finite() && (0.0..=1500.0).contains(&metres) {
		Some(metres)
	} else {
		None
	}
}

fn extract_properties(
	tags: &BTreeMap<String, String>,
	changeset: Option<i64>,
) -> FeatureProperties {
	let height_m = tags
		.get("height")
		.or_else(|| tags.get("building:height"))
		.or_else(|| tags.get("est_height"))
		.and_then(|v| parse_height_m(v));

	let min_height_m = tags
		.get("min_height")
		.or_else(|| tags.get("building:min_height"))
		.and_then(|v| parse_height_m(v));

	let levels = tags
		.get("building:levels")
		.or_else(|| tags.get("levels"))
		.and_then(|v| parse_levels(v));

	let lanes = tags.get("lanes").and_then(|v| v.trim().parse::<u32>().ok());

	FeatureProperties {
		height_m,
		min_height_m,
		levels,
		roof_shape: tags.get("roof:shape").cloned(),
		surface: tags.get("surface").cloned(),
		lanes,
		oneway: tags.get("oneway").cloned(),
		access: tags.get("access").cloned(),
		tagged_start_date: tags.get("start_date").cloned(),
		tagged_end_date: tags.get("end_date").cloned(),
		changeset,
	}
}

fn is_area_kind(kind: FeatureKind, tags: &BTreeMap<String, String>) -> bool {
	if let Some(area) = tags.get("area") {
		if area.eq_ignore_ascii_case("yes") {
			return true;
		}

		if area.eq_ignore_ascii_case("no") {
			return false;
		}
	}

	match kind {
		FeatureKind::Building | FeatureKind::LandUse => true,
		FeatureKind::Water => !tags.contains_key("waterway"),
		FeatureKind::Road | FeatureKind::Railway | FeatureKind::Barrier | FeatureKind::Place => {
			false
		}
	}
}

fn coords_valid(coords: &[Coord<f64>]) -> bool {
	!coords.is_empty()
		&& coords.iter().all(|c| {
			c.x.is_finite()
				&& c.y.is_finite()
				&& (-180.0..=180.0).contains(&c.x)
				&& (-90.0..=90.0).contains(&c.y)
		})
}

fn way_geometry(
	coords: Vec<Coord<f64>>,
	kind: FeatureKind,
	tags: &BTreeMap<String, String>,
) -> Option<Geography<Geometry>> {
	if !coords_valid(&coords) {
		return None;
	}

	if coords.len() == 1 {
		return Some(Geography(Geometry::Point(Point::from(coords[0]))));
	}

	let closed = coords.len() >= 4 && coords.first() == coords.last();

	if closed && is_area_kind(kind, tags) {
		Some(Geography(Geometry::Polygon(Polygon::new(
			LineString::from(coords),
			Vec::new(),
		))))
	} else {
		Some(Geography(Geometry::LineString(LineString::from(coords))))
	}
}

fn relation_geometry(
	outer_ways: Vec<Vec<Coord<f64>>>,
	inner_ways: Vec<Vec<Coord<f64>>>,
	kind: FeatureKind,
	tags: &BTreeMap<String, String>,
) -> Option<Geography<Geometry>> {
	let outers = stitch_rings(outer_ways);
	let inners = stitch_rings(inner_ways);

	let closed_outers: Vec<LineString<f64>> = outers
		.iter()
		.filter(|ring| ring.len() >= 4 && ring.first() == ring.last() && coords_valid(ring))
		.cloned()
		.map(LineString::from)
		.collect();

	if !closed_outers.is_empty()
		&& (is_area_kind(kind, tags) || tags.get("type").is_some_and(|t| t == "multipolygon"))
	{
		let closed_inners: Vec<LineString<f64>> = inners
			.into_iter()
			.filter(|ring| ring.len() >= 4 && ring.first() == ring.last() && coords_valid(ring))
			.map(LineString::from)
			.collect();

		if closed_outers.len() == 1 {
			return Some(Geography(Geometry::Polygon(Polygon::new(
				closed_outers.into_iter().next()?,
				closed_inners,
			))));
		}

		let polys: Vec<Polygon<f64>> = closed_outers
			.into_iter()
			.map(|ext| Polygon::new(ext, Vec::new()))
			.collect();
		return Some(Geography(Geometry::MultiPolygon(MultiPolygon::new(polys))));
	}

	let lines: Vec<LineString<f64>> = outers
		.into_iter()
		.filter(|line| line.len() >= 2 && coords_valid(line))
		.map(LineString::from)
		.collect();

	if lines.is_empty() {
		None
	} else if lines.len() == 1 {
		Some(Geography(Geometry::LineString(lines.into_iter().next()?)))
	} else {
		Some(Geography(Geometry::MultiLineString(MultiLineString::new(
			lines,
		))))
	}
}

/// Stitches open way segments whose endpoints meet into closed rings when possible.
fn stitch_rings(mut segments: Vec<Vec<Coord<f64>>>) -> Vec<Vec<Coord<f64>>> {
	let mut result = Vec::new();

	while let Some(mut current) = segments.pop() {
		if current.len() < 2 {
			continue;
		}

		loop {
			if current.len() >= 4 && current.first() == current.last() {
				break;
			}

			let end = current[current.len() - 1];
			let match_pos = segments.iter().position(|seg| {
				seg.first().is_some_and(|&c| c == end) || seg.last().is_some_and(|&c| c == end)
			});

			let Some(idx) = match_pos else {
				break;
			};

			let mut next = segments.swap_remove(idx);

			if next.last().is_some_and(|&c| c == end) {
				next.reverse();
			}

			current.extend(next.into_iter().skip(1));
		}

		result.push(current);
	}

	result
}

// ---------------------------------------------------------------------------
// Overpass JSON baseline parser (`[out:json][date:"..."]`)
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct OverpassJsonResponse {
	#[serde(default)]
	elements: Vec<OverpassJsonElement>,
}

#[derive(Debug, Deserialize)]
struct OverpassJsonElement {
	#[serde(rename = "type")]
	kind: String,
	id: i64,
	#[serde(default)]
	version: Option<i64>,
	#[serde(default)]
	timestamp: Option<String>,
	#[serde(default)]
	changeset: Option<i64>,
	#[serde(default)]
	lat: Option<f64>,
	#[serde(default)]
	lon: Option<f64>,
	#[serde(default)]
	geometry: Vec<OverpassJsonCoord>,
	#[serde(default)]
	members: Vec<OverpassJsonMember>,
	#[serde(default)]
	tags: BTreeMap<String, String>,
}

#[derive(Debug, Deserialize)]
struct OverpassJsonCoord {
	lat: f64,
	lon: f64,
}

#[derive(Debug, Deserialize)]
struct OverpassJsonMember {
	#[serde(rename = "type")]
	kind: String,
	#[serde(default)]
	role: String,
	#[serde(default)]
	geometry: Vec<OverpassJsonCoord>,
}

/// Parses an Overpass `[out:json]` response (e.g. from `[date:"..."]`) into
/// classified [`ParsedOsmFeature`] items.
///
/// # Errors
///
/// Returns an error if the JSON payload cannot be parsed.
pub fn parse_overpass_json(
	bytes: &[u8],
	fallback_timestamp: DateTime<Utc>,
) -> Result<Vec<ParsedOsmFeature>, String> {
	let parsed: OverpassJsonResponse =
		serde_json::from_slice(bytes).map_err(|error| format!("invalid Overpass JSON: {error}"))?;
	let mut features = Vec::new();

	for elem in parsed.elements {
		let Some((kind, subtype)) = classify_tags(&elem.tags) else {
			continue;
		};

		let geometry = match elem.kind.as_str() {
			"node" => {
				let (Some(lon), Some(lat)) = (elem.lon, elem.lat) else {
					continue;
				};
				if !lon.is_finite()
					|| !lat.is_finite()
					|| !(-180.0..=180.0).contains(&lon)
					|| !(-90.0..=90.0).contains(&lat)
				{
					continue;
				}
				Geography(Geometry::Point(Point::new(lon, lat)))
			}
			"way" => {
				let coords: Vec<Coord<f64>> = elem
					.geometry
					.iter()
					.map(|pt| {
						Coord {
							x: pt.lon,
							y: pt.lat,
						}
					})
					.collect();
				let Some(geom) = way_geometry(coords, kind, &elem.tags) else {
					continue;
				};
				geom
			}
			"relation" => {
				let mut outers = Vec::new();
				let mut inners = Vec::new();

				for member in &elem.members {
					if member.kind != "way" || member.geometry.is_empty() {
						continue;
					}
					let coords: Vec<Coord<f64>> = member
						.geometry
						.iter()
						.map(|pt| {
							Coord {
								x: pt.lon,
								y: pt.lat,
							}
						})
						.collect();
					if member.role == "inner" {
						inners.push(coords);
					} else {
						outers.push(coords);
					}
				}

				let Some(geom) = relation_geometry(outers, inners, kind, &elem.tags) else {
					continue;
				};
				geom
			}
			_ => continue,
		};

		let timestamp = elem
			.timestamp
			.as_deref()
			.and_then(parse_rfc3339)
			.unwrap_or(fallback_timestamp);
		let properties = extract_properties(&elem.tags, elem.changeset);
		let name = elem.tags.get("name").cloned();

		features.push(ParsedOsmFeature {
			source_feature_id: format!("{}/{}", elem.kind, elem.id),
			source_version: elem.version.unwrap_or(1),
			timestamp,
			kind,
			subtype,
			name,
			height_m: properties.height_m,
			levels: properties.levels,
			geometry,
			properties,
			raw_tags: elem.tags,
		});
	}

	Ok(features)
}

// ---------------------------------------------------------------------------
// Overpass XML augmented diff parser (`[out:xml][adiff:"t1","t2"]`)
// ---------------------------------------------------------------------------

/// Parses an Overpass `[out:xml][adiff:"t1","t2"]` augmented diff response into
/// create/modify/delete actions.
///
/// # Errors
///
/// Returns an error if the XML payload is malformed.
pub fn parse_overpass_adiff_xml(
	xml_text: &str,
	window_end: DateTime<Utc>,
) -> Result<Vec<OsmDiffAction>, String> {
	let doc = roxmltree::Document::parse(xml_text)
		.map_err(|error| format!("invalid Overpass adiff XML: {error}"))?;
	let mut actions = Vec::new();

	for node in doc
		.root_element()
		.children()
		.filter(roxmltree::Node::is_element)
	{
		if node.tag_name().name() != "action" {
			continue;
		}

		let action_type = node.attribute("type").unwrap_or_default();

		match action_type {
			"create" => {
				if let Some(elem_node) = first_osm_child(node)
					&& let Some(feature) = parse_xml_osm_element(elem_node, window_end)
				{
					actions.push(OsmDiffAction::Create {
						new: Box::new(feature),
					});
				}
			}
			"modify" => {
				if let Some(action) = parse_adiff_modify(node, window_end) {
					actions.push(action);
				}
			}
			"delete" => {
				if let Some(action) = parse_adiff_delete(node, window_end) {
					actions.push(action);
				}
			}
			_ => {}
		}
	}

	Ok(actions)
}

fn parse_adiff_modify(
	node: roxmltree::Node<'_, '_>,
	window_end: DateTime<Utc>,
) -> Option<OsmDiffAction> {
	let old_elem = node
		.children()
		.find(|c| c.is_element() && c.tag_name().name() == "old")
		.and_then(first_osm_child);
	let new_elem = node
		.children()
		.find(|c| c.is_element() && c.tag_name().name() == "new")
		.and_then(first_osm_child);

	let old = old_elem
		.and_then(|e| parse_xml_osm_element(e, window_end))
		.map(Box::new);
	let new = new_elem
		.and_then(|e| parse_xml_osm_element(e, window_end))
		.map(Box::new);

	if old.is_none() && new.is_none() {
		return None;
	}

	let source_feature_id = new
		.as_ref()
		.map(|f| f.source_feature_id.clone())
		.or_else(|| old.as_ref().map(|f| f.source_feature_id.clone()))
		.or_else(|| new_elem.and_then(xml_feature_id))
		.or_else(|| old_elem.and_then(xml_feature_id))?;

	let new_ts = new_elem
		.and_then(|e| e.attribute("timestamp"))
		.and_then(parse_rfc3339);
	let old_ts = old_elem
		.and_then(|e| e.attribute("timestamp"))
		.and_then(parse_rfc3339);

	// If only child nodes moved, the way's own timestamp did not advance.
	let effective_at = match (old_ts, new_ts) {
		(Some(o), Some(n)) if n > o => n,
		(None, Some(n)) => n,
		_ => window_end,
	};

	Some(OsmDiffAction::Modify {
		old,
		new,
		source_feature_id,
		effective_at,
	})
}

fn parse_adiff_delete(
	node: roxmltree::Node<'_, '_>,
	window_end: DateTime<Utc>,
) -> Option<OsmDiffAction> {
	let old_elem = node
		.children()
		.find(|c| c.is_element() && c.tag_name().name() == "old")
		.and_then(first_osm_child);
	let new_elem = node
		.children()
		.find(|c| c.is_element() && c.tag_name().name() == "new")
		.and_then(first_osm_child);
	let old = old_elem
		.and_then(|e| parse_xml_osm_element(e, window_end))
		.map(Box::new);

	let source_feature_id = old
		.as_ref()
		.map(|f| f.source_feature_id.clone())
		.or_else(|| new_elem.and_then(xml_feature_id))
		.or_else(|| old_elem.and_then(xml_feature_id))?;

	let deleted_at = new_elem
		.and_then(|e| e.attribute("timestamp"))
		.and_then(parse_rfc3339)
		.unwrap_or(window_end);

	Some(OsmDiffAction::Delete {
		old,
		source_feature_id,
		deleted_at,
	})
}

fn first_osm_child<'a, 'input>(
	node: roxmltree::Node<'a, 'input>,
) -> Option<roxmltree::Node<'a, 'input>> {
	node.children().find(|child| {
		child.is_element() && matches!(child.tag_name().name(), "node" | "way" | "relation")
	})
}

fn xml_feature_id(node: roxmltree::Node<'_, '_>) -> Option<String> {
	let id = node.attribute("id")?;
	Some(format!("{}/{id}", node.tag_name().name()))
}

fn parse_xml_osm_element(
	node: roxmltree::Node<'_, '_>,
	fallback_timestamp: DateTime<Utc>,
) -> Option<ParsedOsmFeature> {
	if node.attribute("visible") == Some("false") {
		return None;
	}

	let elem_type = node.tag_name().name();
	let id = node.attribute("id")?;
	let version = node
		.attribute("version")
		.and_then(|v| v.parse::<i64>().ok())
		.unwrap_or(1);
	let changeset = node
		.attribute("changeset")
		.and_then(|v| v.parse::<i64>().ok());
	let timestamp = node
		.attribute("timestamp")
		.and_then(parse_rfc3339)
		.unwrap_or(fallback_timestamp);

	let mut tags = BTreeMap::new();

	for child in node.children().filter(roxmltree::Node::is_element) {
		if child.tag_name().name() == "tag"
			&& let (Some(k), Some(v)) = (child.attribute("k"), child.attribute("v"))
		{
			tags.insert(k.to_owned(), v.to_owned());
		}
	}

	let (kind, subtype) = classify_tags(&tags)?;

	let geometry = match elem_type {
		"node" => {
			let lat = node.attribute("lat")?.parse::<f64>().ok()?;
			let lon = node.attribute("lon")?.parse::<f64>().ok()?;
			if !lon.is_finite()
				|| !lat.is_finite()
				|| !(-180.0..=180.0).contains(&lon)
				|| !(-90.0..=90.0).contains(&lat)
			{
				return None;
			}
			Geography(Geometry::Point(Point::new(lon, lat)))
		}
		"way" => {
			let coords: Vec<Coord<f64>> = node
				.children()
				.filter(|c| c.is_element() && c.tag_name().name() == "nd")
				.filter_map(|nd| {
					let lat = nd.attribute("lat")?.parse::<f64>().ok()?;
					let lon = nd.attribute("lon")?.parse::<f64>().ok()?;
					Some(Coord { x: lon, y: lat })
				})
				.collect();
			way_geometry(coords, kind, &tags)?
		}
		"relation" => {
			let mut outers = Vec::new();
			let mut inners = Vec::new();

			for member in node
				.children()
				.filter(|c| c.is_element() && c.tag_name().name() == "member")
			{
				if member.attribute("type") != Some("way") {
					continue;
				}
				let coords: Vec<Coord<f64>> = member
					.children()
					.filter(|c| c.is_element() && c.tag_name().name() == "nd")
					.filter_map(|nd| {
						let lat = nd.attribute("lat")?.parse::<f64>().ok()?;
						let lon = nd.attribute("lon")?.parse::<f64>().ok()?;
						Some(Coord { x: lon, y: lat })
					})
					.collect();
				if coords.is_empty() {
					continue;
				}
				if member.attribute("role") == Some("inner") {
					inners.push(coords);
				} else {
					outers.push(coords);
				}
			}

			relation_geometry(outers, inners, kind, &tags)?
		}
		_ => return None,
	};

	let properties = extract_properties(&tags, changeset);
	let name = tags.get("name").cloned();

	Some(ParsedOsmFeature {
		source_feature_id: format!("{elem_type}/{id}"),
		source_version: version,
		timestamp,
		kind,
		subtype,
		name,
		height_m: properties.height_m,
		levels: properties.levels,
		geometry,
		properties,
		raw_tags: tags,
	})
}

fn parse_rfc3339(text: &str) -> Option<DateTime<Utc>> {
	DateTime::parse_from_rfc3339(text)
		.ok()
		.map(|dt| dt.with_timezone(&Utc))
}
