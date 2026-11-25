//! Materializes drawing tiles from completed OpenStreetMap history collections.

use geo::TriangulateEarcut;
use leptoskit_db::Db;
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
use crate::feature_wire::Shape;
use crate::feature_wire::Survey;
use crate::ingest::LAYER_OSM_HISTORY;
use crate::ingest::SOURCE_OSM_OVERPASS;
use crate::ingest::StoreTileParams;
use crate::ingest::store_tile;
use crate::schema::AtlasCoverage;
use crate::schema::AtlasFeature;
use crate::schema::AtlasTile;

/// Resolves the current drawing tile at an XYZ address, building it on cache miss.
/// Returns `None` when the tile intersects no completed collection.
///
/// # Errors
///
/// Returns database errors, invalid addresses, or oversized drawing tiles.
pub async fn feature_tile(db: &Db, address: XyzTile) -> Result<Option<AtlasTile>, String> {
	if address.z != FEATURE_ZOOM || address.x >= 1 << address.z || address.y >= 1 << address.z {
		return Err("invalid feature tile address".to_owned());
	}

	let bounds = xyz_tile_bounds(address);
	let area = bounds.to_geography_polygon();
	let coverage = AtlasCoverage::query()
		.filter(|row| {
			row.source_slug.eq(SOURCE_OSM_OVERPASS.to_owned())
				& row.layer.eq(LAYER_OSM_HISTORY.to_owned())
				& row.status.eq("complete".to_owned())
				& row.area.intersects(&area)
		})
		.order_by(|row| row.collected_at.desc())
		.order_by(|row| row.id.asc())
		.all(db)
		.await
		.map_err(|err| err.to_string())?;
	let (surveyed, revision) = survey_metadata(&coverage);
	let Some(latest) = coverage.first().filter(|_| !surveyed.is_empty()) else {
		return Ok(None);
	};
	let (z, x, y) = (i32::from(address.z), address.x as i32, address.y as i32);
	if let Some(cached) = AtlasTile::query()
		.filter(|row| {
			row.layer.eq(FEATURE_LAYER.to_owned())
				& row.z.eq(z)
				& row.x.eq(x)
				& row.y.eq(y)
				& row.time_key.ilike(&format!("{revision}%"))
		})
		.first(db)
		.await
		.map_err(|err| err.to_string())?
	{
		return Ok(Some(cached));
	}

	let rows = AtlasFeature::query()
		.filter(|row| {
			row.source_slug.eq(SOURCE_OSM_OVERPASS.to_owned())
				& row
					.kind
					.in_list(["building", "road", "railway", "barrier"].map(str::to_owned))
				& row.geometry.intersects(&area)
		})
		.order_by(|row| row.version_key.asc())
		.all(db)
		.await
		.map_err(|err| err.to_string())?;
	let shapes = rows
		.into_iter()
		.flat_map(shapes)
		.flat_map(|shape| surveyed_shapes(shape, &surveyed))
		.collect();
	let tile = FeatureTile {
		surveys: surveyed,
		shapes,
	};
	let data = encode(&tile);
	if data.len() > 8 * 1024 * 1024 {
		return Err("feature tile exceeds eight MiB".to_owned());
	}
	let time_key = format!("{revision}{}", hex::encode(&Sha256::digest(&data)[..16]));
	store_tile(
		db,
		latest.source_id,
		SOURCE_OSM_OVERPASS,
		StoreTileParams {
			layer: FEATURE_LAYER.to_owned(),
			time_key,
			z,
			x,
			y,
			format: "plf".to_owned(),
			content_type: "application/octet-stream".to_owned(),
			acquired_at: latest.collected_at,
			actual_layer: None,
			actual_time: None,
			data,
		},
	)
	.await
	.map(Some)
}

fn survey_metadata(coverage: &[AtlasCoverage]) -> (Vec<Survey>, String) {
	let mut revision = Sha256::new();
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

fn surveyed_shapes(shape: Shape, surveys: &[Survey]) -> Vec<Shape> {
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
	let Some([from, until]) = merged.pop() else {
		return Vec::new();
	};
	let mut pieces = merged
		.into_iter()
		.map(|[from, until]| {
			Shape {
				from,
				until,
				..shape.clone()
			}
		})
		.collect::<Vec<_>>();
	pieces.push(Shape {
		from,
		until,
		..shape
	});
	pieces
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
	let positive = |m: &f64| m.is_finite() && *m > 0.0;
	let (kind, metres) = if let Some(height) = height.filter(positive) {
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
			levels.filter(positive).map_or(fallback, |n| n * storey),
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

fn encode(tile: &FeatureTile) -> Vec<u8> {
	let mut data = MAGIC.to_vec();
	var(&mut data, tile.surveys.len() as u32);
	for survey in &tile.surveys {
		for coordinate in survey.bounds {
			data.extend(coordinate.to_le_bytes());
		}
		data.extend(survey.from.to_le_bytes());
		data.extend(survey.through.to_le_bytes());
	}

	var(&mut data, tile.shapes.len() as u32);
	for shape in &tile.shapes {
		data.extend(shape.id.to_le_bytes());
		data.push(shape.kind as u8);
		data.extend(shape.from.to_le_bytes());
		data.extend(shape.until.to_le_bytes());
		let small = u16::try_from(shape.height_cm).unwrap_or(u16::MAX);
		data.extend(small.to_le_bytes());
		if small == u16::MAX {
			var(&mut data, shape.height_cm);
		}
		var(&mut data, shape.paths.len() as u32);
		for path in &shape.paths {
			var(&mut data, path.len() as u32);
			let mut last = [0_i32; 2];
			for point in path {
				for axis in 0..2 {
					let delta = point[axis].wrapping_sub(last[axis]);
					var(&mut data, ((delta << 1) ^ (delta >> 31)) as u32);
				}
				last = *point;
			}
		}
		if shape.kind.building() {
			var(&mut data, shape.roof.len() as u32);
			for index in &shape.roof {
				var(&mut data, u32::from(*index));
			}
		}
	}
	data
}

#[cfg(test)]
mod tests {
	use super::*;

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
