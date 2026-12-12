//! Materializes drawing tiles from completed OpenStreetMap history collections.

use geo::CoordsIter;
use geo::TriangulateEarcut;
use leptoskit_db::Connection;
use leptoskit_db::Db;
use leptoskit_db::Max;
use leptoskit_db::Sum;
use leptoskit_db::geo::Geometry;
use leptoskit_db::geo::LineString;
use leptoskit_db::geo::Polygon;
use sha2::Digest;
use sha2::Sha256;

use crate::elevation::XyzTile;
use crate::elevation::xyz_tile_bounds;
use crate::feature_wire::COORD_SCALE;
use crate::feature_wire::FEATURE_LAYER;
use crate::feature_wire::FEATURE_ZOOM;
use crate::feature_wire::FeatureTile;
use crate::feature_wire::Kind;
use crate::feature_wire::MAGIC;
use crate::feature_wire::MAX_HEIGHT_CM;
use crate::feature_wire::MAX_POINTS;
use crate::feature_wire::MAX_SHAPES;
use crate::feature_wire::MAX_SURVEYS;
use crate::feature_wire::MAX_TILE_BYTES;
use crate::feature_wire::Shape;
use crate::feature_wire::Survey;
use crate::ingest::LAYER_OSM_HISTORY;
use crate::ingest::SOURCE_OSM_OVERPASS;
use crate::ingest::StoreTileParams;
use crate::ingest::store_tile;
use crate::schema::AtlasCoverage;
use crate::schema::AtlasFeature;
use crate::schema::AtlasTile;

const FEATURE_STORE_BYTES: i64 = 2 * 1024 * 1024 * 1024;
const FEATURE_STORE_TILES: u64 = 131_072;

pub(crate) const OVERSIZED: &str = "feature tile exceeds its budget";

/// Metadata needed to locate a materialized feature tile.
#[derive(Debug)]
pub struct FeatureTileRevision {
	/// Revision digest followed by the content digest.
	pub time_key: String,
	/// Stored tile payload size.
	pub byte_len: i64,
}

/// Resolves a drawing tile, materializing its current survey revision on a miss.
/// Returns `None` when the tile intersects no completed collection.
///
/// # Errors
/// Returns database errors, invalid addresses, or oversized drawing tiles.
pub async fn feature_tile(
	db: &Db,
	address: XyzTile,
) -> Result<Option<FeatureTileRevision>, String> {
	if address.z != FEATURE_ZOOM || address.x >= 1 << address.z || address.y >= 1 << address.z {
		return Err("invalid feature tile address".to_owned());
	}
	let db = db.clone();
	crate::tiles::run_tile_transaction(async move {
		let tx = db.begin().await.map_err(|err| err.to_string())?;
		let result = resolve(&tx, address).await?;
		tx.commit().await.map_err(|err| err.to_string())?;
		result
	})
	.await
}

async fn resolve(
	db: &impl Connection,
	address: XyzTile,
) -> Result<Result<Option<FeatureTileRevision>, String>, String> {
	let area = xyz_tile_bounds(address).to_geography_polygon();
	let coverage = AtlasCoverage::query()
		.filter(|row| {
			row.source_slug.eq(SOURCE_OSM_OVERPASS.to_owned())
				& row.layer.eq(LAYER_OSM_HISTORY.to_owned())
				& row.status.eq("complete".to_owned())
				& row.area.intersects(&area)
		})
		.order_by(|row| row.collected_at.desc())
		.order_by(|row| row.id.asc())
		.limit(MAX_SURVEYS as u64 + 1)
		.all(db)
		.await
		.map_err(|err| err.to_string())?;
	let (surveyed, revision) = survey_metadata(&coverage);
	let Some(latest) = coverage.first().filter(|_| !surveyed.is_empty()) else {
		return Ok(Ok(None));
	};
	let (z, x, y) = (i32::from(address.z), address.x as i32, address.y as i32);
	let stored = || {
		AtlasTile::query().filter(|row| {
			row.layer.eq(FEATURE_LAYER.to_owned()) & row.z.eq(z) & row.x.eq(x) & row.y.eq(y)
		})
	};
	let rejected_key = format!("{revision}z");
	if let Some(time_key) = stored()
		.filter(|row| row.time_key.gte(revision.clone()) & row.time_key.lt(format!("{revision}~")))
		.aggregate(|row| Max(row.time_key), db)
		.await
		.map_err(|err| err.to_string())?
	{
		if time_key == rejected_key {
			return Ok(Err(OVERSIZED.to_owned()));
		}
		let byte_len = stored()
			.filter(|row| row.time_key.eq(time_key.clone()))
			.aggregate(|row| Max(row.byte_len), db)
			.await
			.map_err(|err| err.to_string())?
			.ok_or_else(|| "feature tile metadata disappeared".to_owned())?;
		return Ok(Ok(Some(FeatureTileRevision { time_key, byte_len })));
	}

	let features = || AtlasTile::query().filter(|row| row.layer.eq(FEATURE_LAYER.to_owned()));
	let stored_bytes = features()
		.aggregate(|row| Sum(row.byte_len), db)
		.await
		.map_err(|err| err.to_string())?
		.unwrap_or_default();
	if stored_bytes > FEATURE_STORE_BYTES - MAX_TILE_BYTES as i64
		|| features().count(db).await.map_err(|err| err.to_string())? >= FEATURE_STORE_TILES
	{
		return Ok(Err("feature tile store is full".to_owned()));
	}
	let data = if surveyed.len() <= MAX_SURVEYS {
		build(db, address, &surveyed).await?
	} else {
		None
	};
	let (time_key, format, data) = data.map_or_else(
		|| (rejected_key, "limit", Vec::new()),
		|bytes| {
			(
				format!("{revision}{}", hex::encode(&Sha256::digest(&bytes)[..16])),
				"plf",
				bytes,
			)
		},
	);
	let tile = store_tile(
		db,
		latest.source_id,
		SOURCE_OSM_OVERPASS,
		StoreTileParams {
			layer: FEATURE_LAYER.to_owned(),
			time_key,
			z,
			x,
			y,
			format: format.to_owned(),
			content_type: "application/octet-stream".to_owned(),
			acquired_at: latest.collected_at,
			actual_layer: None,
			actual_time: None,
			data,
		},
	)
	.await?;
	Ok(if format == "plf" {
		Ok(Some(FeatureTileRevision {
			time_key: tile.time_key,
			byte_len: tile.byte_len,
		}))
	} else {
		Err(OVERSIZED.to_owned())
	})
}

async fn build(
	db: &impl Connection,
	address: XyzTile,
	surveyed: &[Survey],
) -> Result<Option<Vec<u8>>, String> {
	const BATCH: u64 = 1024;
	let area = xyz_tile_bounds(address).to_geography_polygon();
	let mut count = 0;
	let mut body = Vec::new();
	let mut scratch = Vec::new();
	for offset in (0..=MAX_SHAPES as u64).step_by(BATCH as usize) {
		let rows = AtlasFeature::query()
			.filter(|row| {
				row.source_slug.eq(SOURCE_OSM_OVERPASS.to_owned())
					& row
						.kind
						.in_list(["building", "road", "railway", "barrier"].map(str::to_owned))
					& row.geometry.intersects(&area)
			})
			.order_by(|row| row.version_key.asc())
			.limit(BATCH)
			.offset(offset)
			.all(db)
			.await
			.map_err(|err| err.to_string())?;
		let end = rows.len() < BATCH as usize;
		if offset + rows.len() as u64 > MAX_SHAPES as u64 {
			return Ok(None);
		}
		for row in rows {
			if row.geometry.0.coords_count() > MAX_POINTS {
				return Ok(None);
			}
			for mut shape in shapes(row) {
				for [from, until] in surveyed_intervals(&shape, surveyed) {
					shape.from = from;
					shape.until = until;
					scratch.clear();
					encode_shape(&mut scratch, &shape);
					count += 1;
					if count > MAX_SHAPES || scratch.len() > MAX_TILE_BYTES - body.len() {
						return Ok(None);
					}
					body.extend_from_slice(&scratch);
				}
			}
		}
		if end {
			break;
		}
	}
	let mut bytes = encode_header(surveyed, count);
	if body.len() > MAX_TILE_BYTES - bytes.len() {
		return Ok(None);
	}
	bytes.extend(body);
	Ok(FeatureTile::decode(&bytes).map(|_| bytes))
}

fn survey_metadata(coverage: &[AtlasCoverage]) -> (Vec<Survey>, String) {
	let mut revision = Sha256::new();
	revision.update(b"PLF v1 bounded build with courtyard roofs");
	let surveyed = coverage
		.iter()
		.filter_map(|row| {
			let (from, through) = (row.time_start?, row.time_end?);
			revision.update(row.id.to_string());
			revision.update(row.collected_at.to_rfc3339());
			Some(Survey {
				bounds: [
					quantize(row.west),
					quantize(row.south),
					quantize(row.east),
					quantize(row.north),
				],
				from: from.timestamp(),
				through: through.timestamp(),
			})
		})
		.collect::<Vec<_>>();
	(surveyed, hex::encode(&revision.finalize()[..16]))
}

fn surveyed_intervals(shape: &Shape, surveys: &[Survey]) -> Vec<[i64; 2]> {
	let mut minimum = [i32::MAX; 2];
	let mut maximum = [i32::MIN; 2];
	for &[x, y] in shape.paths.iter().flatten() {
		minimum = [minimum[0].min(x), minimum[1].min(y)];
		maximum = [maximum[0].max(x), maximum[1].max(y)];
	}
	let mut ranges = surveys
		.iter()
		.filter_map(|survey| {
			let [west, south, east, north] = survey.bounds;
			let from = shape.from.max(survey.from);
			let until = shape.until.min(survey.through.saturating_add(1));
			(west <= maximum[0]
				&& south <= maximum[1]
				&& east >= minimum[0]
				&& north >= minimum[1]
				&& from < until)
				.then_some([from, until])
		})
		.collect::<Vec<_>>();
	ranges.sort_unstable();
	let mut merged: Vec<[i64; 2]> = Vec::with_capacity(ranges.len());
	for [from, until] in ranges {
		if let Some(last) = merged.last_mut()
			&& from <= last[1]
		{
			last[1] = last[1].max(until);
		} else {
			merged.push([from, until]);
		}
	}
	merged
}

fn quantize(degrees: f64) -> i32 {
	(degrees * COORD_SCALE).round() as i32
}

fn coordinates(line: &LineString<f64>, closed: bool) -> Vec<[i32; 2]> {
	let end = line.0.len().saturating_sub(usize::from(closed));
	line.0[..end]
		.iter()
		.map(|p| [quantize(p.x), quantize(p.y)])
		.collect()
}

fn height(height: Option<f64>, levels: Option<f64>, subtype: &str) -> (Kind, u32) {
	let plausible = |m: &f64| (0.0..=f64::from(MAX_HEIGHT_CM) / 100.0).contains(m) && *m > 0.0;
	let (kind, metres) = if let Some(height) = height.filter(plausible) {
		(Kind::Building, height)
	} else {
		let (storey, fallback) = match subtype {
			"industrial" | "warehouse" | "hangar" => (4.5, 9.0),
			"retail" | "commercial" | "office" => (3.6, 12.0),
			"apartments" | "hotel" | "dormitory" => (3.0, 12.0),
			"garage" | "garages" | "shed" | "hut" => (2.5, 2.8),
			_ => (3.0, 6.0),
		};
		(
			Kind::Estimated,
			levels
				.map(|n| n * storey)
				.filter(plausible)
				.unwrap_or(fallback),
		)
	};
	(kind, (metres * 100.0).round().max(1.0) as u32)
}

fn shapes(row: AtlasFeature) -> Vec<Shape> {
	let subtype = row.subtype.as_deref().unwrap_or_default();
	let (kind, height_cm) = match row.kind.as_str() {
		"building" => height(row.height_m, row.levels, subtype),
		"road" => {
			(
				match subtype.trim_end_matches("_link") {
					"motorway" | "trunk" | "primary" | "secondary" | "tertiary" => Kind::Arterial,
					"residential" | "living_street" | "unclassified" | "service" => Kind::Street,
					_ => Kind::Path,
				},
				0,
			)
		}
		"railway" => (Kind::Rail, 0),
		"barrier" => {
			(
				match subtype {
					"gate" | "lift_gate" | "swing_gate" | "bollard" | "entrance" => Kind::Gate,
					"wall" | "retaining_wall" | "city_wall" => Kind::Wall,
					_ => Kind::Fence,
				},
				0,
			)
		}
		_ => return Vec::new(),
	};
	let from = row.valid_from.timestamp();
	let until = row.valid_to.map_or(i64::MAX, |end| end.timestamp());
	if from >= until {
		return Vec::new();
	}

	let parts = match row.geometry.0 {
		Geometry::Polygon(polygon) if kind.building() => footprint(&polygon).into_iter().collect(),
		Geometry::MultiPolygon(polygons) if kind.building() => {
			polygons.iter().filter_map(footprint).collect()
		}
		Geometry::LineString(line) if !kind.building() => {
			vec![(vec![coordinates(&line, false)], Vec::new())]
		}
		Geometry::MultiLineString(lines) if !kind.building() => {
			vec![(
				lines.iter().map(|line| coordinates(line, false)).collect(),
				Vec::new(),
			)]
		}
		Geometry::Polygon(polygon) if !kind.building() => {
			vec![(vec![coordinates(polygon.exterior(), false)], Vec::new())]
		}
		Geometry::Point(point) if kind == Kind::Gate => {
			vec![(
				vec![vec![[quantize(point.x()), quantize(point.y())]]],
				Vec::new(),
			)]
		}
		_ => Vec::new(),
	};

	parts
		.into_iter()
		.enumerate()
		.filter_map(|(part, (mut paths, roof))| {
			paths.retain(|path| !path.is_empty());
			let mut digest = Sha256::new();
			digest.update(row.version_key.as_bytes());
			digest.update((part as u32).to_le_bytes());
			let id = u64::from_le_bytes(*digest.finalize().first_chunk::<8>()?);
			(!paths.is_empty()).then_some(Shape {
				id,
				kind,
				from,
				until,
				height_cm,
				paths,
				roof,
			})
		})
		.collect()
}

type Footprint = (Vec<Vec<[i32; 2]>>, Vec<u16>);

fn footprint(polygon: &Polygon<f64>) -> Option<Footprint> {
	let paths = std::iter::once(polygon.exterior())
		.chain(polygon.interiors())
		.map(|ring| coordinates(ring, true))
		.collect::<Vec<_>>();
	if paths.iter().any(|path| path.len() < 3) {
		return None;
	}
	let raw = polygon.earcut_triangles_raw();
	let indices = raw
		.triangle_indices
		.into_iter()
		.map(u16::try_from)
		.collect::<Result<Vec<_>, _>>()
		.ok()?;
	(!indices.is_empty()).then_some((paths, indices))
}

fn var(out: &mut Vec<u8>, mut value: u32) {
	while value >= 128 {
		out.push((value as u8 & 127) | 128);
		value >>= 7;
	}

	out.push(value as u8);
}

fn encode_header(surveys: &[Survey], count: usize) -> Vec<u8> {
	let mut data = MAGIC.to_vec();
	var(&mut data, surveys.len() as u32);
	for survey in surveys {
		for coordinate in survey.bounds {
			data.extend(coordinate.to_le_bytes());
		}
		data.extend(survey.from.to_le_bytes());
		data.extend(survey.through.to_le_bytes());
	}

	var(&mut data, count as u32);
	data
}

fn encode_shape(data: &mut Vec<u8>, shape: &Shape) {
	data.extend(shape.id.to_le_bytes());
	data.push(shape.kind as u8);
	data.extend(shape.from.to_le_bytes());
	data.extend(shape.until.to_le_bytes());
	let small = u16::try_from(shape.height_cm).unwrap_or(u16::MAX);
	data.extend(small.to_le_bytes());
	if small == u16::MAX {
		var(data, shape.height_cm);
	}
	var(data, shape.paths.len() as u32);
	for path in &shape.paths {
		var(data, path.len() as u32);
		let mut last = [0_i32; 2];
		for point in path {
			for axis in 0..2 {
				let delta = point[axis].wrapping_sub(last[axis]);
				var(data, ((delta << 1) ^ (delta >> 31)) as u32);
			}
			last = *point;
		}
	}
	if shape.kind.building() {
		var(data, shape.roof.len() as u32);
		for index in &shape.roof {
			var(data, u32::from(*index));
		}
	}
}

#[cfg(test)]
fn encode(tile: &FeatureTile) -> Vec<u8> {
	let mut data = encode_header(&tile.surveys, tile.shapes.len());
	for shape in &tile.shapes {
		encode_shape(&mut data, shape);
	}
	data
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn roofs_with_multiple_courtyards_round_trip() {
		let ring = |west, south, east, north| {
			LineString::from(vec![
				(west, south),
				(east, south),
				(east, north),
				(west, north),
				(west, south),
			])
		};
		let polygon = Polygon::new(
			ring(0.0, 0.0, 0.01, 0.01),
			vec![
				ring(0.001, 0.001, 0.003, 0.003),
				ring(0.006, 0.005, 0.008, 0.008),
			],
		);
		let (paths, roof) = footprint(&polygon).unwrap();
		let points = paths.iter().map(Vec::len).sum::<usize>();
		assert!(roof.len() > 3 * points);
		let tile = FeatureTile {
			surveys: vec![Survey {
				bounds: [0, 0, 100_000, 100_000],
				from: 0,
				through: 10,
			}],
			shapes: vec![Shape {
				id: 0,
				kind: Kind::Building,
				from: 0,
				until: 11,
				height_cm: 300,
				paths,
				roof,
			}],
		};
		assert_eq!(FeatureTile::decode(&encode(&tile)), Some(tile));
	}

	#[test]
	fn wire_round_trip_and_version() {
		let tile = FeatureTile {
			surveys: vec![Survey {
				bounds: [-1, -2, 1, 2],
				from: -4,
				through: 123,
			}],
			shapes: vec![Shape {
				id: 9,
				kind: Kind::Estimated,
				from: -3,
				until: 11,
				height_cm: 82_800,
				paths: vec![vec![[-3200, 14], [20005, -14], [20, 300]]],
				roof: vec![0, 1, 2],
			}],
		};
		let mut bytes = encode(&tile);
		assert_eq!(FeatureTile::decode(&bytes).as_ref(), Some(&tile));
		assert!(FeatureTile::decode(&bytes[..bytes.len() - 1]).is_none());
		bytes[3] = 2;
		assert!(FeatureTile::decode(&bytes).is_none());
	}

	#[test]
	fn estimated_height_prefers_levels_and_is_flagged() {
		assert_eq!(
			height(Some(11.2), Some(3.0), "industrial"),
			(Kind::Building, 1120)
		);
		assert_eq!(
			height(None, Some(3.0), "industrial"),
			(Kind::Estimated, 1350)
		);
		assert_eq!(height(None, None, "industrial"), (Kind::Estimated, 900));
		assert_eq!(
			height(Some(f64::NAN), Some(-3.0), "shed"),
			(Kind::Estimated, 280)
		);
	}
}
