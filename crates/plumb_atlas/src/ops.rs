//! Typed `leptoskit_rpc` operations and background jobs for the `atlas` service.
//!
//! Every operation carries `service = "atlas"`, so clients (web, native, or the
//! app's SSR server) receive only the typed argument structs and send calls to
//! `/_leptoskit/services/atlas/...`, while only the service binary compiles the
//! bodies under the `service` feature.

#![expect(
	missing_docs,
	reason = "leptoskit_rpc operation macros generate argument structs without per-field docstrings"
)]
#![cfg_attr(
	feature = "service",
	expect(
		clippy::missing_errors_doc,
		reason = "every RPC operation returns rpc::Error on invalid input or database/network failure"
	)
)]

#[cfg(feature = "service")]
use std::collections::BTreeSet;
#[cfg(feature = "service")]
use std::collections::HashMap;
#[cfg(feature = "service")]
use std::str::FromStr;

use chrono::DateTime;
use chrono::Utc;
use leptoskit_rpc as rpc;

#[cfg(feature = "service")]
use crate::elevation::xyz_tiles_for_bbox;
#[cfg(feature = "service")]
use crate::ingest::AtlasRuntime;
#[cfg(feature = "service")]
use crate::ingest::LAYER_OSM_HISTORY;
#[cfg(feature = "service")]
use crate::ingest::SOURCE_COPERNICUS_GLO30;
#[cfg(feature = "service")]
use crate::ingest::SOURCE_OSM_OVERPASS;
#[cfg(feature = "service")]
use crate::ingest::ensure_builtin_source;
#[cfg(feature = "service")]
use crate::ingest::ingest_single_terrain_tile;
#[cfg(feature = "service")]
use crate::ingest::load_sources_by_slugs;
#[cfg(feature = "service")]
use crate::ingest::lookup_runtime;
#[cfg(feature = "service")]
use crate::ingest::record_coverage;
#[cfg(feature = "service")]
use crate::ingest::run_osm_step;
#[cfg(feature = "service")]
use crate::ingest::source_to_record;
#[cfg(feature = "service")]
use crate::ingest::upsert_source;
#[cfg(feature = "service")]
use crate::osm::DEFAULT_ADIFF_WINDOW_DAYS;
#[cfg(feature = "service")]
use crate::osm::OSM_ATTIC_EARLIEST_ISO;
#[cfg(feature = "service")]
use crate::osm::plan_history_steps;
#[cfg(feature = "service")]
use crate::schema::AtlasCoverage;
#[cfg(feature = "service")]
use crate::schema::AtlasFeature;
#[cfg(feature = "service")]
use crate::schema::AtlasSource;
#[cfg(feature = "service")]
use crate::schema::AtlasTile;
#[cfg(feature = "service")]
use crate::terrain::COPERNICUS_GLO30_RELEASE_ISO;
#[cfg(feature = "service")]
use crate::terrain::COPERNICUS_TERRAIN_LAYER;
#[cfg(feature = "service")]
use crate::terrain::DemCell;
#[cfg(feature = "service")]
use crate::terrain::GeoTiffGrid;
use crate::types::BBox;
#[cfg(feature = "service")]
use crate::types::CoverageEntry;
use crate::types::CoverageReport;
use crate::types::EnqueuedIngest;
use crate::types::FeatureKind;
use crate::types::FeaturePage;
#[cfg(feature = "service")]
use crate::types::FeatureVersion;
use crate::types::SourceRecord;
use crate::types::TileInfo;
#[cfg(feature = "service")]
use crate::types::ValidityMeaning;

/// Default maximum feature versions returned per page.
pub const DEFAULT_PAGE_LIMIT: u32 = 500;

/// Hard upper bound on feature versions returned in a single page.
pub const MAX_PAGE_LIMIT: u32 = 5_000;

/// Lists every dataset registered in the atlas source catalogue.
#[rpc::query(service = "atlas")]
pub async fn list_sources(cx: &rpc::QueryCx) -> rpc::Result<Vec<SourceRecord>> {
	let rows = AtlasSource::query()
		.order_by(|s| s.slug.asc())
		.all(cx.db())
		.await?;
	Ok(rows.into_iter().map(source_to_record).collect())
}

/// Registers or updates a dataset in the atlas source catalogue.
///
/// Commercial or licensed datasets purchased later are registered through this
/// same mutation so every stored feature or tile carries explicit attribution.
#[rpc::mutation(service = "atlas")]
pub async fn register_source(
	cx: &rpc::MutationCx,
	source: SourceRecord,
) -> rpc::Result<SourceRecord> {
	if !matches!(
		source.kind.as_str(),
		"vector" | "terrain" | "imagery" | "events" | "news"
	) {
		return Err(rpc::Error::invalid(
			"source kind must be one of `vector`, `terrain`, `imagery`, `events`, or `news`",
		));
	}

	let saved = upsert_source(cx.tx(), &source)
		.await
		.map_err(rpc::Error::invalid)?;
	Ok(source_to_record(saved))
}

/// Returns the distinct data sources behind everything stored for `bbox`
/// (features and coverage records), so the app can always display accurate
/// licence attribution.
#[rpc::query(service = "atlas")]
pub async fn attribution_for_area(cx: &rpc::QueryCx, bbox: BBox) -> rpc::Result<Vec<SourceRecord>> {
	validate_bbox(bbox)?;
	let poly = bbox.to_geography_polygon();
	let mut slugs = BTreeSet::new();

	let coverage = AtlasCoverage::query()
		.filter(|row| row.area.intersects(&poly))
		.all(cx.db())
		.await?;

	for row in coverage {
		slugs.insert(row.source_slug);
	}

	let features = AtlasFeature::query()
		.filter(|row| row.geometry.intersects(&poly))
		.limit(MAX_PAGE_LIMIT.into())
		.all(cx.db())
		.await?;

	for row in features {
		slugs.insert(row.source_slug);
	}

	let events = crate::schema::AtlasEvent::query()
		.filter(|row| row.location.intersects(&poly))
		.limit(MAX_PAGE_LIMIT.into())
		.all(cx.db())
		.await?;

	for row in events {
		slugs.insert(row.source_slug);
	}

	let slug_list: Vec<String> = slugs.into_iter().collect();
	let map = load_sources_by_slugs(cx.db(), &slug_list)
		.await
		.map_err(rpc::Error::server)?;
	Ok(map.into_values().collect())
}

/// Answers "what do we have for this place, and for which dates?", including
/// an explicit note about the earliest covered date or lack of coverage.
#[rpc::query(service = "atlas")]
pub async fn coverage_for_area(
	cx: &rpc::QueryCx,
	bbox: BBox,
	layer: Option<String>,
) -> rpc::Result<CoverageReport> {
	validate_bbox(bbox)?;
	let poly = bbox.to_geography_polygon();

	let rows = if let Some(layer_name) = layer {
		AtlasCoverage::query()
			.filter(|row| row.area.intersects(&poly) & row.layer.eq(layer_name.clone()))
			.order_by(|row| row.collected_at.desc())
			.all(cx.db())
			.await?
	} else {
		AtlasCoverage::query()
			.filter(|row| row.area.intersects(&poly))
			.order_by(|row| row.collected_at.desc())
			.all(cx.db())
			.await?
	};

	let entries: Vec<CoverageEntry> = rows
		.into_iter()
		.map(|row| {
			CoverageEntry {
				source_slug: row.source_slug,
				layer: row.layer,
				bbox: BBox {
					west: row.west,
					south: row.south,
					east: row.east,
					north: row.north,
				},
				time_start: row.time_start,
				time_end: row.time_end,
				earliest_data_at: row.earliest_data_at,
				collected_at: row.collected_at,
				status: row.status,
				items_ingested: row.items_ingested,
				notes: row.notes,
			}
		})
		.collect();

	let earliest_covered_at = entries
		.iter()
		.filter_map(|e| e.time_start.or(e.earliest_data_at))
		.min();
	let latest_covered_at = entries
		.iter()
		.filter_map(|e| e.time_end.or(e.earliest_data_at))
		.max();

	let summary = if entries.is_empty() {
		"No atlas data has been collected for this area yet.".to_owned()
	} else if let (Some(start), Some(end)) = (earliest_covered_at, latest_covered_at) {
		format!(
			"{} coverage record(s) found spanning {} to {}; nothing before {} is stored for this area.",
			entries.len(),
			start.format("%Y-%m-%d"),
			end.format("%Y-%m-%d"),
			start.format("%Y-%m-%d"),
		)
	} else {
		format!(
			"{} static (non-temporal) coverage record(s) found for this area.",
			entries.len(),
		)
	};

	Ok(CoverageReport {
		bbox,
		entries,
		earliest_covered_at,
		latest_covered_at,
		summary,
	})
}

/// Returns features intersecting `bbox` whose validity interval `[valid_from, valid_to)`
/// contains `as_of`, bounded and paginated.
#[rpc::query(service = "atlas")]
pub async fn features_as_of(
	cx: &rpc::QueryCx,
	bbox: BBox,
	as_of: DateTime<Utc>,
	#[serde(default)] kinds: Option<Vec<FeatureKind>>,
	#[serde(default)] source: Option<String>,
	#[serde(default)] limit: Option<u32>,
	#[serde(default)] offset: Option<u32>,
) -> rpc::Result<FeaturePage> {
	validate_bbox(bbox)?;
	let limit = limit.unwrap_or(DEFAULT_PAGE_LIMIT).clamp(1, MAX_PAGE_LIMIT);
	let offset = offset.unwrap_or(0);
	let poly = bbox.to_geography_polygon();
	let kind_strings: Option<Vec<String>> = kinds
		.filter(|k| !k.is_empty())
		.map(|list| list.into_iter().map(|k| k.as_str().to_owned()).collect());

	let rows = AtlasFeature::query()
		.filter(|row| {
			let mut expr = row.geometry.intersects(&poly)
				& row.valid_from.lte(as_of)
				& (row.valid_to.is_null() | row.valid_to.gt(as_of));

			if let Some(ref ks) = kind_strings {
				expr = expr & row.kind.in_list(ks.clone());
			}

			if let Some(ref src) = source {
				expr = expr & row.source_slug.eq(src.clone());
			}

			expr
		})
		.order_by(|row| row.source_feature_id.asc())
		.order_by(|row| row.valid_from.asc())
		.limit(u64::from(limit) + 1)
		.offset(u64::from(offset))
		.all(cx.db())
		.await?;

	build_feature_page(cx.db(), rows, limit, offset).await
}

/// Returns every version of features intersecting `bbox` whose validity interval
/// overlaps `[from, to]`, so a client can scrub through time without re-querying.
#[cfg_attr(
	feature = "service",
	expect(
		clippy::too_many_arguments,
		reason = "RPC query arguments map directly to the typed wire schema"
	)
)]
#[rpc::query(service = "atlas")]
pub async fn features_in_range(
	cx: &rpc::QueryCx,
	bbox: BBox,
	from: DateTime<Utc>,
	to: DateTime<Utc>,
	#[serde(default)] kinds: Option<Vec<FeatureKind>>,
	#[serde(default)] source: Option<String>,
	#[serde(default)] limit: Option<u32>,
	#[serde(default)] offset: Option<u32>,
) -> rpc::Result<FeaturePage> {
	validate_bbox(bbox)?;

	if to < from {
		return Err(rpc::Error::invalid(
			"range end `to` must be greater than or equal to `from`",
		));
	}

	let limit = limit.unwrap_or(DEFAULT_PAGE_LIMIT).clamp(1, MAX_PAGE_LIMIT);
	let offset = offset.unwrap_or(0);
	let poly = bbox.to_geography_polygon();
	let kind_strings: Option<Vec<String>> = kinds
		.filter(|k| !k.is_empty())
		.map(|list| list.into_iter().map(|k| k.as_str().to_owned()).collect());

	let rows = AtlasFeature::query()
		.filter(|row| {
			let mut expr = row.geometry.intersects(&poly)
				& row.valid_from.lte(to)
				& (row.valid_to.is_null() | row.valid_to.gt(from));

			if let Some(ref ks) = kind_strings {
				expr = expr & row.kind.in_list(ks.clone());
			}

			if let Some(ref src) = source {
				expr = expr & row.source_slug.eq(src.clone());
			}

			expr
		})
		.order_by(|row| row.source_feature_id.asc())
		.order_by(|row| row.valid_from.asc())
		.limit(u64::from(limit) + 1)
		.offset(u64::from(offset))
		.all(cx.db())
		.await?;

	build_feature_page(cx.db(), rows, limit, offset).await
}

/// Lists stored tile metadata for an optional `layer` and `time_key`.
#[rpc::query(service = "atlas")]
pub async fn list_tiles(
	cx: &rpc::QueryCx,
	#[serde(default)] layer: Option<String>,
	#[serde(default)] time_key: Option<String>,
	#[serde(default)] limit: Option<u32>,
) -> rpc::Result<Vec<TileInfo>> {
	let limit = u64::from(limit.unwrap_or(200).clamp(1, 2_000));

	let rows = match (layer, time_key) {
		(Some(l), Some(t)) => {
			AtlasTile::query()
				.filter(|row| row.layer.eq(l.clone()) & row.time_key.eq(t.clone()))
				.order_by(|row| row.z.asc())
				.order_by(|row| row.x.asc())
				.order_by(|row| row.y.asc())
				.limit(limit)
				.all(cx.db())
				.await?
		}
		(Some(l), None) => {
			AtlasTile::query()
				.filter(|row| row.layer.eq(l.clone()))
				.order_by(|row| row.z.asc())
				.order_by(|row| row.x.asc())
				.order_by(|row| row.y.asc())
				.limit(limit)
				.all(cx.db())
				.await?
		}
		(None, Some(t)) => {
			AtlasTile::query()
				.filter(|row| row.time_key.eq(t.clone()))
				.order_by(|row| row.layer.asc())
				.order_by(|row| row.z.asc())
				.limit(limit)
				.all(cx.db())
				.await?
		}
		(None, None) => {
			AtlasTile::query()
				.order_by(|row| row.layer.asc())
				.order_by(|row| row.z.asc())
				.limit(limit)
				.all(cx.db())
				.await?
		}
	};

	Ok(rows
		.into_iter()
		.map(|tile| {
			TileInfo {
				layer: tile.layer,
				time_key: tile.time_key,
				z: tile.z,
				x: tile.x,
				y: tile.y,
				format: tile.format,
				content_type: tile.content_type,
				source_slug: tile.source_slug,
				acquired_at: tile.acquired_at,
				etag: tile.etag,
				byte_len: tile.byte_len,
			}
		})
		.collect())
}

/// Enqueues a resumable background job to ingest OpenStreetMap history for `bbox`
/// across `[from, to]`.
#[rpc::mutation(service = "atlas")]
pub async fn enqueue_osm_ingest(
	cx: &rpc::MutationCx,
	bbox: BBox,
	from: DateTime<Utc>,
	to: DateTime<Utc>,
	#[serde(default)] window_days: Option<i64>,
	#[serde(default)] runtime_key: Option<String>,
) -> rpc::Result<EnqueuedIngest> {
	validate_bbox(bbox)?;

	if to < from {
		return Err(rpc::Error::invalid("`to` must not precede `from`"));
	}

	let window_days = window_days
		.unwrap_or(DEFAULT_ADIFF_WINDOW_DAYS)
		.clamp(1, 366);
	let job_id = cx
		.enqueue(IngestOsmHistoryJob {
			bbox,
			from,
			to,
			window_days,
			runtime_key,
		})
		.await?;

	Ok(EnqueuedIngest {
		job_id: job_id.to_string(),
		source_slug: "osm-overpass-attic".to_owned(),
		layer: "osm_history".to_owned(),
	})
}

/// Background job that ingests OpenStreetMap history step-by-step with persisted
/// checkpoints so a crash or failure mid-way resumes from the unfinished step.
#[rpc::job(
	service = "atlas",
	queue = "ingest",
	retries = 5,
	backoff = exponential(2s, 2m),
	visible_to = everyone
)]
pub async fn ingest_osm_history_job(
	cx: &rpc::JobCx,
	bbox: BBox,
	from: DateTime<Utc>,
	to: DateTime<Utc>,
	window_days: i64,
	runtime_key: Option<String>,
) -> rpc::Result<u64> {
	let runtime = resolve_job_runtime(cx, runtime_key.as_deref())?;
	let source = ensure_builtin_source(cx.db(), SOURCE_OSM_OVERPASS)
		.await
		.map_err(rpc::Error::server)?;
	let steps = plan_history_steps(from, to, window_days);
	let total = steps.len().max(1);
	let mut total_written = 0_u64;
	let mut earliest: Option<DateTime<Utc>> = None;

	for (idx, step) in steps.iter().enumerate() {
		let name = step.step_name(idx);
		cx.progress(format!("Running {name} ({}/{total})", idx + 1));
		cx.progress_fraction(idx as f64 / total as f64);

		let step_clone = step.clone();
		let source_id = source.id;
		let source_slug = source.slug.clone();
		let runtime_clone = runtime.clone();
		let db = cx.db().clone();

		let (written, _deletions, step_earliest) = cx
			.step(&name, async move || {
				run_osm_step(
					&db,
					&runtime_clone,
					source_id,
					&source_slug,
					bbox,
					&step_clone,
				)
				.await
				.map_err(rpc::Error::retry)
			})
			.await?;

		total_written += written;

		if let Some(ts) = step_earliest {
			earliest = Some(earliest.map_or(ts, |prev| prev.min(ts)));
		}
	}

	cx.step("record_osm_coverage", async || {
		record_coverage(
			cx.db(),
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
				"Completed {} OSM history step(s); record-edit validity intervals; nothing before {} in this extract.",
				steps.len(),
				from.format("%Y-%m-%d"),
			)),
		)
		.await
		.map(|_| ())
		.map_err(rpc::Error::server)
	})
	.await?;

	cx.progress("OSM history ingestion complete");
	cx.progress_fraction(1.0);
	Ok(total_written)
}

/// Enqueues a resumable background job to fetch Copernicus GLO-30 terrain tiles
/// covering `bbox` at zoom level `zoom`.
#[rpc::mutation(service = "atlas")]
pub async fn enqueue_terrain_ingest(
	cx: &rpc::MutationCx,
	bbox: BBox,
	zoom: u8,
	#[serde(default)] runtime_key: Option<String>,
) -> rpc::Result<EnqueuedIngest> {
	validate_bbox(bbox)?;

	if zoom > 14 {
		return Err(rpc::Error::invalid(
			"terrain zoom level must be between 0 and 14",
		));
	}

	let job_id = cx
		.enqueue(IngestTerrainJob {
			bbox,
			zoom,
			runtime_key,
		})
		.await?;

	Ok(EnqueuedIngest {
		job_id: job_id.to_string(),
		source_slug: "copernicus-glo-30".to_owned(),
		layer: "copernicus-glo-30".to_owned(),
	})
}

/// Background job that builds Copernicus GLO-30 Terrarium PNG tiles with
/// per-tile checkpoints for resumability.
#[rpc::job(
	service = "atlas",
	queue = "ingest",
	retries = 5,
	backoff = exponential(2s, 2m),
	visible_to = everyone
)]
pub async fn ingest_terrain_job(
	cx: &rpc::JobCx,
	bbox: BBox,
	zoom: u8,
	runtime_key: Option<String>,
) -> rpc::Result<u64> {
	let runtime = resolve_job_runtime(cx, runtime_key.as_deref())?;
	let source = ensure_builtin_source(cx.db(), SOURCE_COPERNICUS_GLO30)
		.await
		.map_err(rpc::Error::server)?;
	let tiles = xyz_tiles_for_bbox(bbox, zoom);
	let total = tiles.len().max(1);
	let mut loaded_cells: HashMap<DemCell, GeoTiffGrid> = HashMap::new();

	for (idx, tile) in tiles.iter().enumerate() {
		let step_name = format!("terrain_z{}_{}_{}", tile.z, tile.x, tile.y);
		cx.progress(format!("Building {step_name} ({}/{total})", idx + 1));
		cx.progress_fraction(idx as f64 / total as f64);

		let tile_copy = *tile;
		let source_id = source.id;
		let source_slug = source.slug.clone();
		let runtime_clone = runtime.clone();
		let db = cx.db().clone();

		cx.step(&step_name, async || {
			ingest_single_terrain_tile(
				&db,
				&runtime_clone,
				source_id,
				&source_slug,
				tile_copy,
				&mut loaded_cells,
			)
			.await
			.map_err(rpc::Error::retry)
		})
		.await?;
	}

	let acquired_at = DateTime::parse_from_rfc3339(COPERNICUS_GLO30_RELEASE_ISO)
		.ok()
		.map(|dt| dt.with_timezone(&Utc));

	cx.step("record_terrain_coverage", async || {
		record_coverage(
			cx.db(),
			&source,
			COPERNICUS_TERRAIN_LAYER,
			bbox,
			None,
			None,
			acquired_at,
			"complete",
			tiles.len() as i64,
			Some(format!(
				"Built {} Terrarium PNG terrain tile(s) at z={zoom} from Copernicus GLO-30.",
				tiles.len(),
			)),
		)
		.await
		.map(|_| ())
		.map_err(rpc::Error::server)
	})
	.await?;

	cx.progress("Terrain ingestion complete");
	cx.progress_fraction(1.0);
	Ok(tiles.len() as u64)
}

#[cfg(feature = "service")]
fn validate_bbox(bbox: BBox) -> rpc::Result<()> {
	BBox::new(bbox.west, bbox.south, bbox.east, bbox.north)
		.map(|_| ())
		.map_err(rpc::Error::invalid)
}

#[cfg(feature = "service")]
fn resolve_job_runtime(cx: &rpc::JobCx, runtime_key: Option<&str>) -> rpc::Result<AtlasRuntime> {
	if let Some(key) = runtime_key
		&& let Some(rt) = lookup_runtime(key)
	{
		return Ok(rt);
	}

	if let Some(rt) = cx.state::<AtlasRuntime>() {
		return Ok(rt.clone());
	}

	AtlasRuntime::new_default().map_err(rpc::Error::server)
}

#[cfg(feature = "service")]
async fn build_feature_page(
	db: &impl leptoskit_db::Read,
	mut rows: Vec<AtlasFeature>,
	limit: u32,
	offset: u32,
) -> rpc::Result<FeaturePage> {
	let has_more = rows.len() > limit as usize;
	rows.truncate(limit as usize);

	let mut slug_set = BTreeSet::new();
	let mut items = Vec::with_capacity(rows.len());

	for row in rows {
		slug_set.insert(row.source_slug.clone());
		let kind = FeatureKind::from_str(&row.kind).map_err(rpc::Error::server)?;
		let interval_meaning =
			ValidityMeaning::from_str(&row.interval_meaning).map_err(rpc::Error::server)?;

		items.push(FeatureVersion {
			source_slug: row.source_slug,
			source_feature_id: row.source_feature_id,
			source_version: row.source_version,
			kind,
			subtype: row.subtype,
			name: row.name,
			height_m: row.height_m,
			levels: row.levels,
			geometry: row.geometry,
			properties: row.properties.0,
			raw_tags: row.raw_tags.0,
			valid_from: row.valid_from,
			valid_to: row.valid_to,
			interval_meaning,
			interval_meaning_label: interval_meaning.label().to_owned(),
		});
	}

	let slugs: Vec<String> = slug_set.into_iter().collect();
	let source_map = load_sources_by_slugs(db, &slugs)
		.await
		.map_err(rpc::Error::server)?;

	Ok(FeaturePage {
		items,
		limit,
		offset,
		has_more,
		next_offset: has_more.then_some(offset.saturating_add(limit)),
		sources: source_map.into_values().collect(),
	})
}
