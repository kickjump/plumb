//! Database tables for the Plumb atlas service.
//!
//! Each table lives in the `atlas` service's own SQLite database, separate from
//! the main application database. Spatial columns use `#[db(geo(index))]`,
//! which creates SQLite R*Tree indexes and triggers managed by `leptoskit_db`.

#![cfg_attr(
	not(feature = "service"),
	expect(
		unused_imports,
		reason = "leptoskit_db::table strips server-only column fields on client builds"
	)
)]

use std::collections::BTreeMap;

use leptoskit_db::Id;
use leptoskit_db::Json;
use leptoskit_db::Timestamp;
use leptoskit_db::geo::Geography;
use leptoskit_db::geo::Geometry;
use leptoskit_db::geo::Point;
use leptoskit_db::geo::Polygon;
use leptoskit_db::table;

use crate::types::FeatureProperties;

// Background ingestion jobs and mutation receipts live in the `rpc` schema pack
// inside the atlas service's own database.
#[cfg(feature = "service")]
leptoskit_db::packs!(leptoskit_rpc);

/// A registered dataset in the atlas source catalogue.
#[table(name = "atlas_sources", index(kind))]
pub struct AtlasSource {
	/// Primary key.
	pub id: Id<Self>,
	/// Unique machine-readable slug (for example `osm-overpass-attic`).
	#[db(unique, min_len = 1, max_len = 80)]
	pub slug: String,
	/// Human-readable dataset name.
	#[db(min_len = 1, max_len = 200)]
	pub name: String,
	/// Dataset publisher or maintainer.
	#[db(min_len = 1, max_len = 200)]
	pub publisher: String,
	/// Licence identifier (for example `ODbL-1.0`).
	#[db(min_len = 1, max_len = 120)]
	pub licence: String,
	/// Exact attribution string required by the licence.
	#[db(min_len = 1, max_len = 400)]
	pub attribution_text: String,
	/// Plain-language summary of terms (one or two sentences).
	#[db(min_len = 1, max_len = 1000)]
	pub terms_summary: String,
	/// Source or licence URL.
	#[db(min_len = 1, max_len = 500)]
	pub url: String,
	/// Broad category (`vector`, `terrain`, `imagery`, `events`, `news`).
	#[db(one_of("vector", "terrain", "imagery", "events", "news"))]
	pub kind: String,
	/// Creation timestamp.
	#[db(created_at)]
	pub created_at: Timestamp,
	/// Last update timestamp.
	#[db(updated_at)]
	pub updated_at: Timestamp,
}

/// Ledger of areas and time ranges collected for each source and layer.
#[table(
	name = "atlas_coverage",
	index(source_slug, layer),
	index(layer, status)
)]
pub struct AtlasCoverage {
	/// Primary key.
	pub id: Id<Self>,
	/// Foreign key to the dataset in [`AtlasSource`].
	#[db(on_delete = restrict)]
	pub source_id: Id<AtlasSource>,
	/// Denormalized source slug for direct filtering and attribution.
	#[db(min_len = 1, max_len = 80)]
	pub source_slug: String,
	/// Layer name (for example `osm_history`, `copernicus-glo-30`, or a GIBS layer).
	#[db(min_len = 1, max_len = 160)]
	pub layer: String,
	/// Spatial extent polygon, indexed with an R*Tree on SQLite.
	#[db(geo(index))]
	pub area: Geography<Polygon>,
	/// Western longitude of the covered box.
	pub west: f64,
	/// Southern latitude of the covered box.
	pub south: f64,
	/// Eastern longitude of the covered box.
	pub east: f64,
	/// Northern latitude of the covered box.
	pub north: f64,
	/// Start of the collected time range, if temporal.
	pub time_start: Option<Timestamp>,
	/// End of the collected time range, if temporal.
	pub time_end: Option<Timestamp>,
	/// Honest lower bound of available data recorded for this area.
	pub earliest_data_at: Option<Timestamp>,
	/// When this collection completed or last updated.
	pub collected_at: Timestamp,
	/// Status of the collection (`running`, `complete`, `partial`, `failed`).
	#[db(
		one_of("running", "complete", "partial", "failed"),
		default = "running"
	)]
	pub status: String,
	/// Number of feature versions or tiles written.
	#[db(min = 0, default = 0)]
	pub items_ingested: i64,
	/// Honest notes about coverage limits, date boundaries, or failures.
	#[db(max_len = 2000)]
	pub notes: Option<String>,
	/// Creation timestamp.
	#[db(created_at)]
	pub created_at: Timestamp,
	/// Last update timestamp.
	#[db(updated_at)]
	pub updated_at: Timestamp,
}

/// One version of a map feature with spatial indexing and a typed validity interval.
#[table(
	name = "atlas_features",
	index(kind, valid_from, valid_to),
	index(source_slug, source_feature_id),
	index(valid_from, valid_to)
)]
pub struct AtlasFeature {
	/// Primary key.
	pub id: Id<Self>,
	/// Deterministic uniqueness key for idempotent upserts
	/// (`<source_slug>|<source_feature_id>|v<source_version>|<valid_from_rfc3339>`).
	#[db(unique, min_len = 1, max_len = 255)]
	pub version_key: String,
	/// Foreign key to [`AtlasSource`].
	#[db(on_delete = restrict)]
	pub source_id: Id<AtlasSource>,
	/// Denormalized source slug for `ODbL` separation and export.
	#[db(min_len = 1, max_len = 80)]
	pub source_slug: String,
	/// The source's own identifier (for example `way/561982670`).
	#[db(min_len = 1, max_len = 120)]
	pub source_feature_id: String,
	/// The source's own version number.
	#[db(min = 0)]
	pub source_version: i64,
	/// Top-level feature kind (`building`, `road`, `railway`, `barrier`, `water`, `land_use`, `place`).
	#[db(one_of("building", "road", "railway", "barrier", "water", "land_use", "place"))]
	pub kind: String,
	/// Finer subtype (for example `industrial`, `residential`, `fence`, `gate`).
	#[db(max_len = 120)]
	pub subtype: Option<String>,
	/// Human-readable name when tagged.
	#[db(max_len = 400)]
	pub name: Option<String>,
	/// Physical height in metres when known.
	pub height_m: Option<f64>,
	/// Number of above-ground levels when known.
	pub levels: Option<f64>,
	/// WGS 84 geometry indexed with an R*Tree on SQLite.
	#[db(geo(index))]
	pub geometry: Geography<Geometry>,
	/// Structured typed properties extracted from the source tags.
	pub properties: Json<FeatureProperties>,
	/// Lossless raw key/value tags from the source.
	pub raw_tags: Json<BTreeMap<String, String>>,
	/// Inclusive start of the validity interval `[valid_from, valid_to)`.
	pub valid_from: Timestamp,
	/// Exclusive end of the validity interval, or `None` when still active.
	pub valid_to: Option<Timestamp>,
	/// What `[valid_from, valid_to)` represents (`record_edit`, `observed_existence`, `authoritative_effective`).
	#[db(one_of("record_edit", "observed_existence", "authoritative_effective"))]
	pub interval_meaning: String,
	/// Creation timestamp.
	#[db(created_at)]
	pub created_at: Timestamp,
	/// Last update timestamp.
	#[db(updated_at)]
	pub updated_at: Timestamp,
}

/// Stored raster or terrain tile bytes keyed by layer, time, and tile address.
#[table(
	name = "atlas_tiles",
	unique(layer, time_key, z, x, y),
	index(layer, time_key)
)]
pub struct AtlasTile {
	/// Primary key.
	pub id: Id<Self>,
	/// Deterministic uniqueness key (`<layer>|<time_key>|<z>|<x>|<y>`).
	#[db(unique, min_len = 1, max_len = 255)]
	pub tile_key: String,
	/// Layer slug (for example `copernicus-glo-30` or `gibs/VIIRS_NOAA20_CorrectedReflectance_TrueColor`).
	#[db(min_len = 1, max_len = 160)]
	pub layer: String,
	/// Canonical time key (`static` for static terrain, `YYYY-MM-DD` for daily imagery).
	#[db(min_len = 1, max_len = 64)]
	pub time_key: String,
	/// Zoom or matrix level.
	#[db(min = 0, max = 30)]
	pub z: i32,
	/// Tile column (x).
	#[db(min = 0)]
	pub x: i32,
	/// Tile row (y).
	#[db(min = 0)]
	pub y: i32,
	/// Tile format (`png`, `jpeg`).
	#[db(min_len = 1, max_len = 32)]
	pub format: String,
	/// MIME content type (`image/png`, `image/jpeg`).
	#[db(min_len = 1, max_len = 120)]
	pub content_type: String,
	/// Foreign key to [`AtlasSource`].
	#[db(on_delete = restrict)]
	pub source_id: Id<AtlasSource>,
	/// Denormalized source slug.
	#[db(min_len = 1, max_len = 80)]
	pub source_slug: String,
	/// Upstream acquisition or release timestamp for this tile.
	pub acquired_at: Timestamp,
	/// When the atlas stored this tile.
	pub fetched_at: Timestamp,
	/// Actual upstream layer header (such as GIBS `layer-identifier-actual`), if any.
	#[db(max_len = 200)]
	pub actual_layer: Option<String>,
	/// Actual upstream time header (such as GIBS `layer-time-actual`), if any.
	#[db(max_len = 64)]
	pub actual_time: Option<String>,
	/// Strong `ETag` (SHA-256 hex digest of `data`).
	#[db(min_len = 1, max_len = 128)]
	pub etag: String,
	/// Length of `data` in bytes.
	#[db(min = 0)]
	pub byte_len: i64,
	/// Raw tile image bytes.
	pub data: Vec<u8>,
	/// Creation timestamp.
	#[db(created_at)]
	pub created_at: Timestamp,
	/// Last update timestamp.
	#[db(updated_at)]
	pub updated_at: Timestamp,
}

/// Dated, optionally located world event collected from an open source.
#[table(
	name = "atlas_events",
	index(occurred_at),
	index(kind, occurred_at),
	index(source_slug, occurred_at),
	index(magnitude, occurred_at)
)]
pub struct AtlasEvent {
	/// Primary key.
	pub id: Id<Self>,
	/// Deterministic uniqueness key for idempotent upserts (`<source_slug>|<source_event_id>`).
	#[db(unique, min_len = 1, max_len = 255)]
	pub event_key: String,
	/// Foreign key to [`AtlasSource`].
	#[db(on_delete = restrict)]
	pub source_id: Id<AtlasSource>,
	/// Denormalized source slug for licence separation and attribution.
	#[db(min_len = 1, max_len = 80)]
	pub source_slug: String,
	/// The upstream source's own stable identifier for this event.
	#[db(min_len = 1, max_len = 160)]
	pub source_event_id: String,
	/// Top-level event kind (`earthquake`, `storm`, `wildfire`, `volcanic_activity`,
	/// `launch`, `armed_conflict`, `protest`, `political_event`, `disaster`, `other`).
	#[db(one_of(
		"earthquake",
		"storm",
		"wildfire",
		"volcanic_activity",
		"launch",
		"armed_conflict",
		"protest",
		"political_event",
		"disaster",
		"other"
	))]
	pub kind: String,
	/// Concise event title.
	#[db(min_len = 1, max_len = 400)]
	pub title: String,
	/// Short plain-text summary.
	#[db(max_len = 1200)]
	pub summary: String,
	/// When the event occurred (UTC).
	pub occurred_at: Timestamp,
	/// Precision of `occurred_at` (`second`, `minute`, `hour`, `day`, `month`).
	#[db(one_of("second", "minute", "hour", "day", "month"))]
	pub time_precision: String,
	/// WGS 84 event point indexed with an R*Tree on SQLite, when located.
	#[db(geo(index))]
	pub location: Option<Geography<Point>>,
	/// Human-readable place label when known.
	#[db(max_len = 300)]
	pub place_label: Option<String>,
	/// Country name or ISO code when known.
	#[db(max_len = 120)]
	pub country: Option<String>,
	/// Upstream reference or event URL.
	#[db(max_len = 1000)]
	pub url: Option<String>,
	/// Optional numeric magnitude (for example earthquake magnitude or wind speed).
	pub magnitude: Option<f64>,
	/// Optional unit for `magnitude`.
	#[db(max_len = 32)]
	pub magnitude_unit: Option<String>,
	/// When the atlas fetched this event from its source.
	pub fetched_at: Timestamp,
	/// Creation timestamp.
	#[db(created_at)]
	pub created_at: Timestamp,
	/// Last update timestamp.
	#[db(updated_at)]
	pub updated_at: Timestamp,
}

/// Published news article metadata and link about a searched subject.
///
/// Stores only link, metadata, and at most a short excerpt — never full article text.
#[table(
	name = "atlas_news_items",
	index(query_key, first_seen_at),
	index(source_slug, query_key, first_seen_at),
	index(publisher, first_seen_at)
)]
pub struct AtlasNewsItem {
	/// Primary key.
	pub id: Id<Self>,
	/// Deterministic uniqueness key (`<source_slug>|<query_key>|<url_sha256_prefix>`).
	#[db(unique, min_len = 1, max_len = 255)]
	pub item_key: String,
	/// Foreign key to [`AtlasSource`].
	#[db(on_delete = restrict)]
	pub source_id: Id<AtlasSource>,
	/// Denormalized source slug for attribution.
	#[db(min_len = 1, max_len = 80)]
	pub source_slug: String,
	/// Canonical lowercase query string under which this item was collected.
	#[db(min_len = 1, max_len = 200)]
	pub query_key: String,
	/// Published article URL.
	#[db(min_len = 1, max_len = 1200)]
	pub url: String,
	/// Article title or headline.
	#[db(min_len = 1, max_len = 600)]
	pub title: String,
	/// Precomputed normalized headline for near-copy grouping.
	#[db(max_len = 600)]
	pub normalized_title: String,
	/// Optional short excerpt (capped at 400 characters; never full article text).
	#[db(max_len = 500)]
	pub excerpt: Option<String>,
	/// Publisher domain or outlet name.
	#[db(min_len = 1, max_len = 200)]
	pub publisher: String,
	/// Publisher's country when provided by the source.
	#[db(max_len = 120)]
	pub publisher_country: Option<String>,
	/// Article language when provided by the source.
	#[db(max_len = 80)]
	pub language: Option<String>,
	/// Publication timestamp when explicitly supplied by the source.
	pub published_at: Option<Timestamp>,
	/// Timestamp when the upstream index first saw the article.
	pub first_seen_at: Timestamp,
	/// Places mentioned by the article when supplied by the source.
	pub mentioned_places: Json<Vec<String>>,
	/// When the atlas fetched this item.
	pub fetched_at: Timestamp,
	/// Creation timestamp.
	#[db(created_at)]
	pub created_at: Timestamp,
	/// Last update timestamp.
	#[db(updated_at)]
	pub updated_at: Timestamp,
}

leptoskit_db::export_schema!();

/// Every committed SQLite migration for the atlas service.
#[cfg(feature = "service")]
pub static MIGRATIONS: &[leptoskit_db::Migration] = leptoskit_db::migrations!("migrations");

/// Discoverable metadata for an atomically published, single-date photo cut-out.
#[table(name = "atlas_ground_photos", index(captured_at))]
pub struct AtlasGroundPhoto {
	/// Primary key.
	pub id: Id<Self>,
	/// Hash of the acquisition and cut-out metadata.
	#[db(unique, min_len = 64, max_len = 64)]
	pub capture_key: String,
	/// Registered imagery source.
	#[db(on_delete = restrict)]
	pub source_id: Id<AtlasSource>,
	/// Largest delivered footprint, indexed for discovery.
	#[db(geo(index))]
	pub footprint: Geography<Polygon>,
	/// Publisher's acquisition time, or start of the acquisition date.
	pub captured_at: Timestamp,
	/// Display metadata and content-addressed image descriptions.
	#[db(private)]
	pub manifest: Json<crate::ground_wire::GroundCapture>,
}
