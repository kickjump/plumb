//! Operator collection for the investigation documents bundled with Plumb.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::path::Path;

use chrono::DateTime;
use chrono::Days;
use chrono::NaiveDate;
use chrono::Utc;
use leptoskit_db::Db;
use plumb_atlas::elevation::DEFAULT_TERRAIN_ZOOM;
use plumb_atlas::elevation::xyz_tiles_for_bbox;
use plumb_atlas::feature_tiles::feature_tile;
use plumb_atlas::feature_wire::FEATURE_ZOOM;
use plumb_atlas::ground::GroundCollection;
use plumb_atlas::ground::collect_ground;
use plumb_atlas::ingest::AtlasRuntime;
use plumb_atlas::ingest::fetch_or_get_gibs_tile;
use plumb_atlas::ingest::ingest_osm_history;
use plumb_atlas::ingest::ingest_terrain_area;
use plumb_atlas::ingest::tile_key;
use plumb_atlas::schema::AtlasCoverage;
use plumb_atlas::schema::AtlasGroundPhoto;
use plumb_atlas::schema::AtlasTile;
use plumb_atlas::terrain::COPERNICUS_TERRAIN_LAYER;
use plumb_atlas::terrain::COPERNICUS_TERRAIN_TIME_KEY;
use plumb_atlas::types::BBox;
use serde_json::Value;

const GIBS_LAYER: &str = "VIIRS_NOAA20_CorrectedReflectance_TrueColor";
const MAX_SITES: usize = 16;
const MAX_DAYS_PER_SITE: usize = 4;

struct Site {
	name: String,
	features: BBox,
	terrain: BBox,
	overview: BBox,
	lat: f64,
	lon: f64,
	days: BTreeSet<NaiveDate>,
}

fn midnight(date: NaiveDate) -> DateTime<Utc> {
	date.and_time(chrono::NaiveTime::MIN).and_utc()
}

fn plan(documents: &[Value], now: DateTime<Utc>) -> Result<(Vec<Site>, Vec<String>), String> {
	let mut sites = BTreeMap::new();
	let mut skipped = Vec::new();
	for document in documents {
		let slug = document["slug"]
			.as_str()
			.ok_or("case is missing its slug")?;
		let claims = document["claims"]
			.as_array()
			.ok_or("case is missing its claims")?;
		for record in std::iter::once(document).chain(claims) {
			let id = record["id"].as_str().unwrap_or(slug);
			let place = &record["place"];
			let Some(start) = record["time"]["start"].as_str() else {
				skipped.push(format!("{slug}/{id}: no recorded date"));
				continue;
			};
			let start = super::parse_timestamp(start)?;
			let end = record["time"]["end"]
				.as_str()
				.map(super::parse_timestamp)
				.transpose()?
				.unwrap_or(start);
			if end < start || end > now || (end - start).num_days() > 30 {
				return Err(format!("{slug}/{id}: unsupported date range"));
			}
			let lat = place["point"]["lat_deg"]
				.as_f64()
				.ok_or("case latitude missing")?;
			let lon = place["point"]["lon_deg"]
				.as_f64()
				.ok_or("case longitude missing")?;
			let (lat, lon) = (
				(lat * 10_000.0).round() / 10_000.0,
				(lon * 10_000.0).round() / 10_000.0,
			);
			let area = |x, y| BBox::new(lon - x, lat - y, lon + x, lat + y);
			let key = ((lat * 10_000.0) as i32, (lon * 10_000.0) as i32);
			let site = match sites.entry(key) {
				std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
				std::collections::btree_map::Entry::Vacant(entry) => {
					entry.insert(Site {
						name: place["label"].as_str().unwrap_or(slug).to_owned(),
						features: area(0.025, 0.025)?,
						terrain: area(0.09, 0.09)?,
						overview: area(0.18, 0.09)?,
						lat,
						lon,
						days: BTreeSet::new(),
					})
				}
			};
			site.days.extend([start.date_naive(), end.date_naive()]);
			if site.days.len() > MAX_DAYS_PER_SITE || sites.len() > MAX_SITES {
				return Err("bundled cases exceed the collection budget".to_owned());
			}
		}
	}
	Ok((sites.into_values().collect(), skipped))
}

pub(super) async fn collect(path: &Path, flags: &BTreeMap<String, String>) -> Result<(), String> {
	if let Some(flag) = flags.keys().find(|flag| flag.as_str() != "db") {
		return Err(format!("unrecognized option --{flag}"));
	}
	let mut documents = Vec::new();
	for entry in std::fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../cases"))
		.map_err(|error| error.to_string())?
	{
		let path = entry.map_err(|error| error.to_string())?.path();
		if path
			.extension()
			.is_some_and(|extension| extension.eq_ignore_ascii_case("json"))
		{
			let file = std::fs::File::open(path).map_err(|error| error.to_string())?;
			documents.push(serde_json::from_reader(file).map_err(|error| error.to_string())?);
		}
	}
	let now = Utc::now();
	let (sites, skipped) = plan(&documents, now)?;
	for reason in skipped {
		println!("Skipped {reason}");
	}
	let db = super::open_atlas_db(path).await?;
	let runtime = AtlasRuntime::new_default()?;
	let mut seen = BTreeSet::new();
	for site in sites {
		println!("{} ({:.4}, {:.4})", site.name, site.lat, site.lon);
		collect_tiles(&db, &runtime, &site, now, &mut seen).await;
		let before = AtlasGroundPhoto::query()
			.count(&db)
			.await
			.map_err(|error| error.to_string())?;
		collect_photos(&db, &runtime, &site, now).await;
		let after = AtlasGroundPhoto::query()
			.count(&db)
			.await
			.map_err(|error| error.to_string())?;
		println!(
			"  Ground: {} new cut-outs stored",
			after.saturating_sub(before)
		);
	}
	println!(
		"Atlas collection finished. Upstream HTTP requests: {}",
		runtime.http.network_request_count()
	);
	Ok(())
}

async fn has_coverage(
	db: &Db,
	bbox: BBox,
	from: DateTime<Utc>,
	to: DateTime<Utc>,
) -> Result<bool, String> {
	AtlasCoverage::query()
		.filter(|row| {
			row.layer.eq("osm_history")
				& row.status.eq("complete")
				& row.west.lte(bbox.west)
				& row.south.lte(bbox.south)
				& row.east.gte(bbox.east)
				& row.north.gte(bbox.north)
				& row.time_start.lte(from)
				& row.time_end.gte(to)
		})
		.first(db)
		.await
		.map(|row| row.is_some())
		.map_err(|error| error.to_string())
}

async fn terrain_complete(db: &Db, bounds: BBox) -> Result<bool, leptoskit_db::DbError> {
	let keys: Vec<_> = xyz_tiles_for_bbox(bounds, DEFAULT_TERRAIN_ZOOM)
		.into_iter()
		.map(|tile| {
			tile_key(
				COPERNICUS_TERRAIN_LAYER,
				COPERNICUS_TERRAIN_TIME_KEY,
				i32::from(tile.z),
				tile.x as i32,
				tile.y as i32,
			)
		})
		.collect();
	let count = keys.len() as u64;
	AtlasTile::query()
		.filter(|row| row.tile_key.in_list(keys))
		.count(db)
		.await
		.map(|stored| stored == count)
}

async fn collect_tiles(
	db: &Db,
	runtime: &AtlasRuntime,
	site: &Site,
	now: DateTime<Utc>,
	seen: &mut BTreeSet<(NaiveDate, u8, u32, u32)>,
) {
	match terrain_complete(db, site.terrain).await {
		Ok(true) => println!("  Terrain: already collected"),
		Ok(false) => {
			match ingest_terrain_area(db, runtime, site.terrain, DEFAULT_TERRAIN_ZOOM).await {
				Ok(result) => println!("  Terrain: stored {} tiles", result.tiles_written),
				Err(error) => println!("  Terrain unavailable: {error}"),
			}
		}
		Err(error) => println!("  Terrain coverage unavailable: {error}"),
	}
	let mut days = site.days.iter().copied().peekable();
	while let Some(first) = days.next() {
		let mut last = first;
		while days.peek().is_some_and(|day| last.succ_opt() == Some(*day)) {
			last = days.next().expect("next day was present");
		}
		let from = midnight(first);
		let to = (midnight(last) + chrono::Duration::days(1)).min(now);
		match has_coverage(db, site.features, from, to).await {
			Ok(true) => println!("  Features {first} to {last}: already collected"),
			Ok(false) => {
				match ingest_osm_history(db, runtime, site.features, from, to, 4).await {
					Ok(result) => {
						println!(
							"  Features {first} to {last}: stored {} versions",
							result.versions_written
						);
					}
					Err(error) => println!("  Features {first} to {last} unavailable: {error}"),
				}
			}
			Err(error) => println!("  Feature coverage {first} to {last} unavailable: {error}"),
		}
	}
	for &day in &site.days {
		collect_satellite(db, runtime, site, day, seen).await;
	}
	let mut ready = 0;
	for tile in xyz_tiles_for_bbox(site.features, FEATURE_ZOOM) {
		match feature_tile(db, tile).await {
			Ok(Some(_)) => ready += 1,
			Ok(None) => {}
			Err(error) => println!("  Feature tile unavailable: {error}"),
		}
	}
	println!("  Feature tiles ready: {ready}");
}

async fn collect_satellite(
	db: &Db,
	runtime: &AtlasRuntime,
	site: &Site,
	day: NaiveDate,
	seen: &mut BTreeSet<(NaiveDate, u8, u32, u32)>,
) {
	let mut stored = 0;
	let mut cached = 0;
	for z in [0_u8, 2, 4, 6, 7, 8] {
		let degrees = 288.0 / f64::from(1_u32 << z);
		let row = ((90.0 - site.lat) / degrees) as u32;
		let col = ((site.lon + 180.0) / degrees) as u32;
		if !seen.insert((day, z, row, col)) {
			continue;
		}
		match fetch_or_get_gibs_tile(db, runtime, GIBS_LAYER, &day.to_string(), z, row, col).await {
			Ok(result) if result.cache_hit => cached += 1,
			Ok(_) => stored += 1,
			Err(error) => println!("  Satellite {day} z{z} unavailable: {error}"),
		}
	}
	println!("  Satellite {day}: {stored} stored, {cached} cached");
}

async fn collect_photos(db: &Db, runtime: &AtlasRuntime, site: &Site, now: DateTime<Utc>) {
	let mut reported = BTreeSet::new();
	for &day in &site.days {
		let start = midnight(day);
		let end = midnight(
			day.checked_add_days(Days::new(1))
				.expect("validated case day"),
		);
		for (from, to, limit) in [
			(start - chrono::Duration::days(35), end.min(now), 2),
			(end, (end + chrono::Duration::days(14)).min(now), 1),
		] {
			if from > to {
				continue;
			}
			let request = GroundCollection {
				source: "sentinel-2".into(),
				detail: site.features,
				overview: Some(site.overview),
				from,
				to,
				limit,
				max_scene_cloud: 80,
				scene: None,
			};
			match collect_ground(db, &runtime.http, &request).await {
				Ok(result) if result.captures.is_empty() => {
					println!("  Ground {from} to {to}: no usable cut-out");
				}
				Ok(result) => {
					for capture in result.captures {
						if reported.insert(capture.scene.clone()) {
							let date =
								DateTime::from_timestamp(capture.captured, 0).unwrap_or(from);
							println!("  Ground: ready {} ({date})", capture.scene);
						}
					}
				}
				Err(error) => println!("  Ground {from} to {to} unavailable: {error}"),
			}
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn collects_the_dated_bundled_places_once_per_day() {
		let document =
			serde_json::from_str(include_str!("../../../cases/starship-flight-15.json")).unwrap();
		let now = DateTime::parse_from_rfc3339("2026-11-25T00:00:00Z")
			.unwrap()
			.with_timezone(&Utc);
		let (sites, skipped) = plan(&[document], now).unwrap();
		assert_eq!(sites.len(), 2);
		assert_eq!(sites.iter().map(|site| site.days.len()).sum::<usize>(), 3);
		assert!(
			skipped
				.iter()
				.any(|entry| entry.contains("hawaii-airspace-pause"))
		);
	}
}
