//! Command-line entry point for the Plumb atlas store:
//! `cargo xtask atlas <subcommand>`.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::process::ExitCode;
use std::str::FromStr;
use std::time::Instant;

use chrono::DateTime;
use chrono::NaiveDate;
use chrono::Utc;
use leptoskit_db::Db;
use plumb_atlas::MIGRATIONS;
use plumb_atlas::elevation::DEFAULT_TERRAIN_ZOOM;
use plumb_atlas::elevation::sample_terrarium_png_at_lat_lon;
use plumb_atlas::elevation::xyz_for_lat_lon;
use plumb_atlas::elevation::xyz_tiles_for_bbox;
use plumb_atlas::feature_tiles::feature_tile;
use plumb_atlas::feature_wire::FEATURE_ZOOM;
use plumb_atlas::ground::GroundCollection;
use plumb_atlas::ground::collect_ground;
use plumb_atlas::ingest::AtlasRuntime;
use plumb_atlas::ingest::builtin_sources;
use plumb_atlas::ingest::fetch_or_get_gibs_tile;
use plumb_atlas::ingest::ingest_osm_history;
use plumb_atlas::ingest::ingest_terrain_area;
use plumb_atlas::ingest::load_sources_by_slugs;
use plumb_atlas::ingest::seed_builtin_sources;
use plumb_atlas::ingest::source_to_record;
use plumb_atlas::ingest::tile_key;
use plumb_atlas::ingest::upsert_source;
use plumb_atlas::osm::DEFAULT_ADIFF_WINDOW_DAYS;
use plumb_atlas::schema::AtlasCoverage;
use plumb_atlas::schema::AtlasFeature;
use plumb_atlas::schema::AtlasSource;
use plumb_atlas::schema::AtlasTile;
use plumb_atlas::terrain::COPERNICUS_TERRAIN_LAYER;
use plumb_atlas::terrain::COPERNICUS_TERRAIN_TIME_KEY;
use plumb_atlas::types::BBox;
use plumb_atlas::types::FeatureKind;
use plumb_atlas::types::FeatureVersion;
use plumb_atlas::types::SourceRecord;
use plumb_atlas::types::ValidityMeaning;
use plumb_atlas::types::to_geojson_collection;

mod cases;

const ATLAS_USAGE: &str = "\
usage: cargo xtask atlas <command> [options]

commands:
    ingest-osm      --bbox W,S,E,N --from DATE --to DATE [--window-days N] [--db PATH]
    ingest-terrain  --bbox W,S,E,N [--zoom Z] [--db PATH]
    ingest-ground   --source sentinel-2|naip|pdok --bbox W,S,E,N --from DATE --to DATE
                    [--overview W,S,E,N] [--scene ID] [--limit N] [--max-scene-cloud N] [--db PATH]
    collect-cases   [--db PATH]
    build-features  --bbox W,S,E,N [--db PATH]
    fetch-gibs      --layer LAYER --date YYYY-MM-DD --z Z --row R --col C [--db PATH]
    coverage        [--bbox W,S,E,N] [--layer LAYER] [--db PATH]
    sources         [--bbox W,S,E,N] [--db PATH]
    register-source --file SOURCE.json [--db PATH]
    export          --bbox W,S,E,N --as-of DATE [--kinds K1,K2] [--source SLUG] [--out PATH] [--db PATH]
    stats           --bbox W,S,E,N --as-of DATE [--db PATH]
    sample-terrain  --lat LAT --lon LON [--zoom Z] [--db PATH]
    collect-events  --from DATE --to DATE [--lat LAT --lon LON --radius-km KM] [--min-mag M] [--sources S1,S2] [--force true | --offline true] [--db PATH]
    events          --from DATE --to DATE [--lat LAT --lon LON --radius-km KM] [--kinds K1,K2] [--source SLUG] [--min-mag M] [--order distance|magnitude|time] [--limit N] [--offset N] [--db PATH]
    event-timeline  --from DATE --to DATE [--lat LAT --lon LON --radius-km KM] [--kinds K1,K2] [--source SLUG] [--min-mag M] [--db PATH]
    collect-news    --query TEXT --from DATE --to DATE [--force true | --offline true] [--db PATH]
    news            --query TEXT --from DATE --to DATE [--limit N] [--offset N] [--db PATH]
    news-summary    --query TEXT --from DATE --to DATE [--top N] [--db PATH]

Default database: .leptoskit/services/atlas/atlas.sqlite3
DATE accepts RFC 3339 (2023-10-07T00:00:00Z), YYYY-MM-DD, or `now`.
";

/// Runs an atlas CLI command.
pub fn run(args: &[String]) -> ExitCode {
	let Some((subcommand, rest)) = args.split_first() else {
		print!("{ATLAS_USAGE}");
		return ExitCode::SUCCESS;
	};

	if matches!(subcommand.as_str(), "help" | "--help" | "-h")
		|| matches!(rest, [flag] if flag == "--help" || flag == "-h")
	{
		print!("{ATLAS_USAGE}");
		return ExitCode::SUCCESS;
	}

	let rt = match tokio::runtime::Runtime::new() {
		Ok(rt) => rt,
		Err(error) => {
			eprintln!("atlas: failed to start runtime: {error}");
			return ExitCode::FAILURE;
		}
	};

	let result = rt.block_on(dispatch(subcommand, rest));

	match result {
		Ok(()) => ExitCode::SUCCESS,
		Err(error) => {
			eprintln!("atlas {subcommand}: {error}");
			ExitCode::FAILURE
		}
	}
}

async fn dispatch(subcommand: &str, args: &[String]) -> Result<(), String> {
	let flags = parse_flags(args)?;
	let db_path = flags.get("db").map_or_else(default_db_path, PathBuf::from);
	if subcommand == "ingest-ground" {
		return cmd_ingest_ground(&db_path, &flags).await;
	}
	if subcommand == "register-source" {
		return cmd_register_source(&db_path, &flags).await;
	}
	if subcommand == "collect-cases" {
		return cases::collect(&db_path, &flags).await;
	}
	let db = open_atlas_db(&db_path).await?;

	match subcommand {
		"ingest-osm" => cmd_ingest_osm(&db, &flags).await,
		"ingest-terrain" => cmd_ingest_terrain(&db, &flags).await,
		"build-features" => cmd_build_features(&db, &flags).await,
		"fetch-gibs" => cmd_fetch_gibs(&db, &flags).await,
		"coverage" => cmd_coverage(&db, &flags).await,
		"sources" => cmd_sources(&db, &flags).await,
		"export" => cmd_export(&db, &flags).await,
		"stats" => cmd_stats(&db, &db_path, &flags).await,
		"sample-terrain" => cmd_sample_terrain(&db, &flags).await,
		other => {
			if crate::atlas_context::dispatch(other, &db, &db_path, &flags).await? {
				Ok(())
			} else {
				Err(format!("unknown atlas command `{other}`\n{ATLAS_USAGE}"))
			}
		}
	}
}

async fn cmd_ingest_ground(path: &Path, flags: &BTreeMap<String, String>) -> Result<(), String> {
	for flag in flags.keys() {
		if !matches!(
			flag.as_str(),
			"db" | "source"
				| "bbox"
				| "overview"
				| "from"
				| "to"
				| "scene"
				| "limit"
				| "max-scene-cloud"
		) {
			return Err(format!("unrecognized option --{flag}"));
		}
	}
	let number = |key, default| {
		flags.get(key).map_or(Ok(default), |raw| {
			raw.parse::<u8>().map_err(|_| format!("invalid --{key}"))
		})
	};
	let request = GroundCollection {
		source: require_flag(flags, "source")?.to_owned(),
		detail: BBox::parse_csv(require_flag(flags, "bbox")?)?,
		overview: flags
			.get("overview")
			.map(|raw| BBox::parse_csv(raw))
			.transpose()?,
		from: parse_timestamp(require_flag(flags, "from")?)?,
		to: parse_timestamp(require_flag(flags, "to")?)?,
		limit: number("limit", 2)?,
		max_scene_cloud: number("max-scene-cloud", 65)?,
		scene: flags.get("scene").cloned(),
	};
	request.validate()?;
	let db = open_atlas_db(path).await?;
	let runtime = AtlasRuntime::new_default()?;
	let result = collect_ground(&db, &runtime.http, &request).await?;
	if result.truncated {
		eprintln!("Collection limit reached. Some qualifying catalogue scenes were not read.");
	}
	if result.uncovered {
		println!("The aerial source returned no imagery. Recorded the unavailable cut-out.");
	} else if result.captures.is_empty() && !result.truncated {
		println!("No qualifying photograph covers the requested cut-out.");
	}
	for capture in result.captures {
		println!(
			"{}",
			serde_json::to_string(&capture).map_err(|error| error.to_string())?
		);
	}
	Ok(())
}

async fn cmd_register_source(path: &Path, flags: &BTreeMap<String, String>) -> Result<(), String> {
	for flag in flags.keys() {
		if !matches!(flag.as_str(), "file" | "db") {
			return Err(format!("unrecognized option --{flag}"));
		}
	}
	let record: SourceRecord = serde_json::from_reader(
		std::fs::File::open(require_flag(flags, "file")?).map_err(|error| error.to_string())?,
	)
	.map_err(|error| error.to_string())?;
	if !matches!(record.kind.as_str(), "vector" | "terrain" | "imagery")
		|| builtin_sources()
			.iter()
			.any(|source| record.slug.trim().eq_ignore_ascii_case(&source.slug))
	{
		return Err("only custom vector, terrain or imagery sources may be registered".to_owned());
	}
	let db = open_atlas_db(path).await?;
	let saved = upsert_source(&db, &record).await?;
	println!("{}", saved.slug);
	Ok(())
}

async fn cmd_build_features(db: &Db, flags: &BTreeMap<String, String>) -> Result<(), String> {
	let bbox = BBox::parse_csv(require_flag(flags, "bbox")?)?;
	let mut covered = 0;
	let mut missing = 0;
	let mut bytes = 0;
	for tile in xyz_tiles_for_bbox(bbox, FEATURE_ZOOM) {
		if let Some(tile) = feature_tile(db, tile).await? {
			covered += 1;
			bytes += tile.byte_len;
		} else {
			missing += 1;
		}
	}
	println!("Feature tiles: {covered} covered, {missing} unsurveyed, {bytes} bytes");
	Ok(())
}

async fn cmd_ingest_osm(db: &Db, flags: &BTreeMap<String, String>) -> Result<(), String> {
	let bbox = BBox::parse_csv(require_flag(flags, "bbox")?)?;
	let from = parse_timestamp(require_flag(flags, "from")?)?;
	let to = parse_timestamp(require_flag(flags, "to")?)?;
	let window_days = flags
		.get("window-days")
		.map(|v| {
			v.parse::<i64>()
				.map_err(|_| format!("invalid --window-days `{v}`"))
		})
		.transpose()?
		.unwrap_or(DEFAULT_ADIFF_WINDOW_DAYS);

	let runtime = AtlasRuntime::new_default()?;
	let started = Instant::now();
	let summary = ingest_osm_history(db, &runtime, bbox, from, to, window_days).await?;
	println!(
		"ingested OSM history: {} feature version(s), {} deletion(s), {} step(s), network requests: {}, elapsed: {:.2}s",
		summary.versions_written,
		summary.deletions_recorded,
		summary.steps_executed,
		runtime.http.network_request_count(),
		started.elapsed().as_secs_f64(),
	);
	Ok(())
}

async fn cmd_ingest_terrain(db: &Db, flags: &BTreeMap<String, String>) -> Result<(), String> {
	let bbox = BBox::parse_csv(require_flag(flags, "bbox")?)?;
	let zoom = flags
		.get("zoom")
		.map(|v| v.parse::<u8>().map_err(|_| format!("invalid --zoom `{v}`")))
		.transpose()?
		.unwrap_or(DEFAULT_TERRAIN_ZOOM);

	let runtime = AtlasRuntime::new_default()?;
	let started = Instant::now();
	let summary = ingest_terrain_area(db, &runtime, bbox, zoom).await?;
	println!(
		"ingested terrain: {} Terrarium PNG tile(s) at z={}, network requests: {}, elapsed: {:.2}s",
		summary.tiles_written,
		summary.zoom,
		runtime.http.network_request_count(),
		started.elapsed().as_secs_f64(),
	);
	Ok(())
}

async fn cmd_fetch_gibs(db: &Db, flags: &BTreeMap<String, String>) -> Result<(), String> {
	let layer = require_flag(flags, "layer")?;
	let date = require_flag(flags, "date")?;
	let z: u8 = require_flag(flags, "z")?
		.parse()
		.map_err(|_| "invalid --z".to_owned())?;
	let row: u32 = require_flag(flags, "row")?
		.parse()
		.map_err(|_| "invalid --row".to_owned())?;
	let col: u32 = require_flag(flags, "col")?
		.parse()
		.map_err(|_| "invalid --col".to_owned())?;

	let runtime = AtlasRuntime::new_default()?;
	let outcome = fetch_or_get_gibs_tile(db, &runtime, layer, date, z, row, col).await?;
	println!(
		"GIBS tile {layer} {date} z={z} row={row} col={col}: {} ({} bytes, etag={}, actual_layer={:?}, actual_time={:?}, network_requests={})",
		if outcome.cache_hit { "HIT" } else { "MISS" },
		outcome.tile.byte_len,
		outcome.tile.etag,
		outcome.tile.actual_layer,
		outcome.tile.actual_time,
		runtime.http.network_request_count(),
	);
	Ok(())
}

async fn cmd_coverage(db: &Db, flags: &BTreeMap<String, String>) -> Result<(), String> {
	let bbox = flags.get("bbox").map(|v| BBox::parse_csv(v)).transpose()?;
	let layer = flags.get("layer").cloned();

	let rows = match (bbox, layer) {
		(Some(b), Some(l)) => {
			let poly = b.to_geography_polygon();
			AtlasCoverage::query()
				.filter(|row| row.area.intersects(&poly) & row.layer.eq(l.clone()))
				.order_by(|row| row.collected_at.desc())
				.all(db)
				.await
		}
		(Some(b), None) => {
			let poly = b.to_geography_polygon();
			AtlasCoverage::query()
				.filter(|row| row.area.intersects(&poly))
				.order_by(|row| row.collected_at.desc())
				.all(db)
				.await
		}
		(None, Some(l)) => {
			AtlasCoverage::query()
				.filter(|row| row.layer.eq(l.clone()))
				.order_by(|row| row.collected_at.desc())
				.all(db)
				.await
		}
		(None, None) => {
			AtlasCoverage::query()
				.order_by(|row| row.collected_at.desc())
				.all(db)
				.await
		}
	}
	.map_err(|e| format!("coverage query failed: {e}"))?;

	if rows.is_empty() {
		println!("No coverage entries found.");
		return Ok(());
	}

	for row in rows {
		let range = match (row.time_start, row.time_end) {
			(Some(s), Some(e)) => format!("{}..{}", s.format("%Y-%m-%d"), e.format("%Y-%m-%d")),
			(Some(s), None) => format!("{}..open", s.format("%Y-%m-%d")),
			_ => "static".to_owned(),
		};
		println!(
			"{} | {} | [{:.4},{:.4},{:.4},{:.4}] | {} | status={} | items={} | collected={}",
			row.source_slug,
			row.layer,
			row.west,
			row.south,
			row.east,
			row.north,
			range,
			row.status,
			row.items_ingested,
			row.collected_at.to_rfc3339(),
		);
		if let Some(notes) = row.notes {
			println!("    {notes}");
		}
	}

	Ok(())
}

async fn cmd_sources(db: &Db, flags: &BTreeMap<String, String>) -> Result<(), String> {
	let rows = if let Some(raw_bbox) = flags.get("bbox") {
		let bbox = BBox::parse_csv(raw_bbox)?;
		let poly = bbox.to_geography_polygon();
		let mut slugs = BTreeSet::new();

		for cov in AtlasCoverage::query()
			.filter(|row| row.area.intersects(&poly))
			.all(db)
			.await
			.map_err(|e| format!("coverage query failed: {e}"))?
		{
			slugs.insert(cov.source_slug);
		}

		for feat in AtlasFeature::query()
			.filter(|row| row.geometry.intersects(&poly))
			.all(db)
			.await
			.map_err(|e| format!("feature query failed: {e}"))?
		{
			slugs.insert(feat.source_slug);
		}

		let slug_list: Vec<String> = slugs.into_iter().collect();
		load_sources_by_slugs(db, &slug_list)
			.await?
			.into_values()
			.collect()
	} else {
		AtlasSource::query()
			.order_by(|s| s.slug.asc())
			.all(db)
			.await
			.map_err(|e| format!("sources query failed: {e}"))?
			.into_iter()
			.map(source_to_record)
			.collect::<Vec<_>>()
	};

	for source in rows {
		println!(
			"{} ({}) — {} [{}]\n  attribution: {}\n  terms: {}\n  url: {}",
			source.slug,
			source.kind,
			source.name,
			source.licence,
			source.attribution_text,
			source.terms_summary,
			source.url,
		);
	}

	Ok(())
}

async fn cmd_export(db: &Db, flags: &BTreeMap<String, String>) -> Result<(), String> {
	let bbox = BBox::parse_csv(require_flag(flags, "bbox")?)?;
	let as_of = parse_timestamp(require_flag(flags, "as-of")?)?;
	let kinds = flags
		.get("kinds")
		.map(|raw| {
			raw.split(',')
				.filter(|s| !s.trim().is_empty())
				.map(FeatureKind::from_str)
				.collect::<Result<Vec<_>, _>>()
		})
		.transpose()?;
	let source_filter = flags.get("source").cloned();

	let (features, sources, elapsed_ms) =
		query_features_as_of(db, bbox, as_of, kinds.as_deref(), source_filter.as_deref()).await?;
	let geojson = to_geojson_collection(&features, &sources);
	let rendered = serde_json::to_string_pretty(&geojson)
		.map_err(|e| format!("failed to serialize GeoJSON: {e}"))?;

	if let Some(out_path) = flags.get("out") {
		if let Some(parent) = Path::new(out_path).parent()
			&& !parent.as_os_str().is_empty()
		{
			fs::create_dir_all(parent).map_err(|e| format!("failed to create directory: {e}"))?;
		}
		fs::write(out_path, &rendered).map_err(|e| format!("failed to write {out_path}: {e}"))?;
		println!(
			"exported {} feature(s) as of {} to {out_path} ({elapsed_ms:.2} ms)",
			features.len(),
			as_of.to_rfc3339(),
		);
	} else {
		println!("{rendered}");
	}

	Ok(())
}

async fn cmd_stats(
	db: &Db,
	db_path: &Path,
	flags: &BTreeMap<String, String>,
) -> Result<(), String> {
	let bbox = BBox::parse_csv(require_flag(flags, "bbox")?)?;
	let as_of = parse_timestamp(require_flag(flags, "as-of")?)?;
	let (features, sources, elapsed_ms) = query_features_as_of(db, bbox, as_of, None, None).await?;

	let mut by_kind: BTreeMap<&'static str, usize> = BTreeMap::new();
	let mut buildings_with_height = 0_usize;
	let mut buildings_with_levels = 0_usize;
	let mut buildings_with_either = 0_usize;

	for feat in &features {
		*by_kind.entry(feat.kind.as_str()).or_default() += 1;

		if feat.kind == FeatureKind::Building {
			let has_h = feat.height_m.is_some();
			let has_l = feat.levels.is_some();
			if has_h {
				buildings_with_height += 1;
			}
			if has_l {
				buildings_with_levels += 1;
			}
			if has_h || has_l {
				buildings_with_either += 1;
			}
		}
	}

	let db_bytes = fs::metadata(db_path).map_or(0, |m| m.len());
	println!(
		"bbox=[{:.4},{:.4},{:.4},{:.4}] as_of={} total={} query_ms={:.2} db_bytes={db_bytes}",
		bbox.west,
		bbox.south,
		bbox.east,
		bbox.north,
		as_of.to_rfc3339(),
		features.len(),
		elapsed_ms,
	);

	for (kind, count) in by_kind {
		println!("  {kind}: {count}");
	}

	println!(
		"  buildings_with_height={buildings_with_height} buildings_with_levels={buildings_with_levels} buildings_with_height_or_levels={buildings_with_either}"
	);
	println!(
		"  sources: {}",
		sources
			.iter()
			.map(|s| s.slug.as_str())
			.collect::<Vec<_>>()
			.join(", ")
	);
	Ok(())
}

async fn cmd_sample_terrain(db: &Db, flags: &BTreeMap<String, String>) -> Result<(), String> {
	let lat: f64 = require_flag(flags, "lat")?
		.parse()
		.map_err(|_| "invalid --lat".to_owned())?;
	let lon: f64 = require_flag(flags, "lon")?
		.parse()
		.map_err(|_| "invalid --lon".to_owned())?;
	let zoom = flags
		.get("zoom")
		.map(|v| v.parse::<u8>().map_err(|_| format!("invalid --zoom `{v}`")))
		.transpose()?
		.unwrap_or(DEFAULT_TERRAIN_ZOOM);

	let (tile, px, py) = xyz_for_lat_lon(lat, lon, zoom);
	let key = tile_key(
		COPERNICUS_TERRAIN_LAYER,
		COPERNICUS_TERRAIN_TIME_KEY,
		i32::from(tile.z),
		tile.x as i32,
		tile.y as i32,
	);
	let row = AtlasTile::query()
		.filter(|t| t.tile_key.eq(key.clone()))
		.first(db)
		.await
		.map_err(|e| format!("tile query failed: {e}"))?
		.ok_or_else(|| {
			format!(
				"terrain tile z={} x={} y={} not found in database; run ingest-terrain first",
				tile.z, tile.x, tile.y
			)
		})?;

	let elevation = sample_terrarium_png_at_lat_lon(tile, &row.data, lat, lon)?;
	println!(
		"lat={lat:.6} lon={lon:.6} tile=z{}/{}/{} pixel=({px:.2},{py:.2}) elevation_m={elevation:.2}",
		tile.z, tile.x, tile.y,
	);
	Ok(())
}

async fn query_features_as_of(
	db: &Db,
	bbox: BBox,
	as_of: DateTime<Utc>,
	kinds: Option<&[FeatureKind]>,
	source_filter: Option<&str>,
) -> Result<
	(
		Vec<FeatureVersion>,
		Vec<plumb_atlas::types::SourceRecord>,
		f64,
	),
	String,
> {
	let poly = bbox.to_geography_polygon();
	let kind_strings: Option<Vec<String>> = kinds
		.filter(|list| !list.is_empty())
		.map(|list| list.iter().map(|k| k.as_str().to_owned()).collect());
	let source_owned = source_filter.map(str::to_owned);

	let started = Instant::now();
	let rows = AtlasFeature::query()
		.filter(|row| {
			let mut expr = row.geometry.intersects(&poly)
				& row.valid_from.lte(as_of)
				& (row.valid_to.is_null() | row.valid_to.gt(as_of));

			if let Some(ref ks) = kind_strings {
				expr = expr & row.kind.in_list(ks.clone());
			}

			if let Some(ref src) = source_owned {
				expr = expr & row.source_slug.eq(src.clone());
			}

			expr
		})
		.order_by(|row| row.source_feature_id.asc())
		.order_by(|row| row.valid_from.asc())
		.all(db)
		.await
		.map_err(|e| format!("feature query failed: {e}"))?;
	let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;

	let mut slugs = BTreeSet::new();
	let mut features = Vec::with_capacity(rows.len());

	for row in rows {
		slugs.insert(row.source_slug.clone());
		let kind = FeatureKind::from_str(&row.kind)?;
		let meaning = ValidityMeaning::from_str(&row.interval_meaning)?;
		features.push(FeatureVersion {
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
			interval_meaning: meaning,
			interval_meaning_label: meaning.label().to_owned(),
		});
	}

	let slug_list: Vec<String> = slugs.into_iter().collect();
	let sources = load_sources_by_slugs(db, &slug_list)
		.await?
		.into_values()
		.collect();

	Ok((features, sources, elapsed_ms))
}

fn default_db_path() -> PathBuf {
	Path::new(env!("CARGO_MANIFEST_DIR"))
		.join("..")
		.join(".leptoskit/services/atlas/atlas.sqlite3")
}

async fn open_atlas_db(path: &Path) -> Result<Db, String> {
	if let Some(parent) = path.parent()
		&& !parent.as_os_str().is_empty()
	{
		fs::create_dir_all(parent)
			.map_err(|e| format!("failed to create database directory: {e}"))?;
	}

	let url = format!("sqlite://{}", path.display());
	let db = Db::connect(&url)
		.await
		.map_err(|e| format!("failed to connect to {url}: {e}"))?;
	db.migrate(MIGRATIONS)
		.await
		.map_err(|e| format!("failed to migrate atlas database: {e}"))?;
	seed_builtin_sources(&db).await?;
	Ok(db)
}

fn parse_flags(args: &[String]) -> Result<BTreeMap<String, String>, String> {
	let mut map = BTreeMap::new();
	let mut idx = 0;

	while idx < args.len() {
		let arg = &args[idx];
		let Some(key) = arg.strip_prefix("--") else {
			return Err(format!("unexpected positional argument `{arg}`"));
		};

		if let Some((k, v)) = key.split_once('=') {
			map.insert(k.to_owned(), v.to_owned());
			idx += 1;
		} else {
			let value = args
				.get(idx + 1)
				.ok_or_else(|| format!("missing value for `--{key}`"))?;
			map.insert(key.to_owned(), value.clone());
			idx += 2;
		}
	}

	Ok(map)
}

fn require_flag<'a>(flags: &'a BTreeMap<String, String>, name: &str) -> Result<&'a str, String> {
	flags
		.get(name)
		.map(String::as_str)
		.ok_or_else(|| format!("missing required option `--{name}`"))
}

fn parse_timestamp(raw: &str) -> Result<DateTime<Utc>, String> {
	if raw.eq_ignore_ascii_case("now") || raw.eq_ignore_ascii_case("today") {
		return Ok(Utc::now());
	}

	if let Ok(dt) = DateTime::parse_from_rfc3339(raw) {
		return Ok(dt.with_timezone(&Utc));
	}

	if let Ok(date) = NaiveDate::parse_from_str(raw, "%Y-%m-%d")
		&& let Some(ndt) = date.and_hms_opt(0, 0, 0)
	{
		return Ok(ndt.and_utc());
	}

	Err(format!(
		"invalid timestamp `{raw}`; expected RFC 3339, YYYY-MM-DD, or `now`"
	))
}
