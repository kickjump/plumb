//! Deliberate, bounded collection and read-only discovery of dated photographs.

use chrono::DateTime;
use chrono::Utc;
use leptoskit_db::Db;
use leptoskit_db::Json;
use leptoskit_db::Sum;
use sha2::Digest;
use sha2::Sha256;

use crate::ground_wire::GroundCapture;
use crate::ground_wire::GroundImage;
use crate::ground_wire::MAX_CAPTURE_BYTES;
use crate::ground_wire::MAX_CAPTURES;
use crate::http_client::PoliteHttpClient;
use crate::ingest::StoreTileParams;
use crate::ingest::record_coverage;
use crate::ingest::store_tile;
use crate::ingest::upsert_source;
use crate::schema::AtlasCoverage;
use crate::schema::AtlasGroundPhoto;
use crate::schema::AtlasSource;
use crate::schema::AtlasTile;
use crate::schema::NewAtlasGroundPhoto;
use crate::types::BBox;
use crate::types::SourceRecord;

mod provider;
mod range;
mod raster;

pub(crate) const LAYER: &str = "ground-jpeg-v1";
const MAX_DAYS: i64 = 370;
const MAX_NEW_CAPTURES: u8 = 6;
const MAX_RASTER_ATTEMPTS: usize = 6;
const MAX_CATALOGUE_BYTES: usize = 600_000;
const MAX_CATALOGUE_ITEMS: usize = 24;
const STORE_BYTES: i64 = 2 * 1024 * 1024 * 1024;

/// Explicit, operator-only collection parameters.
#[derive(Clone, Debug)]
pub struct GroundCollection {
	/// Dataset slug (see `atlas ingest-ground --help`).
	pub source: String,
	/// Detailed north-up WGS84 cut-out.
	pub detail: BBox,
	/// Optional larger cut-out that covers the detail rectangle.
	pub overview: Option<BBox>,
	/// Search start, inclusive.
	pub from: DateTime<Utc>,
	/// Search end, inclusive.
	pub to: DateTime<Utc>,
	/// Maximum number of distinct acquisitions to retain.
	pub limit: u8,
	/// Maximum catalogue-wide cloud percentage used to shortlist scenes.
	pub max_scene_cloud: u8,
	/// Optional publisher scene ID for reproducible collection.
	pub scene: Option<String>,
}

impl GroundCollection {
	/// Validates the complete collection request.
	///
	/// # Errors
	/// Returns an error for unsupported sources, dates, dimensions, or limits.
	pub fn validate(&self) -> Result<(), String> {
		let source = provider::Source::parse(&self.source)?;
		let to = Utc::now();
		if self.from > self.to
			|| self.from < provider::earliest()
			|| self.to > to
			|| (self.to - self.from).num_seconds() > MAX_DAYS * 86_400
			|| !(1..=MAX_NEW_CAPTURES).contains(&self.limit)
			|| self.max_scene_cloud > 100
		{
			return Err(
				"invalid photo date range, scene ID, cloud limit, or capture count".to_owned(),
			);
		}
		match source {
			provider::Source::Naip => {
				provider::naip_scene(self)?;
			}
			provider::Source::Pdok => {
				provider::pdok_scene(self)?;
			}
			provider::Source::Sentinel2
				if self
					.scene
					.as_deref()
					.is_some_and(|id| !provider::scene_id(id)) =>
			{
				return Err("invalid Sentinel-2 scene ID".to_owned());
			}
			provider::Source::Sentinel2 => {}
		}
		validate_extent(self.detail, 0.5)?;
		if let Some(overview) = self.overview {
			validate_extent(overview, 1.2)?;
			if !contains(overview, self.detail) {
				return Err("photo overview must contain the detail rectangle".to_owned());
			}
		}
		Ok(())
	}
}

fn validate_extent(bbox: BBox, maximum: f64) -> Result<(), String> {
	let bbox = BBox::new(bbox.west, bbox.south, bbox.east, bbox.north)?;
	if bbox.south < -85.0
		|| bbox.north > 85.0
		|| !(0.001..=maximum).contains(&(bbox.east - bbox.west))
		|| !(0.001..=maximum).contains(&(bbox.north - bbox.south))
	{
		return Err("photo cut-out is outside its dimension limits".to_owned());
	}
	Ok(())
}

fn contains(outer: BBox, inner: BBox) -> bool {
	outer.west <= inner.west
		&& outer.south <= inner.south
		&& outer.east >= inner.east
		&& outer.north >= inner.north
}

fn bounds(bbox: BBox) -> [f64; 4] {
	[bbox.west, bbox.south, bbox.east, bbox.north]
}

pub(crate) fn source_records() -> Vec<SourceRecord> {
	provider::Source::ALL
		.into_iter()
		.map(provider::Source::record)
		.collect()
}

/// Collects JPEG cut-outs without storing full upstream scenes. COG sources require GDAL.
///
/// # Errors
/// Returns an error for an invalid request, an upstream failure, or a failed publication.
pub async fn collect_ground(
	db: &Db,
	http: &PoliteHttpClient,
	request: &GroundCollection,
) -> Result<GroundCollectionResult, String> {
	request.validate()?;
	let source = provider::Source::parse(&request.source)?;
	let scenes = provider::search(http, source, request).await?;
	let mut scenes = scenes.into_iter().peekable();
	let mut prepared = Vec::new();
	let mut captures = Vec::new();
	let mut attempted = 0;
	let mut uncovered = false;
	let mut truncated = false;
	while let Some(scene) = scenes.next() {
		let key = collection_key(&scene, request)?;
		if let Some(capture) = existing_capture(db, &scene, request, &key).await? {
			captures.push(capture);
		} else {
			if attempted == MAX_RASTER_ATTEMPTS {
				truncated = true;
				break;
			}
			attempted += 1;
			let acquired_at = scene.acquired;
			let photo = if let provider::Raster::Pdok { year, through } = scene.raster {
				match raster::prepare_pdok(http, &scene, request, year).await? {
					raster::PdokPreparation::Photo(photo) => Some(*photo),
					raster::PdokPreparation::Uncovered { bounds, fetched_at } => {
						let end = coverage_end(acquired_at, Some(through.timestamp()), fetched_at)?;
						record_uncovered(db, source, &scene.id, bounds, acquired_at, end).await?;
						uncovered = true;
						None
					}
				}
			} else {
				raster::prepare(scene, request.clone()).await?
			};
			let Some((capture, images, fetched_at)) = photo else {
				continue;
			};
			let collected_through = coverage_end(acquired_at, capture.capture_through, fetched_at)?;
			prepared.push(PreparedCapture {
				result_index: captures.len(),
				key,
				acquired_at,
				collected_through,
				capture: capture.clone(),
				images,
			});
			captures.push(capture);
		}
		if captures.len() == usize::from(request.limit) {
			truncated = scenes.peek().is_some();
			break;
		}
	}
	if !prepared.is_empty() {
		publish(db, source, prepared, &mut captures).await?;
	}
	Ok(GroundCollectionResult {
		captures,
		truncated,
		uncovered,
	})
}

/// Outcome of an operator-requested ground collection.
pub struct GroundCollectionResult {
	/// Captures retained, with the publisher's exact scene ID or mosaic version.
	pub captures: Vec<GroundCapture>,
	/// Eligible catalogue records remained after reaching a result or raster limit.
	pub truncated: bool,
	/// The aerial source explicitly returned no picture for the requested cut-out.
	pub uncovered: bool,
}

async fn record_uncovered(
	db: &Db,
	source: provider::Source,
	scene: &str,
	bbox: BBox,
	start: DateTime<Utc>,
	end: DateTime<Utc>,
) -> Result<(), String> {
	let tx = db.begin().await.map_err(|error| error.to_string())?;
	let source = upsert_source(&tx, &source.record()).await?;
	let notes = format!("{scene}: PDOK returned no imagery for this cut-out");
	let previous = AtlasCoverage::query()
		.filter(|row| {
			row.source_id.eq(source.id)
				& row.layer.eq(LAYER)
				& row.west.eq(bbox.west)
				& row.south.eq(bbox.south)
				& row.east.eq(bbox.east)
				& row.north.eq(bbox.north)
				& row.notes.eq(notes.as_str())
		})
		.first(&tx)
		.await
		.map_err(|error| error.to_string())?;
	if previous.is_none() {
		record_coverage(
			&tx,
			&source,
			LAYER,
			bbox,
			Some(start),
			Some(end),
			None,
			"partial",
			0,
			Some(notes),
		)
		.await?;
	}
	tx.commit().await.map_err(|error| error.to_string())
}

fn acquisition(source: provider::Source, id: &str, seconds: i64) -> (String, u32) {
	match source {
		provider::Source::Sentinel2 => {
			provider::sentinel_identity(id).map_or_else(
				|| (id.to_owned(), 0),
				|(platform, tile, version)| (format!("{platform}_{tile}_{seconds}"), version),
			)
		}
		provider::Source::Naip => {
			let mut ids: Vec<_> = id.split(',').collect();
			ids.sort_unstable();
			ids.dedup();
			(ids.join(","), 0)
		}
		provider::Source::Pdok => (id.to_owned(), 0),
	}
}

// Earlier builds used the publisher processing ID as the cache key. Match
// those rows by acquisition and cut-out before requesting new image bytes.
async fn existing_capture(
	db: &Db,
	scene: &provider::Scene,
	request: &GroundCollection,
	key: &str,
) -> Result<Option<GroundCapture>, String> {
	let canonical = AtlasGroundPhoto::query()
		.filter(|row| row.capture_key.eq(key))
		.first(db)
		.await
		.map_err(|error| error.to_string())?;
	if let Some(photo) = canonical {
		return Ok(Some(photo.manifest.0));
	}
	let source = AtlasSource::query()
		.filter(|row| row.slug.eq(request.source.as_str()))
		.first(db)
		.await
		.map_err(|error| error.to_string())?;
	let Some(source) = source else {
		return Ok(None);
	};
	let start = DateTime::from_timestamp(scene.acquired.timestamp(), 0)
		.ok_or("invalid acquisition second")?;
	let end = start + chrono::Duration::seconds(1);
	let footprint = request.detail.to_geography_polygon();
	let candidates = AtlasGroundPhoto::query()
		.filter(|row| {
			row.source_id.eq(source.id)
				& row.captured_at.gte(start)
				& row.captured_at.lt(end)
				& row.footprint.intersects(&footprint)
		})
		.all(db)
		.await
		.map_err(|error| error.to_string())?;
	let (identity, _) = acquisition(scene.source, &scene.id, start.timestamp());
	Ok(candidates
		.into_iter()
		.filter_map(|row| {
			let photo = row.manifest.0;
			let (id, version) = acquisition(scene.source, &photo.scene, photo.captured);
			let detail = bounds(request.detail).map(f64::to_bits);
			let overview = request.overview.map(|bbox| bounds(bbox).map(f64::to_bits));
			(id == identity
				&& photo.detail.bounds.map(f64::to_bits) == detail
				&& photo
					.overview
					.as_ref()
					.map(|image| image.bounds.map(f64::to_bits))
					== overview)
				.then_some((version, photo))
		})
		.max_by_key(|(version, _)| *version)
		.map(|(_, photo)| photo))
}

struct PreparedCapture {
	result_index: usize,
	key: String,
	acquired_at: DateTime<Utc>,
	collected_through: DateTime<Utc>,
	capture: GroundCapture,
	images: raster::PhotoFiles,
}

async fn publish(
	db: &Db,
	source: provider::Source,
	prepared: Vec<PreparedCapture>,
	results: &mut [GroundCapture],
) -> Result<(), String> {
	let tx = db.begin().await.map_err(|error| error.to_string())?;
	let source = upsert_source(&tx, &source.record()).await?;
	let stored = AtlasTile::query()
		.filter(|tile| tile.layer.eq(LAYER.to_owned()))
		.aggregate(|tile| Sum(tile.byte_len), &tx)
		.await
		.map_err(|error| error.to_string())?
		.unwrap_or_default();
	if stored + (prepared.len() * MAX_CAPTURE_BYTES) as i64 > STORE_BYTES {
		return Err("ground photo store is full".to_owned());
	}
	for PreparedCapture {
		result_index,
		key,
		acquired_at,
		collected_through,
		capture,
		images,
	} in prepared
	{
		if let Some(existing) = AtlasGroundPhoto::query()
			.filter(|row| row.capture_key.eq(key.clone()))
			.first(&tx)
			.await
			.map_err(|error| error.to_string())?
		{
			results[result_index] = existing.manifest.0;
			continue;
		}
		let footprint = photo_bbox(capture.footprint())?;
		let label = capture.scene.clone();
		let items = images.len() as i64;
		for (image, data) in images {
			store_tile(
				&tx,
				source.id,
				&source.slug,
				StoreTileParams {
					layer: LAYER.to_owned(),
					time_key: image.digest,
					z: 0,
					x: 0,
					y: 0,
					format: "jpeg".to_owned(),
					content_type: "image/jpeg".to_owned(),
					acquired_at,
					actual_layer: None,
					actual_time: None,
					data,
				},
			)
			.await?;
		}
		NewAtlasGroundPhoto {
			capture_key: key,
			source_id: source.id,
			footprint: footprint.to_geography_polygon(),
			captured_at: acquired_at,
			manifest: Json(capture),
		}
		.upsert(&tx, |row| row.capture_key)
		.await
		.map_err(|error| error.to_string())?;
		record_coverage(
			&tx,
			&source,
			LAYER,
			footprint,
			Some(acquired_at),
			Some(collected_through),
			Some(acquired_at),
			"complete",
			items,
			Some(label),
		)
		.await?;
	}
	tx.commit().await.map_err(|error| error.to_string())
}

fn coverage_end(
	acquired_at: DateTime<Utc>,
	advertised_through: Option<i64>,
	fetched_at: DateTime<Utc>,
) -> Result<DateTime<Utc>, String> {
	if acquired_at > fetched_at {
		return Err("photo acquisition starts after it was fetched".to_owned());
	}
	Ok(advertised_through
		.and_then(|time| DateTime::from_timestamp(time, 0))
		.unwrap_or(acquired_at)
		.min(fetched_at))
}

fn collection_key(scene: &provider::Scene, request: &GroundCollection) -> Result<String, String> {
	let descriptor = serde_json::to_vec(&(
		LAYER,
		&request.source,
		acquisition(scene.source, &scene.id, scene.acquired.timestamp()).0,
		request.detail,
		request.overview,
	))
	.map_err(|error| error.to_string())?;
	Ok(hex::encode(Sha256::digest(descriptor)))
}

fn photo_bbox(image: &GroundImage) -> Result<BBox, String> {
	let [west, south, east, north] = image.bounds;
	BBox::new(west, south, east, north)
}

pub(crate) fn discovery_address(
	latitude: &str,
	longitude: &str,
	at: &str,
) -> Option<(BBox, DateTime<Utc>)> {
	fn integer(value: &str, length: usize) -> Option<i64> {
		if value.len() > length {
			return None;
		}
		let decoded: i64 = value.parse().ok()?;
		(decoded.to_string() == value).then_some(decoded)
	}
	let lat = integer(latitude, 7)?;
	let lon = integer(longitude, 8)?;
	let seconds = integer(at, 12)?;
	if !(-850_000..=850_000).contains(&lat)
		|| !(-1_800_000..=1_800_000).contains(&lon)
		|| !(-6_000_000_000..=30_000_000_000).contains(&seconds)
	{
		return None;
	}
	let [lat, lon] = [lat, lon].map(|value| value as f64 / 10_000.0);
	let bbox = BBox::new(
		(lon - 0.000_05).max(-180.0),
		lat - 0.000_05,
		(lon + 0.000_05).min(180.0),
		lat + 0.000_05,
	)
	.ok()?;
	Some((bbox, DateTime::from_timestamp(seconds, 0)?))
}

pub(crate) async fn discover(
	db: &Db,
	bbox: BBox,
	at: DateTime<Utc>,
) -> leptoskit_db::Result<Vec<GroundCapture>> {
	let footprint = bbox.to_geography_polygon();
	let pdok = AtlasSource::query()
		.filter(|row| row.slug.eq("pdok".to_owned()))
		.first(db)
		.await?;
	let mosaic_slots = if pdok.is_some() { 4 } else { 0 };
	let before = AtlasGroundPhoto::query()
		.filter(|row| row.footprint.intersects(&footprint) & row.captured_at.lte(at))
		.order_by(|row| row.captured_at.desc())
		.order_by(|row| row.capture_key.asc())
		.limit(MAX_CAPTURES / 2 - mosaic_slots)
		.all(db)
		.await?;
	let after = AtlasGroundPhoto::query()
		.filter(|row| row.footprint.intersects(&footprint) & row.captured_at.gt(at))
		.order_by(|row| row.captured_at.asc())
		.order_by(|row| row.capture_key.asc())
		.limit(MAX_CAPTURES / 2 - mosaic_slots)
		.all(db)
		.await?;
	let mut rows = before.into_iter().rev().chain(after).collect::<Vec<_>>();
	if let Some(pdok) = pdok {
		let before = AtlasGroundPhoto::query()
			.filter(|row| {
				row.source_id.eq(pdok.id)
					& row.footprint.intersects(&footprint)
					& row.captured_at.lte(at)
			})
			.order_by(|row| row.captured_at.desc())
			.order_by(|row| row.capture_key.asc())
			.limit(mosaic_slots)
			.all(db)
			.await?;
		let after = AtlasGroundPhoto::query()
			.filter(|row| {
				row.source_id.eq(pdok.id)
					& row.footprint.intersects(&footprint)
					& row.captured_at.gt(at)
			})
			.order_by(|row| row.captured_at.asc())
			.order_by(|row| row.capture_key.asc())
			.limit(mosaic_slots)
			.all(db)
			.await?;
		for row in before.into_iter().chain(after) {
			if !rows
				.iter()
				.any(|listed| listed.capture_key == row.capture_key)
			{
				rows.push(row);
			}
		}
	}
	Ok(rows.into_iter().map(|row| row.manifest.0).collect())
}

#[cfg(test)]
mod tests {
	use super::*;

	#[tokio::test]
	async fn unavailable_pdok_cutout_records_no_photo_or_complete_coverage() {
		let db = leptoskit_db::testing::sqlite_migrated(crate::MIGRATIONS).await;
		let bounds = BBox::new(4.39, 51.20, 4.42, 51.22).unwrap();
		let at = DateTime::from_timestamp(1_704_067_200, 0).unwrap();
		for _ in 0..2 {
			record_uncovered(&db, provider::Source::Pdok, "2024_orthoHR", bounds, at, at)
				.await
				.unwrap();
		}
		let ledger = AtlasCoverage::query().all(&db).await.unwrap();
		assert_eq!(ledger.len(), 1);
		assert_eq!(ledger[0].status, "partial");
		assert_eq!(ledger[0].items_ingested, 0);
		assert_eq!(ledger[0].earliest_data_at, None);
		assert_eq!(AtlasGroundPhoto::query().count(&db).await.unwrap(), 0);
		assert_eq!(AtlasTile::query().count(&db).await.unwrap(), 0);
	}

	#[test]
	fn photo_coverage_stops_at_the_fetch() {
		let at = |second| DateTime::from_timestamp(second, 0).unwrap();
		assert_eq!(coverage_end(at(10), Some(50), at(35)).unwrap(), at(35));
		assert_eq!(coverage_end(at(10), Some(25), at(35)).unwrap(), at(25));
		assert_eq!(coverage_end(at(10), None, at(35)).unwrap(), at(10));
		assert!(coverage_end(at(40), Some(50), at(35)).is_err());
	}

	#[test]
	fn photo_discovery_validates_the_complete_coordinate_and_date() {
		assert!(discovery_address("314000", "344700", "1696680000").is_some());
		for (lat, lon, time) in [
			("NaN", "344700", "1696680000"),
			("850001", "344700", "1696680000"),
			("314000", "1800001", "1696680000"),
			("314000", "344700.0", "1696680000"),
			("314000", "344700", "99999999999"),
			("314000", "344700", "-0"),
		] {
			assert!(discovery_address(lat, lon, time).is_none());
		}
	}
}
