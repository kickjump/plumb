//! Ingestion framework: built-in source catalogue, idempotent feature and tile
//! storage, coverage ledger bookkeeping, and source adapters for OpenStreetMap
//! history, Copernicus GLO-30 terrain, and NASA GIBS imagery.

use std::collections::BTreeMap;
use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::OnceLock;

use chrono::DateTime;
use chrono::Utc;
use leptoskit_db::Connection;
use leptoskit_db::Db;
use leptoskit_db::Id;
use leptoskit_db::Json;
use leptoskit_db::Read;
use leptoskit_db::Sum;
use sha2::Digest;
use sha2::Sha256;

use crate::elevation::XyzTile;
use crate::elevation::xyz_tiles_for_bbox;
use crate::gibs::GIBS_BASE_URL;
use crate::gibs::find_gibs_layer;
use crate::gibs::gibs_date_for_layer;
use crate::gibs::gibs_storage_layer;
use crate::gibs::gibs_tile_bbox;
use crate::gibs::gibs_upstream_url;
use crate::gibs::parse_gibs_date;
use crate::gibs::validate_gibs_address;
use crate::http_client::PoliteHttpClient;
use crate::osm::DEFAULT_OVERPASS_URL;
use crate::osm::HistoryStep;
use crate::osm::OSM_ATTIC_EARLIEST_ISO;
use crate::osm::OsmDiffAction;
use crate::osm::ParsedOsmFeature;
use crate::osm::build_adiff_query;
use crate::osm::build_baseline_query;
use crate::osm::encode_overpass_form;
use crate::osm::parse_overpass_adiff_xml;
use crate::osm::parse_overpass_json;
use crate::osm::plan_history_steps;
use crate::schema::AtlasCoverage;
use crate::schema::AtlasFeature;
use crate::schema::AtlasSource;
use crate::schema::AtlasTile;
use crate::schema::NewAtlasCoverage;
use crate::schema::NewAtlasFeature;
use crate::schema::NewAtlasSource;
use crate::schema::NewAtlasTile;
use crate::terrain::COPERNICUS_GLO30_BASE_URL;
use crate::terrain::COPERNICUS_GLO30_RELEASE_ISO;
use crate::terrain::COPERNICUS_TERRAIN_LAYER;
use crate::terrain::COPERNICUS_TERRAIN_TIME_KEY;
use crate::terrain::DemCell;
use crate::terrain::GeoTiffGrid;
use crate::terrain::build_terrain_tile_png;
use crate::types::BBox;
use crate::types::SourceRecord;
use crate::types::ValidityMeaning;

/// Source slug for OpenStreetMap history collected via Overpass attic queries.
pub const SOURCE_OSM_OVERPASS: &str = "osm-overpass-attic";

/// Source slug for Copernicus GLO-30 DEM terrain elevation tiles.
pub const SOURCE_COPERNICUS_GLO30: &str = "copernicus-glo-30";

/// Source slug for NASA GIBS satellite imagery tiles.
pub const SOURCE_NASA_GIBS: &str = "nasa-gibs";

const GIBS_TILE_BYTES: usize = 1024 * 1024;
const GIBS_MAX_CONCURRENT: i64 = 16;
/// Rows deleted per statement while the cache is being brought back inside its budget.
const GIBS_EVICT_BATCH: u64 = 64;
pub(crate) const GIBS_CACHE_FULL: &str = "GIBS tile cache is full";

/// Caps on the pull-through NASA GIBS tile cache.
///
/// The cache is bounded in bytes and rows; the oldest rows are evicted to make room, so a full
/// cache slows the next miss down instead of refusing it forever.
#[derive(Clone, Copy, Debug)]
pub struct GibsCacheBudget {
	/// Most bytes the cache may hold.
	pub bytes: i64,
	/// Most tiles the cache may hold.
	pub tiles: u64,
}

impl Default for GibsCacheBudget {
	fn default() -> Self {
		Self {
			bytes: 512 * 1024 * 1024,
			tiles: 16_384,
		}
	}
}

/// Default coverage layer name for OpenStreetMap historical vector features.
pub const LAYER_OSM_HISTORY: &str = "osm_history";

/// Runtime dependencies used by ingestion jobs, HTTP handlers, and CLI tools.
#[derive(Clone)]
pub struct AtlasRuntime {
	/// Shared polite, disk-cached HTTP client.
	pub http: PoliteHttpClient,
	/// Overpass API interpreter URL.
	pub overpass_url: String,
	/// Copernicus GLO-30 S3 base URL.
	pub copernicus_base_url: String,
	/// NASA GIBS WMTS EPSG:4326 base URL.
	pub gibs_base_url: String,
	/// Caps on the pull-through NASA GIBS tile cache.
	pub gibs_cache: GibsCacheBudget,
}

impl AtlasRuntime {
	/// Creates a runtime pointing at the public upstream endpoints with the default disk cache.
	///
	/// # Errors
	///
	/// Returns an error if the HTTP client or cache directory cannot be initialized.
	pub fn new_default() -> Result<Self, String> {
		Self::with_cache_dir(crate::http_client::default_cache_dir().map_err(|e| e.to_string())?)
	}

	/// Uses the usual endpoints and rate limits with an explicit writable cache.
	///
	/// # Errors
	///
	/// Returns an error if the HTTP client cannot be initialized.
	pub fn with_cache_dir(cache_dir: std::path::PathBuf) -> Result<Self, String> {
		let http = PoliteHttpClient::with_cache_dir(cache_dir).map_err(|e| e.to_string())?;
		Ok(Self {
			http,
			overpass_url: std::env::var("PLUMB_ATLAS_OVERPASS_URL")
				.unwrap_or_else(|_| DEFAULT_OVERPASS_URL.to_owned()),
			copernicus_base_url: std::env::var("PLUMB_ATLAS_COPERNICUS_URL")
				.unwrap_or_else(|_| COPERNICUS_GLO30_BASE_URL.to_owned()),
			gibs_base_url: std::env::var("PLUMB_ATLAS_GIBS_URL")
				.unwrap_or_else(|_| GIBS_BASE_URL.to_owned()),
			gibs_cache: GibsCacheBudget::default(),
		})
	}
}

static TEST_RUNTIMES: OnceLock<Mutex<HashMap<String, AtlasRuntime>>> = OnceLock::new();

/// Registers an in-process [`AtlasRuntime`] under a key for background-job tests.
pub fn register_runtime(key: impl Into<String>, runtime: AtlasRuntime) {
	let map = TEST_RUNTIMES.get_or_init(|| Mutex::new(HashMap::new()));
	map.lock()
		.unwrap_or_else(std::sync::PoisonError::into_inner)
		.insert(key.into(), runtime);
}

/// Looks up a previously registered test runtime by key.
pub fn lookup_runtime(key: &str) -> Option<AtlasRuntime> {
	let map = TEST_RUNTIMES.get_or_init(|| Mutex::new(HashMap::new()));
	map.lock()
		.unwrap_or_else(std::sync::PoisonError::into_inner)
		.get(key)
		.cloned()
}

/// Built-in open-data source definitions registered automatically on first use.
pub fn builtin_sources() -> Vec<SourceRecord> {
	let mut sources = vec![
		SourceRecord {
			slug: SOURCE_OSM_OVERPASS.to_owned(),
			name: "OpenStreetMap (Overpass Attic History)".to_owned(),
			publisher: "OpenStreetMap contributors / FOSSGIS Overpass API".to_owned(),
			licence: "ODbL-1.0".to_owned(),
			attribution_text: "© OpenStreetMap contributors (ODbL 1.0)".to_owned(),
			terms_summary: "Open Database License 1.0: attribution required; derivative databases publicly used must be shared alike under ODbL, and OSM data stays separable by source.".to_owned(),
			url: "https://www.openstreetmap.org/copyright".to_owned(),
			kind: "vector".to_owned(),
		},
		SourceRecord {
			slug: SOURCE_COPERNICUS_GLO30.to_owned(),
			name: "Copernicus DEM GLO-30 (30 m)".to_owned(),
			publisher: "European Space Agency / Airbus / AWS Registry of Open Data".to_owned(),
			licence: "Copernicus DEM Licence".to_owned(),
			attribution_text: "© DLR e.V. 2010–2014 and © Airbus Defence and Space GmbH 2014–2018 provided under COPERNICUS by the European Union and ESA; all rights reserved.".to_owned(),
			terms_summary: "Free, full, and open access worldwide including commercial use with required Copernicus/DLR/Airbus attribution; provided as-is without warranty.".to_owned(),
			url: "https://spacedata.copernicus.eu/collections/copernicus-digital-elevation-model".to_owned(),
			kind: "terrain".to_owned(),
		},
		SourceRecord {
			slug: SOURCE_NASA_GIBS.to_owned(),
			name: "NASA Global Imagery Browse Services (GIBS)".to_owned(),
			publisher: "NASA EOSDIS / Earthdata".to_owned(),
			licence: "NASA EOSDIS Open Data".to_owned(),
			attribution_text: "Imagery provided by NASA Global Imagery Browse Services (GIBS), NASA EOSDIS.".to_owned(),
			terms_summary: "Open public-domain Earth observation imagery for non-commercial and commercial use with credit to NASA GIBS/EOSDIS and no implied NASA endorsement.".to_owned(),
			url: "https://www.earthdata.nasa.gov/data/tools/gibs".to_owned(),
			kind: "imagery".to_owned(),
		},
	];
	sources.extend(crate::ground::source_records());
	sources.extend(crate::context_ingest::context_builtin_sources());
	sources
}

/// Inserts or updates a source record in `atlas_sources`.
///
/// # Errors
///
/// Returns an error if the database write fails.
pub async fn upsert_source(
	conn: &impl Connection,
	record: &SourceRecord,
) -> Result<AtlasSource, String> {
	NewAtlasSource {
		slug: record.slug.clone(),
		name: record.name.clone(),
		publisher: record.publisher.clone(),
		licence: record.licence.clone(),
		attribution_text: record.attribution_text.clone(),
		terms_summary: record.terms_summary.clone(),
		url: record.url.clone(),
		kind: record.kind.clone(),
	}
	.upsert(conn, |source| source.slug)
	.await
	.map_err(|error| format!("failed to upsert source `{}`: {error}", record.slug))
}

/// Ensures all built-in open-data sources exist in `atlas_sources`.
///
/// # Errors
///
/// Returns an error if any source upsert fails.
pub async fn seed_builtin_sources(conn: &impl Connection) -> Result<(), String> {
	for source in builtin_sources() {
		upsert_source(conn, &source).await?;
	}

	Ok(())
}

/// Ensures a built-in source is registered and returns its row.
///
/// # Errors
///
/// Returns an error if `slug` is unknown or the database write fails.
pub async fn ensure_builtin_source(
	conn: &impl Connection,
	slug: &str,
) -> Result<AtlasSource, String> {
	if let Some(existing) = AtlasSource::query()
		.filter(|s| s.slug.eq(slug))
		.first(conn)
		.await
		.map_err(|e| format!("failed to look up source `{slug}`: {e}"))?
	{
		return Ok(existing);
	}

	let record = builtin_sources()
		.into_iter()
		.find(|s| s.slug == slug)
		.ok_or_else(|| format!("unknown built-in source `{slug}`"))?;

	upsert_source(conn, &record).await
}

/// Converts a database [`AtlasSource`] row to a public [`SourceRecord`].
pub fn source_to_record(row: AtlasSource) -> SourceRecord {
	SourceRecord {
		slug: row.slug,
		name: row.name,
		publisher: row.publisher,
		licence: row.licence,
		attribution_text: row.attribution_text,
		terms_summary: row.terms_summary,
		url: row.url,
		kind: row.kind,
	}
}

/// Summary returned after an OpenStreetMap history ingest finishes.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct OsmIngestSummary {
	/// Number of feature versions written or updated.
	pub versions_written: u64,
	/// Number of deletions recorded (closing earlier validity intervals).
	pub deletions_recorded: u64,
	/// Number of Overpass steps executed (baseline + adiff windows).
	pub steps_executed: usize,
	/// Earliest feature timestamp observed in this ingest, if any.
	pub earliest_feature_at: Option<DateTime<Utc>>,
}

fn osm_request(bbox: BBox, step: &HistoryStep) -> String {
	let query = match *step {
		HistoryStep::Baseline { at } => build_baseline_query(bbox, at, 120),
		HistoryStep::Adiff { from, to } => build_adiff_query(bbox, from, to, 120),
	};
	encode_overpass_form(&query)
}

pub(crate) async fn fetch_osm_step(
	runtime: &AtlasRuntime,
	bbox: BBox,
	step: &HistoryStep,
) -> Result<(), String> {
	runtime
		.http
		.post_form_cached(&runtime.overpass_url, &osm_request(bbox, step))
		.await
		.map_err(|error| format!("Overpass request failed: {error}"))?;
	Ok(())
}

async fn apply_osm_step(
	conn: &impl Connection,
	runtime: &AtlasRuntime,
	source: &AtlasSource,
	bbox: BBox,
	step: &HistoryStep,
) -> Result<(u64, u64, Option<DateTime<Utc>>), String> {
	let response = runtime
		.http
		.cached_form(&runtime.overpass_url, &osm_request(bbox, step))
		.await
		.map_err(|error| format!("Overpass cached response failed: {error}"))?;
	match *step {
		HistoryStep::Baseline { at } => {
			store_osm_baseline(conn, source.id, &source.slug, &response.body, at).await
		}
		HistoryStep::Adiff { to, .. } => {
			store_osm_adiff(conn, source.id, &source.slug, &response.body, to).await
		}
	}
}

async fn store_osm_baseline(
	tx: &impl Connection,
	source_id: Id<AtlasSource>,
	source_slug: &str,
	body: &[u8],
	at: DateTime<Utc>,
) -> Result<(u64, u64, Option<DateTime<Utc>>), String> {
	let parsed = parse_overpass_json(body, at)?;
	let earliest = parsed.iter().map(|f| f.timestamp).min();
	for feature in &parsed {
		upsert_osm_version(tx, source_id, source_slug, feature, feature.timestamp, None)
			.await
			.map_err(|error| format!("failed to store OSM baseline: {error}"))?;
	}

	Ok((parsed.len() as u64, 0, earliest))
}

async fn store_osm_adiff(
	tx: &impl Connection,
	source_id: Id<AtlasSource>,
	source_slug: &str,
	body: &[u8],
	to: DateTime<Utc>,
) -> Result<(u64, u64, Option<DateTime<Utc>>), String> {
	let xml_text = std::str::from_utf8(body)
		.map_err(|error| format!("Overpass adiff XML was not UTF-8: {error}"))?;
	let actions = parse_overpass_adiff_xml(xml_text, to)?;

	let written = async {
		let mut written = 0_u64;
		let mut deletions = 0_u64;
		let mut earliest: Option<DateTime<Utc>> = None;
		let mut note_ts = |ts: DateTime<Utc>| {
			earliest = Some(earliest.map_or(ts, |prev| prev.min(ts)));
		};

		for action in &actions {
			match action {
				OsmDiffAction::Create { new } => {
					note_ts(new.timestamp);
					upsert_osm_version(tx, source_id, source_slug, new, new.timestamp, None)
						.await?;
					written += 1;
				}
				OsmDiffAction::Modify {
					old,
					new,
					source_feature_id,
					effective_at,
				} => {
					if let Some(old_feat) = old {
						note_ts(old_feat.timestamp);
						upsert_osm_version(
							tx,
							source_id,
							source_slug,
							old_feat,
							old_feat.timestamp,
							Some(*effective_at),
						)
						.await?;
						written += 1;
					}

					close_prior_versions(tx, source_slug, source_feature_id, *effective_at).await?;

					if let Some(new_feat) = new {
						note_ts(*effective_at);
						upsert_osm_version(
							tx,
							source_id,
							source_slug,
							new_feat,
							*effective_at,
							None,
						)
						.await?;
						written += 1;
					} else {
						deletions += 1;
					}
				}
				OsmDiffAction::Delete {
					old,
					source_feature_id,
					deleted_at,
				} => {
					if let Some(old_feat) = old {
						note_ts(old_feat.timestamp);
						upsert_osm_version(
							tx,
							source_id,
							source_slug,
							old_feat,
							old_feat.timestamp,
							Some(*deleted_at),
						)
						.await?;
						written += 1;
					}

					close_prior_versions(tx, source_slug, source_feature_id, *deleted_at).await?;
					deletions += 1;
				}
			}
		}

		Ok::<(u64, u64, Option<DateTime<Utc>>), leptoskit_db::DbError>((
			written, deletions, earliest,
		))
	};
	written
		.await
		.map_err(|error| format!("failed to store OSM adiff: {error}"))
}

/// Runs a complete OpenStreetMap history ingest directly (used by CLI and tests),
/// recording the result in the coverage ledger.
///
/// # Errors
///
/// Returns an error if validation, network fetch, parsing, or storage fails.
pub async fn ingest_osm_history(
	db: &Db,
	runtime: &AtlasRuntime,
	bbox: BBox,
	from: DateTime<Utc>,
	to: DateTime<Utc>,
	window_days: i64,
) -> Result<OsmIngestSummary, String> {
	let steps = plan_history_steps(from, to, window_days);
	for step in &steps {
		fetch_osm_step(runtime, bbox, step).await?;
	}
	publish_osm_history(db, runtime, bbox, from, to, &steps).await
}

async fn publish_osm_history(
	db: &Db,
	runtime: &AtlasRuntime,
	bbox: BBox,
	from: DateTime<Utc>,
	to: DateTime<Utc>,
	steps: &[HistoryStep],
) -> Result<OsmIngestSummary, String> {
	let source = ensure_builtin_source(db, SOURCE_OSM_OVERPASS).await?;
	// Publish features and the corresponding survey revision together.
	let tx = db.begin().await.map_err(|error| error.to_string())?;
	let mut total_written = 0_u64;
	let mut total_deletions = 0_u64;
	let mut earliest: Option<DateTime<Utc>> = None;

	for step in steps {
		let (written, deletions, step_earliest) =
			apply_osm_step(&tx, runtime, &source, bbox, step).await?;
		total_written += written;
		total_deletions += deletions;

		if let Some(ts) = step_earliest {
			earliest = Some(earliest.map_or(ts, |prev| prev.min(ts)));
		}
	}

	record_coverage(
		&tx,
		&source,
		LAYER_OSM_HISTORY,
		bbox,
		Some(from),
		Some(to),
		earliest.or_else(|| {
			DateTime::parse_from_rfc3339(OSM_ATTIC_EARLIEST_ISO)
				.ok()
				.map(|dt| dt.with_timezone(&Utc))
		}),
		"complete",
		total_written as i64,
		Some(format!(
			"Overpass attic baseline + {} adiff window(s); record-edit validity intervals; nothing before {} in this extract.",
			steps.len().saturating_sub(1),
			from.format("%Y-%m-%d"),
		)),
	)
	.await?;

	tx.commit().await.map_err(|error| error.to_string())?;
	Ok(OsmIngestSummary {
		versions_written: total_written,
		deletions_recorded: total_deletions,
		steps_executed: steps.len(),
		earliest_feature_at: earliest,
	})
}

/// Builds the deterministic `version_key` used for idempotent feature upserts.
pub fn feature_version_key(
	source_slug: &str,
	source_feature_id: &str,
	source_version: i64,
	valid_from: DateTime<Utc>,
) -> String {
	format!(
		"{source_slug}|{source_feature_id}|v{source_version}|{}",
		valid_from.to_rfc3339()
	)
}

async fn upsert_osm_version(
	tx: &impl Connection,
	source_id: Id<AtlasSource>,
	source_slug: &str,
	feature: &ParsedOsmFeature,
	valid_from: DateTime<Utc>,
	valid_to: Option<DateTime<Utc>>,
) -> leptoskit_db::Result<()> {
	let version_key = feature_version_key(
		source_slug,
		&feature.source_feature_id,
		feature.source_version,
		valid_from,
	);

	// Preserve an already-tighter `valid_to` when re-ingesting idempotently.
	let existing = AtlasFeature::query()
		.filter(|row| row.version_key.eq(version_key.clone()))
		.first(tx)
		.await?;

	let merged_valid_to = match (existing.and_then(|row| row.valid_to), valid_to) {
		(Some(a), Some(b)) => Some(a.min(b)),
		(Some(a), None) => Some(a),
		(None, Some(b)) => Some(b),
		(None, None) => None,
	};

	NewAtlasFeature {
		version_key,
		source_id,
		source_slug: source_slug.to_owned(),
		source_feature_id: feature.source_feature_id.clone(),
		source_version: feature.source_version,
		kind: feature.kind.as_str().to_owned(),
		subtype: feature.subtype.clone(),
		name: feature.name.clone(),
		height_m: feature.height_m,
		levels: feature.levels,
		geometry: feature.geometry.clone(),
		properties: Json(feature.properties.clone()),
		raw_tags: Json(feature.raw_tags.clone()),
		valid_from,
		valid_to: merged_valid_to,
		interval_meaning: ValidityMeaning::RecordEdit.as_str().to_owned(),
	}
	.upsert(tx, |row| row.version_key)
	.await?;

	Ok(())
}

/// Closes any open (or later-ending) version of `source_feature_id` whose
/// `valid_from < end_at` so intervals never overlap at or after `end_at`.
async fn close_prior_versions(
	tx: &impl Connection,
	source_slug: &str,
	source_feature_id: &str,
	end_at: DateTime<Utc>,
) -> leptoskit_db::Result<()> {
	let open_prior = AtlasFeature::query()
		.filter(|row| {
			row.source_slug.eq(source_slug)
				& row.source_feature_id.eq(source_feature_id)
				& row.valid_from.lt(end_at)
				& (row.valid_to.is_null() | row.valid_to.gt(end_at))
		})
		.all(tx)
		.await?;

	for mut row in open_prior {
		row.valid_to = Some(end_at);
		row.save(tx).await?;
	}

	Ok(())
}

/// Summary returned after a Copernicus GLO-30 terrain ingest finishes.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TerrainIngestSummary {
	/// Number of XYZ Terrarium PNG tiles generated and stored.
	pub tiles_written: u64,
	/// Zoom level generated.
	pub zoom: u8,
}

/// Fetches Copernicus GLO-30 DEM `GeoTIFFs` covering `bbox`, cuts XYZ Terrarium PNG
/// tiles at `zoom`, stores them idempotently in `atlas_tiles`, and updates coverage.
///
/// # Errors
///
/// Returns an error if tile fetching, `GeoTIFF` decoding, PNG encoding, or DB writes fail.
pub async fn ingest_terrain_area(
	db: &Db,
	runtime: &AtlasRuntime,
	bbox: BBox,
	zoom: u8,
) -> Result<TerrainIngestSummary, String> {
	let source = ensure_builtin_source(db, SOURCE_COPERNICUS_GLO30).await?;
	let tiles = xyz_tiles_for_bbox(bbox, zoom);
	let mut loaded_cells: HashMap<DemCell, GeoTiffGrid> = HashMap::new();
	let acquired_at = DateTime::parse_from_rfc3339(COPERNICUS_GLO30_RELEASE_ISO)
		.map_or_else(|_| Utc::now(), |dt| dt.with_timezone(&Utc));

	let mut written = 0_u64;

	for tile in &tiles {
		let png = build_terrain_tile_png(
			&runtime.http,
			&runtime.copernicus_base_url,
			*tile,
			&mut loaded_cells,
		)
		.await?;
		store_tile(
			db,
			source.id,
			&source.slug,
			StoreTileParams {
				layer: COPERNICUS_TERRAIN_LAYER.to_owned(),
				time_key: COPERNICUS_TERRAIN_TIME_KEY.to_owned(),
				z: i32::from(tile.z),
				x: tile.x as i32,
				y: tile.y as i32,
				format: "png".to_owned(),
				content_type: "image/png".to_owned(),
				acquired_at,
				actual_layer: None,
				actual_time: None,
				data: png,
			},
		)
		.await?;
		written += 1;
	}

	record_coverage(
		db,
		&source,
		COPERNICUS_TERRAIN_LAYER,
		bbox,
		None,
		None,
		Some(acquired_at),
		"complete",
		written as i64,
		Some(format!(
			"Copernicus GLO-30 30m DEM cut into {written} Web Mercator XYZ Terrarium PNG tile(s) at z={zoom}.",
		)),
	)
	.await?;

	Ok(TerrainIngestSummary {
		tiles_written: written,
		zoom,
	})
}

/// Builds a single terrain tile (used by checkpointed terrain background jobs).
///
/// # Errors
///
/// Returns an error if fetching, decoding, or storing fails.
pub async fn ingest_single_terrain_tile<S: std::hash::BuildHasher>(
	db: &Db,
	runtime: &AtlasRuntime,
	source_id: Id<AtlasSource>,
	source_slug: &str,
	tile: XyzTile,
	loaded_cells: &mut HashMap<DemCell, GeoTiffGrid, S>,
) -> Result<(), String> {
	let acquired_at = DateTime::parse_from_rfc3339(COPERNICUS_GLO30_RELEASE_ISO)
		.map_or_else(|_| Utc::now(), |dt| dt.with_timezone(&Utc));
	let png = build_terrain_tile_png(
		&runtime.http,
		&runtime.copernicus_base_url,
		tile,
		loaded_cells,
	)
	.await?;
	store_tile(
		db,
		source_id,
		source_slug,
		StoreTileParams {
			layer: COPERNICUS_TERRAIN_LAYER.to_owned(),
			time_key: COPERNICUS_TERRAIN_TIME_KEY.to_owned(),
			z: i32::from(tile.z),
			x: tile.x as i32,
			y: tile.y as i32,
			format: "png".to_owned(),
			content_type: "image/png".to_owned(),
			acquired_at,
			actual_layer: None,
			actual_time: None,
			data: png,
		},
	)
	.await?;
	Ok(())
}

/// Parameters for storing a tile in `atlas_tiles`.
#[derive(Clone, Debug)]
pub struct StoreTileParams {
	/// Layer slug.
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
	/// Upstream acquisition or release timestamp.
	pub acquired_at: DateTime<Utc>,
	/// Upstream `layer-identifier-actual`, when present.
	pub actual_layer: Option<String>,
	/// Upstream `layer-time-actual`, when present.
	pub actual_time: Option<String>,
	/// Raw tile image bytes.
	pub data: Vec<u8>,
}

/// Deterministic uniqueness key for a stored tile.
pub fn tile_key(layer: &str, time_key: &str, z: i32, x: i32, y: i32) -> String {
	format!("{layer}|{time_key}|{z}|{x}|{y}")
}

/// Stores or replaces a tile idempotently in `atlas_tiles`.
///
/// # Errors
///
/// Returns an error if the database write fails.
pub async fn store_tile(
	conn: &impl Connection,
	source_id: Id<AtlasSource>,
	source_slug: &str,
	params: StoreTileParams,
) -> Result<AtlasTile, String> {
	let etag = hex::encode(Sha256::digest(&params.data));
	let byte_len = params.data.len() as i64;
	let key = tile_key(
		&params.layer,
		&params.time_key,
		params.z,
		params.x,
		params.y,
	);

	NewAtlasTile {
		tile_key: key,
		layer: params.layer,
		time_key: params.time_key,
		z: params.z,
		x: params.x,
		y: params.y,
		format: params.format,
		content_type: params.content_type,
		source_id,
		source_slug: source_slug.to_owned(),
		acquired_at: params.acquired_at,
		fetched_at: Utc::now(),
		actual_layer: params.actual_layer,
		actual_time: params.actual_time,
		etag,
		byte_len,
		data: params.data,
	}
	.upsert(conn, |tile| tile.tile_key)
	.await
	.map_err(|error| format!("failed to store tile: {error}"))
}

/// Result of a pull-through NASA GIBS tile request.
#[derive(Debug)]
pub struct GibsFetchOutcome {
	/// Stored tile row containing bytes, `ETag`, and metadata.
	pub tile: AtlasTile,
	/// `true` if served directly from `atlas_tiles` with zero network requests.
	pub cache_hit: bool,
}

/// Returns a NASA GIBS tile from `atlas_tiles`, fetching from NASA GIBS and
/// persisting it on the first request.
///
/// # Errors
///
/// Returns an error if the layer/date/address is invalid or the upstream fetch fails.
pub async fn fetch_or_get_gibs_tile(
	db: &Db,
	runtime: &AtlasRuntime,
	layer_id: &str,
	date: &str,
	z: u8,
	row: u32,
	col: u32,
) -> Result<GibsFetchOutcome, String> {
	let spec = find_gibs_layer(layer_id)
		.ok_or_else(|| format!("unsupported NASA GIBS layer `{layer_id}`"))?;
	let parsed_date = gibs_date_for_layer(spec, date)?;
	validate_gibs_address(z, row, col)?;

	let canonical_date = parsed_date.format("%Y-%m-%d").to_string();
	let storage_layer = gibs_storage_layer(spec.id);
	let key = tile_key(
		&storage_layer,
		&canonical_date,
		i32::from(z),
		col as i32,
		row as i32,
	);

	let now = Utc::now();
	let mature = (now.date_naive() - parsed_date).num_days() >= 2;
	let existing = AtlasTile::query()
		.filter(|tile| tile.tile_key.eq(key) & tile.byte_len.lte(GIBS_TILE_BYTES as i64))
		.first(db)
		.await
		.map_err(|e| format!("failed to query tile cache: {e}"))?;
	let matching_date = |actual: Option<&str>| {
		actual.and_then(|time| time.get(..10)) == Some(canonical_date.as_str())
	};
	let stored = existing.is_some();
	if let Some(tile) = existing
		&& ((mature
			&& matching_date(tile.actual_time.as_deref())
			&& (tile.fetched_at.date_naive() - parsed_date).num_days() >= 2)
			|| (now - tile.fetched_at).num_seconds() < 300)
	{
		return Ok(GibsFetchOutcome {
			tile,
			cache_hit: true,
		});
	}

	let reserve = check_gibs_cache_budget(db.clone(), runtime.gibs_cache, stored);
	crate::tiles::run_tile_transaction(reserve).await?;

	let url = gibs_upstream_url(&runtime.gibs_base_url, spec, &canonical_date, z, row, col);
	let response = runtime
		.http
		.get_tile(&url, GIBS_TILE_BYTES, |response| {
			mature
				&& matching_date(response.header("layer-time-actual"))
				&& (response.fetched_at.date_naive() - parsed_date).num_days() >= 2
		})
		.await
		.map_err(|error| format!("NASA GIBS upstream request failed: {error}"))?;
	let magic: &[u8] = if spec.format == "png" {
		b"\x89PNG\r\n\x1a\n"
	} else {
		&[0xff, 0xd8, 0xff]
	};
	if !response.body.starts_with(magic) {
		return Err("NASA GIBS returned an unexpected tile format".to_owned());
	}

	let actual_layer = response
		.header("layer-identifier-actual")
		.filter(|value| value.len() <= 200)
		.map(str::to_owned);
	let actual_time = response
		.header("layer-time-actual")
		.filter(|value| value.len() <= 64)
		.map(str::to_owned);
	let content_type = spec.content_type.to_owned();

	let acquired_at = actual_time
		.as_deref()
		.and_then(|ts| DateTime::parse_from_rfc3339(ts).ok())
		.map(|dt| dt.with_timezone(&Utc))
		.or_else(|| parsed_date.and_hms_opt(0, 0, 0).map(|dt| dt.and_utc()))
		.unwrap_or_else(Utc::now);

	let source = ensure_builtin_source(db, SOURCE_NASA_GIBS).await?;
	let tile = store_tile(
		db,
		source.id,
		&source.slug,
		StoreTileParams {
			layer: storage_layer,
			time_key: canonical_date,
			z: i32::from(z),
			x: col as i32,
			y: row as i32,
			format: spec.format.to_owned(),
			content_type,
			acquired_at,
			actual_layer,
			actual_time,
			data: response.body,
		},
	)
	.await?;

	if !stored {
		record_gibs_coverage(db, &source, spec, z, row, col, acquired_at).await?;
	}
	Ok(GibsFetchOutcome {
		tile,
		cache_hit: false,
	})
}

/// The fields eviction needs about one cached tile, without its image bytes.
#[derive(leptoskit_db::Shape)]
#[db(from = AtlasTile)]
struct EvictionCandidate {
	id: Id<AtlasTile>,
	byte_len: i64,
}

/// Keeps the pull-through GIBS cache inside `budget`, evicting its oldest tiles first.
///
/// The reserve covers the tiles the handler's work slots may be fetching at the same moment, so
/// a burst of misses cannot push the cache past its cap. A full cache is only refused when
/// nothing is left to evict, which means the budget is smaller than that reserve.
async fn check_gibs_cache_budget(
	db: Db,
	budget: GibsCacheBudget,
	stored: bool,
) -> Result<(), String> {
	let bytes_limit = budget
		.bytes
		.saturating_sub(GIBS_MAX_CONCURRENT * GIBS_TILE_BYTES as i64);
	let tiles_limit = budget.tiles.saturating_sub(GIBS_MAX_CONCURRENT as u64);
	let made_room = db
		.transaction(async |tx| {
			loop {
				let bytes = AtlasTile::query()
					.filter(|tile| tile.source_slug.eq(SOURCE_NASA_GIBS.to_owned()))
					.aggregate(|tile| Sum(tile.byte_len), tx)
					.await?
					.unwrap_or_default();
				let count = AtlasTile::query()
					.filter(|tile| tile.source_slug.eq(SOURCE_NASA_GIBS.to_owned()))
					.count(tx)
					.await?;
				// A refresh overwrites its own row, so only a new tile needs a free slot.
				if bytes <= bytes_limit && (stored || count < tiles_limit) {
					return Ok::<bool, leptoskit_db::DbError>(true);
				}
				let oldest: Vec<EvictionCandidate> = AtlasTile::query()
					.filter(|tile| tile.source_slug.eq(SOURCE_NASA_GIBS.to_owned()))
					.order_by(|tile| tile.fetched_at.asc())
					.order_by(|tile| tile.id.asc())
					.limit(GIBS_EVICT_BATCH)
					.shape::<EvictionCandidate>()
					.all(tx)
					.await?;
				if oldest.is_empty() {
					return Ok(false);
				}
				// Evict only as far as the budget needs: a tile slot for a new row, and enough
				// bytes to bring the total back under its cap.
				let tiles_needed = if stored {
					0
				} else {
					count.saturating_sub(tiles_limit) + 1
				};
				let bytes_needed = bytes.saturating_sub(bytes_limit);
				let mut evicting = 0;
				let mut freed_bytes = 0;
				for tile in &oldest {
					if evicting as u64 >= tiles_needed && freed_bytes >= bytes_needed {
						break;
					}
					evicting += 1;
					freed_bytes += tile.byte_len;
				}
				let ids = oldest
					.into_iter()
					.take(evicting)
					.map(|tile| tile.id)
					.collect::<Vec<_>>();
				AtlasTile::query()
					.filter(|tile| tile.id.in_list(ids))
					.delete(tx)
					.await?;
			}
		})
		.await
		.map_err(|error| format!("failed to evict GIBS tiles: {error}"))?;
	if made_room {
		Ok(())
	} else {
		Err(GIBS_CACHE_FULL.to_owned())
	}
}

async fn record_gibs_coverage(
	db: &Db,
	source: &AtlasSource,
	spec: &crate::gibs::GibsLayerSpec,
	z: u8,
	row: u32,
	col: u32,
	acquired_at: DateTime<Utc>,
) -> Result<(), String> {
	let layer = gibs_storage_layer(spec.id);
	let bbox = gibs_tile_bbox(z, row, col);
	let earliest_layer_date = parse_gibs_date(spec.earliest_date)
		.ok()
		.and_then(|d| d.and_hms_opt(0, 0, 0))
		.map(|dt| dt.and_utc());
	let existing = AtlasCoverage::query()
		.filter(|row| row.source_slug.eq(source.slug.clone()) & row.layer.eq(layer.clone()))
		.first(db)
		.await
		.map_err(|error| format!("failed to look up GIBS coverage: {error}"))?;

	let Some(existing) = existing else {
		record_coverage(
			db,
			source,
			&layer,
			bbox,
			Some(acquired_at),
			Some(acquired_at),
			earliest_layer_date,
			"complete",
			1,
			Some(format!(
				"Pull-through cache for the {} layer, one rolling entry rather than a survey; {} publishes data starting {}.",
				spec.id, spec.id, spec.earliest_date
			)),
		)
		.await?;
		return Ok(());
	};

	// Keep one box per layer: grow it to hold every tile served, so the ledger stays bounded
	// while it still names the whole area the cache has been asked for.
	let union = BBox {
		west: existing.west.min(bbox.west),
		south: existing.south.min(bbox.south),
		east: existing.east.max(bbox.east),
		north: existing.north.max(bbox.north),
	};
	let time_start = Some(
		existing
			.time_start
			.map_or(acquired_at, |start| start.min(acquired_at)),
	);
	let time_end = Some(
		existing
			.time_end
			.map_or(acquired_at, |end| end.max(acquired_at)),
	);
	let earliest_data_at = existing
		.earliest_data_at
		.into_iter()
		.chain(earliest_layer_date)
		.min();
	AtlasCoverage::update()
		.filter(|row| row.id.eq(existing.id))
		.set(|row| row.area, union.to_geography_polygon())
		.set(|row| row.west, union.west)
		.set(|row| row.south, union.south)
		.set(|row| row.east, union.east)
		.set(|row| row.north, union.north)
		.set(|row| row.time_start, time_start)
		.set(|row| row.time_end, time_end)
		.set(|row| row.earliest_data_at, earliest_data_at)
		.set(|row| row.collected_at, Utc::now())
		.set(|row| row.items_ingested, existing.items_ingested + 1)
		.set(|row| row.status, "complete".to_owned())
		.run(db)
		.await
		.map_err(|error| format!("failed to update GIBS coverage: {error}"))?;
	Ok(())
}

/// Inserts a new entry in `atlas_coverage`.
///
/// # Errors
///
/// Returns an error if the database insert fails.
#[expect(
	clippy::too_many_arguments,
	reason = "mirrors the coverage ledger row columns directly without a redundant wrapper"
)]
pub async fn record_coverage(
	conn: &impl Connection,
	source: &AtlasSource,
	layer: &str,
	bbox: BBox,
	time_start: Option<DateTime<Utc>>,
	time_end: Option<DateTime<Utc>>,
	earliest_data_at: Option<DateTime<Utc>>,
	status: &str,
	items_ingested: i64,
	notes: Option<String>,
) -> Result<AtlasCoverage, String> {
	NewAtlasCoverage {
		source_id: source.id,
		source_slug: source.slug.clone(),
		layer: layer.to_owned(),
		area: bbox.to_geography_polygon(),
		west: bbox.west,
		south: bbox.south,
		east: bbox.east,
		north: bbox.north,
		time_start,
		time_end,
		earliest_data_at,
		collected_at: Utc::now(),
		status: status.to_owned(),
		items_ingested,
		notes,
	}
	.insert(conn)
	.await
	.map_err(|error| format!("failed to record coverage: {error}"))
}

/// Loads a lookup map of `source_slug -> SourceRecord` for a list of slugs.
///
/// # Errors
///
/// Returns an error if the database query fails.
pub async fn load_sources_by_slugs(
	db: &impl Read,
	slugs: &[String],
) -> Result<BTreeMap<String, SourceRecord>, String> {
	if slugs.is_empty() {
		return Ok(BTreeMap::new());
	}

	let rows = AtlasSource::query()
		.filter(|s| s.slug.in_list(slugs.to_vec()))
		.order_by(|s| s.slug.asc())
		.all(db)
		.await
		.map_err(|e| format!("failed to load sources: {e}"))?;

	Ok(rows
		.into_iter()
		.map(|row| (row.slug.clone(), source_to_record(row)))
		.collect())
}
