//! Client-safe shared types for the Plumb atlas service.

use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use chrono::DateTime;
use chrono::Utc;
use leptoskit_db::geo::Geography;
use leptoskit_db::geo::Geometry;
use leptoskit_db::geo::Polygon;
use leptoskit_db::geo::polygon;
use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;

/// Geographic bounding box in WGS 84 degrees (west, south, east, north).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BBox {
	/// Western longitude in degrees (`-180.0..=180.0`).
	pub west: f64,
	/// Southern latitude in degrees (`-90.0..=90.0`).
	pub south: f64,
	/// Eastern longitude in degrees (`-180.0..=180.0`).
	pub east: f64,
	/// Northern latitude in degrees (`-90.0..=90.0`).
	pub north: f64,
}

impl BBox {
	/// Constructs and validates a geographic bounding box.
	///
	/// # Errors
	///
	/// Returns an error if any coordinate is non-finite, outside WGS 84 bounds,
	/// or if `west >= east` or `south >= north`.
	pub fn new(west: f64, south: f64, east: f64, north: f64) -> Result<Self, String> {
		let coords = [west, south, east, north];

		if !coords.into_iter().all(f64::is_finite) {
			return Err("bounding box coordinates must be finite".to_owned());
		}

		if !(-180.0..=180.0).contains(&west) || !(-180.0..=180.0).contains(&east) {
			return Err("bounding box longitudes must lie in -180..=180".to_owned());
		}

		if !(-90.0..=90.0).contains(&south) || !(-90.0..=90.0).contains(&north) {
			return Err("bounding box latitudes must lie in -90..=90".to_owned());
		}

		if west >= east {
			return Err(format!(
				"bounding box west ({west}) must be strictly less than east ({east})"
			));
		}

		if south >= north {
			return Err(format!(
				"bounding box south ({south}) must be strictly less than north ({north})"
			));
		}

		Ok(Self {
			west,
			south,
			east,
			north,
		})
	}

	/// Parses `west,south,east,north`.
	///
	/// # Errors
	///
	/// Returns an error if the string does not hold four valid coordinates.
	pub fn parse_csv(text: &str) -> Result<Self, String> {
		let parts: Vec<&str> = text.split(',').map(str::trim).collect();

		if parts.len() != 4 {
			return Err("expected bbox as west,south,east,north".to_owned());
		}

		let parse = |s: &str, name: &str| {
			s.parse::<f64>()
				.map_err(|_| format!("invalid {name} coordinate `{s}`"))
		};

		Self::new(
			parse(parts[0], "west")?,
			parse(parts[1], "south")?,
			parse(parts[2], "east")?,
			parse(parts[3], "north")?,
		)
	}

	/// Converts this bounding box to a WGS 84 polygon for spatial queries.
	pub fn to_geography_polygon(self) -> Geography<Polygon> {
		Geography(polygon![
			(x: self.west, y: self.south),
			(x: self.east, y: self.south),
			(x: self.east, y: self.north),
			(x: self.west, y: self.north),
			(x: self.west, y: self.south),
		])
	}

	/// Returns whether this bounding box overlaps another bounding box.
	pub fn intersects(self, other: Self) -> bool {
		self.west <= other.east
			&& self.east >= other.west
			&& self.south <= other.north
			&& self.north >= other.south
	}

	/// Formats this box for Overpass QL (`south,west,north,east`).
	pub fn overpass_bbox(self) -> String {
		format!(
			"{:.6},{:.6},{:.6},{:.6}",
			self.south, self.west, self.north, self.east
		)
	}
}

/// Top-level classification of a map feature in the atlas.
#[derive(
	Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum FeatureKind {
	/// A building or man-made structure footprint.
	Building,
	/// A road, street, track, or pedestrian path.
	Road,
	/// A railway line, siding, or rail corridor.
	Railway,
	/// A physical barrier such as a fence, wall, gate, or bollard.
	Barrier,
	/// A water body or waterway.
	Water,
	/// Land cover or land use polygon (industrial, residential, forest, etc.).
	LandUse,
	/// A named place, facility, or landmark.
	Place,
}

impl FeatureKind {
	/// Every supported feature kind in canonical order.
	pub const ALL: [Self; 7] = [
		Self::Building,
		Self::Road,
		Self::Railway,
		Self::Barrier,
		Self::Water,
		Self::LandUse,
		Self::Place,
	];

	/// Returns the canonical `snake_case` database representation.
	pub const fn as_str(self) -> &'static str {
		match self {
			Self::Building => "building",
			Self::Road => "road",
			Self::Railway => "railway",
			Self::Barrier => "barrier",
			Self::Water => "water",
			Self::LandUse => "land_use",
			Self::Place => "place",
		}
	}
}

impl fmt::Display for FeatureKind {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.write_str(self.as_str())
	}
}

impl FromStr for FeatureKind {
	type Err = String;

	fn from_str(s: &str) -> Result<Self, Self::Err> {
		match s.trim().to_ascii_lowercase().as_str() {
			"building" | "buildings" => Ok(Self::Building),
			"road" | "roads" | "highway" => Ok(Self::Road),
			"railway" | "railways" | "rail" => Ok(Self::Railway),
			"barrier" | "barriers" => Ok(Self::Barrier),
			"water" | "waterway" => Ok(Self::Water),
			"land_use" | "landuse" => Ok(Self::LandUse),
			"place" | "places" => Ok(Self::Place),
			other => Err(format!("unknown feature kind `{other}`")),
		}
	}
}

/// What a feature version's `[valid_from, valid_to)` interval actually means.
///
/// Sources differ fundamentally: an OpenStreetMap changeset timestamp says when
/// a mapper edited the database record, not when a building was constructed or
/// demolished. Storing this distinction lets clients label dates honestly.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ValidityMeaning {
	/// Timestamps come from upstream record edits (for example OSM version and
	/// deletion timestamps), not necessarily physical construction or demolition.
	RecordEdit,
	/// Timestamps reflect when the feature was observed or surveyed to exist
	/// (for example dated satellite imagery interpretation or field survey).
	ObservedExistence,
	/// Timestamps reflect an official administrative or cadastral effective span.
	AuthoritativeEffective,
}

impl ValidityMeaning {
	/// Returns the canonical `snake_case` database value.
	pub const fn as_str(self) -> &'static str {
		match self {
			Self::RecordEdit => "record_edit",
			Self::ObservedExistence => "observed_existence",
			Self::AuthoritativeEffective => "authoritative_effective",
		}
	}

	/// Plain-language explanation suitable for showing in the UI.
	pub const fn label(self) -> &'static str {
		match self {
			Self::RecordEdit => {
				"Source record edit history (dates reflect when mappers edited the record, not necessarily when the physical world changed)"
			}
			Self::ObservedExistence => {
				"Observed existence (dates reflect when the feature was observed in dated imagery or survey)"
			}
			Self::AuthoritativeEffective => {
				"Authoritative effective period (dates reflect official cadastral or administrative records)"
			}
		}
	}
}

impl fmt::Display for ValidityMeaning {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.write_str(self.as_str())
	}
}

impl FromStr for ValidityMeaning {
	type Err = String;

	fn from_str(s: &str) -> Result<Self, Self::Err> {
		match s {
			"record_edit" => Ok(Self::RecordEdit),
			"observed_existence" => Ok(Self::ObservedExistence),
			"authoritative_effective" => Ok(Self::AuthoritativeEffective),
			other => Err(format!("unknown validity meaning `{other}`")),
		}
	}
}

/// Typed domain properties extracted from raw source tags.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FeatureProperties {
	/// Physical height in metres, when known.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub height_m: Option<f64>,
	/// Minimum elevation above ground in metres (`min_height`), when known.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub min_height_m: Option<f64>,
	/// Number of above-ground building levels, when known.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub levels: Option<f64>,
	/// Roof shape or material, when tagged.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub roof_shape: Option<String>,
	/// Surface material (asphalt, gravel, concrete, etc.).
	#[serde(skip_serializing_if = "Option::is_none")]
	pub surface: Option<String>,
	/// Number of traffic lanes, when tagged on roads.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub lanes: Option<u32>,
	/// One-way status (`yes`, `no`, `-1`) on roads or paths.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub oneway: Option<String>,
	/// Access restriction (`private`, `permissive`, `no`, `military`, etc.).
	#[serde(skip_serializing_if = "Option::is_none")]
	pub access: Option<String>,
	/// Tagged `start_date` from the source, if a mapper recorded physical opening.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub tagged_start_date: Option<String>,
	/// Tagged `end_date` from the source, if a mapper recorded demolition or closure.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub tagged_end_date: Option<String>,
	/// OSM changeset identifier, when sourced from OpenStreetMap.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub changeset: Option<i64>,
}

/// Public representation of a registered data source and its licence terms.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SourceRecord {
	/// Stable machine-readable identifier (for example `osm-overpass-attic`).
	pub slug: String,
	/// Display name of the dataset.
	pub name: String,
	/// Publisher or steward of the dataset.
	pub publisher: String,
	/// Licence identifier (for example `ODbL-1.0`).
	pub licence: String,
	/// Exact attribution string required by the licence.
	pub attribution_text: String,
	/// One or two plain sentences summarizing key terms (share-alike, attribution, etc.).
	pub terms_summary: String,
	/// Canonical dataset or licence URL.
	pub url: String,
	/// Broad category (`vector`, `terrain`, `imagery`).
	pub kind: String,
}

/// One recorded coverage entry for a source and layer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CoverageEntry {
	/// Source slug from the catalogue.
	pub source_slug: String,
	/// Layer name (for example `osm_history`, `copernicus-glo-30`, or a GIBS layer).
	pub layer: String,
	/// Covered geographic bounding box.
	pub bbox: BBox,
	/// Start of the collected time range, if temporal.
	pub time_start: Option<DateTime<Utc>>,
	/// End of the collected time range, if temporal.
	pub time_end: Option<DateTime<Utc>>,
	/// Honest lower bound of actual recorded data in this entry.
	pub earliest_data_at: Option<DateTime<Utc>>,
	/// When the atlas collected this entry.
	pub collected_at: DateTime<Utc>,
	/// Collection status (`running`, `complete`, `partial`, `failed`).
	pub status: String,
	/// Number of feature versions or tiles stored by this collection.
	pub items_ingested: i64,
	/// Plain notes including caveats or errors.
	pub notes: Option<String>,
}

/// Answer to "what do we have for this place, and for which dates?".
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CoverageReport {
	/// Queried bounding box.
	pub bbox: BBox,
	/// Matching coverage entries.
	pub entries: Vec<CoverageEntry>,
	/// Earliest timestamp covered across matching entries, if any.
	pub earliest_covered_at: Option<DateTime<Utc>>,
	/// Latest timestamp covered across matching entries, if any.
	pub latest_covered_at: Option<DateTime<Utc>>,
	/// Honest summary statement, including any "nothing before <date>" caveat.
	pub summary: String,
}

/// One version of a map feature returned by atlas queries.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FeatureVersion {
	/// Source slug from the catalogue.
	pub source_slug: String,
	/// The source's own identifier (for example `way/561982670`).
	pub source_feature_id: String,
	/// The source's own version number.
	pub source_version: i64,
	/// Top-level feature kind.
	pub kind: FeatureKind,
	/// Finer subtype (for example `industrial`, `fence`, `secondary`).
	pub subtype: Option<String>,
	/// Feature name, when present.
	pub name: Option<String>,
	/// Height in metres, when known.
	pub height_m: Option<f64>,
	/// Building level count, when known.
	pub levels: Option<f64>,
	/// WGS 84 geometry serialized as `GeoJSON`.
	pub geometry: Geography<Geometry>,
	/// Typed domain properties.
	pub properties: FeatureProperties,
	/// Unmodified key/value tags from the upstream source.
	pub raw_tags: BTreeMap<String, String>,
	/// Inclusive start of the validity interval `[valid_from, valid_to)`.
	pub valid_from: DateTime<Utc>,
	/// Exclusive end of the validity interval, or `None` if still open-ended.
	pub valid_to: Option<DateTime<Utc>>,
	/// What `[valid_from, valid_to)` represents for this source.
	pub interval_meaning: ValidityMeaning,
	/// Human-readable label for `interval_meaning`.
	pub interval_meaning_label: String,
}

/// Bounded, paginated page of feature versions.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FeaturePage {
	/// Feature versions on this page.
	pub items: Vec<FeatureVersion>,
	/// Page size that was applied.
	pub limit: u32,
	/// Offset that was applied.
	pub offset: u32,
	/// Whether more matching rows exist past this page.
	pub has_more: bool,
	/// Offset to pass for the next page when `has_more` is true.
	pub next_offset: Option<u32>,
	/// Distinct sources represented in these results, for attribution.
	pub sources: Vec<SourceRecord>,
}

/// Metadata for a stored raster or terrain tile (without raw bytes).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TileInfo {
	/// Layer slug (for example `copernicus-glo-30` or `gibs/VIIRS_NOAA20_CorrectedReflectance_TrueColor`).
	pub layer: String,
	/// Canonical time key (`static` or `YYYY-MM-DD`).
	pub time_key: String,
	/// Zoom / matrix level.
	pub z: i32,
	/// Tile column.
	pub x: i32,
	/// Tile row.
	pub y: i32,
	/// File format (`png`, `jpeg`).
	pub format: String,
	/// MIME content type.
	pub content_type: String,
	/// Source slug from the catalogue.
	pub source_slug: String,
	/// Acquisition or release timestamp of the tile data.
	pub acquired_at: DateTime<Utc>,
	/// Strong `ETag` (SHA-256 hex digest).
	pub etag: String,
	/// Size in bytes.
	pub byte_len: i64,
}

/// Status returned when an ingestion job is enqueued.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct EnqueuedIngest {
	/// Background job ID, watchable through `leptoskit_rpc::use_job`.
	pub job_id: String,
	/// Source slug being ingested.
	pub source_slug: String,
	/// Layer name being ingested.
	pub layer: String,
}

/// Converts a slice of [`FeatureVersion`] values into a `GeoJSON` `FeatureCollection`
/// with source attribution metadata attached at the collection level.
pub fn to_geojson_collection(
	features: &[FeatureVersion],
	sources: &[SourceRecord],
) -> serde_json::Value {
	let items: Vec<serde_json::Value> = features
		.iter()
		.map(|feature| {
			let geometry = serde_json::to_value(&feature.geometry).unwrap_or(serde_json::Value::Null);
			serde_json::json!({
				"type": "Feature",
				"id": format!("{}:{}@v{}", feature.source_slug, feature.source_feature_id, feature.source_version),
				"geometry": geometry,
				"properties": {
					"source": feature.source_slug,
					"source_feature_id": feature.source_feature_id,
					"source_version": feature.source_version,
					"kind": feature.kind.as_str(),
					"subtype": feature.subtype,
					"name": feature.name,
					"height_m": feature.height_m,
					"levels": feature.levels,
					"valid_from": feature.valid_from.to_rfc3339(),
					"valid_to": feature.valid_to.map(|ts| ts.to_rfc3339()),
					"interval_meaning": feature.interval_meaning.as_str(),
					"interval_meaning_label": feature.interval_meaning_label,
					"typed_properties": feature.properties,
					"raw_tags": feature.raw_tags,
				}
			})
		})
		.collect();

	let attribution: Vec<serde_json::Value> = sources
		.iter()
		.map(|source| {
			serde_json::json!({
				"slug": source.slug,
				"name": source.name,
				"publisher": source.publisher,
				"licence": source.licence,
				"attribution": source.attribution_text,
				"terms": source.terms_summary,
				"url": source.url,
			})
		})
		.collect();

	serde_json::json!({
		"type": "FeatureCollection",
		"attribution": attribution,
		"features": items,
	})
}

/// Checks whether a half-open interval `[valid_from, valid_to)` contains `as_of`.
pub fn interval_contains(
	valid_from: DateTime<Utc>,
	valid_to: Option<DateTime<Utc>>,
	as_of: DateTime<Utc>,
) -> bool {
	valid_from <= as_of && valid_to.is_none_or(|end| end > as_of)
}

/// Checks whether a half-open interval `[valid_from, valid_to)` overlaps the closed
/// query range `[range_start, range_end]`.
pub fn interval_overlaps(
	valid_from: DateTime<Utc>,
	valid_to: Option<DateTime<Utc>>,
	range_start: DateTime<Utc>,
	range_end: DateTime<Utc>,
) -> bool {
	valid_from <= range_end && valid_to.is_none_or(|end| end > range_start)
}
