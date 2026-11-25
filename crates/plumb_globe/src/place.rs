//! Host-independent request planning, terrain decoding, and coverage.

use std::cell::Cell;
use std::f64::consts::PI;

use glam::DVec2;

use crate::Camera;
use crate::Position;
use crate::earth::EQUATORIAL_RADIUS;
use crate::feature_wire::COORD_SCALE;
use crate::feature_wire::FEATURE_LAYER;
use crate::feature_wire::FEATURE_ZOOM;
use crate::feature_wire::FeatureTile;
use crate::feature_wire::Kind;
use crate::place_mesh::GRID;
use crate::place_mesh::Mesh;
use crate::place_mesh::Terrain;

pub(crate) const TERRAIN_ZOOM: u8 = 12;
pub(crate) const HEIGHT_EDGE: usize = 256;
pub(crate) const COMPARISON_RECTS: usize = 9 * crate::feature_wire::MAX_SURVEYS * 2;
const FAR_ALTITUDE: f64 = 32_000.0;
const NEAR_ALTITUDE: f64 = 5_000.0;
const MERCATOR_LIMIT: f64 = 85.051_128_779_806_6;
const FADE_SECONDS: f32 = 0.24;

/// Appearance of the near-field place model.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum PlaceStyle {
	/// Untextured geometry on the globe's existing satellite imagery.
	#[default]
	Plain,
	/// Paper ground, inked roofs and hatched shadows.
	Sketch,
}

/// Spatial tile from the atlas's Web Mercator grid.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct PlaceTile {
	z: u8,
	x: u32,
	y: u32,
}

impl PlaceTile {
	/// Returns the atlas HTTP URL for this request.
	pub fn url(self, atlas_base: &str) -> String {
		let base = atlas_base.trim_end_matches('/');
		let Self { z, x, y } = self;
		if z == FEATURE_ZOOM {
			format!("{base}/features/{z}/{x}/{y}")
		} else {
			format!("{base}/tiles/copernicus-glo-30/static/{z}/{x}/{y}.png")
		}
	}

	/// Zoom level of the tile.
	pub const fn zoom(self) -> u8 {
		self.z
	}

	/// Column of the tile.
	pub const fn x(self) -> u32 {
		self.x
	}

	/// Row of the tile.
	pub const fn y(self) -> u32 {
		self.y
	}

	/// Whether the response is a Terrarium PNG instead of a feature payload.
	pub const fn is_terrain(self) -> bool {
		self.z == TERRAIN_ZOOM
	}

	pub(crate) fn point(self, u: f64, v: f64) -> Position {
		Self::from_world(
			DVec2::new(f64::from(self.x) + u, f64::from(self.y) + v),
			self.z,
		)
	}

	pub(crate) fn from_world(uv: DVec2, z: u8) -> Position {
		let side = f64::from(1_u32 << z);
		Position::new(
			(PI * (1.0 - 2.0 * uv.y / side)).sinh().atan().to_degrees(),
			uv.x / side * 360.0 - 180.0,
			0.0,
		)
	}

	pub(crate) fn world(point: Position, z: u8) -> DVec2 {
		let side = f64::from(1_u32 << z);
		let latitude = point.latitude.clamp(-MERCATOR_LIMIT, MERCATOR_LIMIT);
		DVec2::new(
			(point.longitude + 180.0).rem_euclid(360.0) / 360.0 * side,
			(1.0 - latitude.to_radians().tan().asinh() / PI) * 0.5 * side,
		)
	}

	pub(crate) fn locate(uv: DVec2, z: u8) -> Self {
		let side = 1_i32 << z;
		Self {
			z,
			x: (uv.x.floor() as i32).rem_euclid(side) as u32,
			y: (uv.y.floor() as i32).clamp(0, side - 1) as u32,
		}
	}

	pub(crate) fn neighbour(self, x: i32, y: i32) -> Option<Self> {
		let side = 1_i32 << self.z;
		let y = self.y as i32 + y;
		(0..side).contains(&y).then_some(Self {
			z: self.z,
			x: (self.x as i32 + x).rem_euclid(side) as u32,
			y: y as u32,
		})
	}

	pub(crate) fn corner(self) -> DVec2 {
		DVec2::new(f64::from(self.x), f64::from(self.y))
	}
}

/// The decoded response for a requested atlas tile.
#[derive(Clone, Copy, Debug)]
pub enum PlaceTileData<'a> {
	/// Feature tile bytes returned by the atlas.
	Features(&'a [u8]),
	/// A 256 × 256 lossless Terrarium image, decoded to RGBA8 by the host.
	Terrarium(&'a [u8]),
	/// HTTP 404 indicating no collection or no elevation tile.
	Unavailable,
	/// Transport, server, or image decoding error.
	Failed,
}

/// Collection status at a surface position and the globe's selected time.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum FeatureCoverage {
	/// The place layer is disabled or the point is outside the active requests.
	#[default]
	Inactive,
	/// The query has not completed.
	Loading,
	/// A completed collection includes the position and time.
	Surveyed,
	/// No completed collection covers the position or time.
	Unsurveyed,
	/// The request failed or the tile payload was invalid.
	Failed,
}

/// Visible near-field data and provenance at a surface position.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PlaceCoverage {
	/// Collection status at the selected time.
	pub features: FeatureCoverage,
	/// Collection status at the reference time, when a comparison is enabled.
	pub comparison_features: Option<FeatureCoverage>,
	/// A completed collection that covers the current date and position.
	pub current_survey: Option<[i64; 2]>,
	/// Extent of the available collections, as inclusive UTC Unix seconds.
	/// Gaps can occur between the endpoints.
	pub survey_extent: Option<[i64; 2]>,
	/// Atlas layer that supplied the nearby map features.
	pub feature_layer: Option<&'static str>,
	/// Attribution for the nearby map features.
	pub feature_attribution: Option<&'static str>,
	/// Attribution when a terrain raster is available at the point.
	pub terrain_attribution: Option<&'static str>,
	/// Number of estimated heights in the retained scene at the selected time.
	/// The scene can extend beyond the frame.
	pub estimated_buildings: usize,
}

/// Height provenance for an active building at a surface point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlaceHeight {
	/// Extrusion height above the terrain in metres.
	pub metres: f64,
	/// Whether the atlas inferred the height from levels or building type.
	pub estimated: bool,
}

enum Data {
	Pending,
	Features(FeatureTile),
	Terrain(Box<[f32]>),
	Unavailable,
	Failed,
}

pub(crate) struct Place {
	tiles: Vec<(PlaceTile, Data)>,
	pub(crate) style: PlaceStyle,
	current: i64,
	previous: i64,
	fade: f32,
	comparison: Option<i64>,
	estimated: Cell<Option<usize>>,
	pub(crate) dirty: bool,
}

impl Place {
	pub(crate) fn new(second: i64) -> Self {
		Self {
			tiles: Vec::new(),
			style: PlaceStyle::Plain,
			current: second,
			previous: second,
			fade: 1.0,
			comparison: None,
			estimated: Cell::new(None),
			dirty: true,
		}
	}

	pub(crate) fn set_time(&mut self, second: i64) {
		if second != self.current {
			if self.fade >= 0.5 {
				self.previous = self.current;
				self.fade = 0.0;
			}
			self.current = second;
			self.estimated.set(None);
		}
	}

	pub(crate) fn set_comparison(&mut self, second: Option<i64>) {
		self.comparison = second;
	}

	pub(crate) fn animate(&mut self, elapsed: f64) -> bool {
		if self.fade >= 1.0 {
			return false;
		}
		self.fade = (self.fade + elapsed.max(0.0) as f32 / FADE_SECONDS).min(1.0);
		true
	}

	pub(crate) fn fading(&self) -> bool {
		self.fade < 1.0
	}

	pub(crate) fn comparison_rects(&self, bounds: &mut [[f32; 4]; COMPARISON_RECTS]) -> [u32; 2] {
		let Some(reference) = self.comparison else {
			return [0, 0];
		};
		let mut end = 0;
		[self.current, reference].map(|second| {
			let start = end;
			for survey in self.features().flat_map(|(_, tile)| &tile.surveys) {
				if (survey.from..=survey.through).contains(&second) {
					let rect = survey
						.bounds
						.map(|value| (f64::from(value) / COORD_SCALE).to_radians() as f32);
					if !bounds[start..end].contains(&rect) {
						bounds[end] = rect;
						end += 1;
					}
				}
			}
			end as u32
		})
	}

	pub(crate) fn times(&self) -> ([[u32; 2]; 4], f32) {
		(
			[
				time_words(self.current),
				time_words(self.previous),
				time_words(self.comparison.unwrap_or(0)),
				[u32::from(self.comparison.is_some()), 0],
			],
			self.fade,
		)
	}

	pub(crate) fn evict(&mut self) {
		self.tiles.clear();
		self.dirty = true;
		self.estimated.set(None);
	}

	pub(crate) fn retry_failed(&mut self) {
		self.tiles.retain(|(_, data)| !matches!(data, Data::Failed));
	}

	pub(crate) fn opacity(camera: &Camera) -> f32 {
		let t = ((FAR_ALTITUDE - camera.position().altitude) / (FAR_ALTITUDE - NEAR_ALTITUDE))
			.clamp(0.0, 1.0) as f32;
		t * t * (3.0 - 2.0 * t)
	}

	pub(crate) fn focus(camera: &Camera) -> Position {
		camera
			.unproject(camera.focus_pixel())
			.unwrap_or_else(|| camera.position())
	}

	pub(crate) fn requests(&mut self, camera: &Camera, probe: bool) -> Vec<PlaceTile> {
		let visible = Self::opacity(camera) > 0.0;
		let Some(focus) = (visible || probe)
			.then(|| Self::focus(camera))
			.filter(|point| point.latitude.abs() < MERCATOR_LIMIT)
		else {
			self.evict();
			return Vec::new();
		};

		let mut wanted = Vec::with_capacity(18);
		let zooms: &[u8] = if visible {
			&[TERRAIN_ZOOM, FEATURE_ZOOM]
		} else {
			&[TERRAIN_ZOOM]
		};
		for &z in zooms {
			let center = PlaceTile::locate(PlaceTile::world(focus, z), z);
			if !visible {
				wanted.push(center);
				break;
			}
			let mut tiles = Vec::with_capacity(9);
			for (x, y) in [
				(0, 0),
				(-1, 0),
				(1, 0),
				(0, -1),
				(0, 1),
				(-1, -1),
				(1, -1),
				(-1, 1),
				(1, 1),
			] {
				tiles.extend(center.neighbour(x, y));
			}
			wanted.extend(tiles);
		}

		self.tiles.retain(|(tile, data)| {
			let keep = wanted.contains(tile);
			if !keep && matches!(data, Data::Features(_) | Data::Terrain(_)) {
				self.dirty = true;
				self.estimated.set(None);
			}
			keep
		});

		let mut requests = Vec::new();
		for tile in wanted {
			if !self.tiles.iter().any(|(known, _)| *known == tile) {
				requests.push(tile);
				self.tiles.push((tile, Data::Pending));
			}
		}

		requests
	}

	pub(crate) fn finish(&mut self, tile: PlaceTile, data: PlaceTileData<'_>) -> bool {
		let Some((_, entry)) = self
			.tiles
			.iter_mut()
			.find(|(key, entry)| *key == tile && matches!(entry, Data::Pending))
		else {
			return false;
		};
		*entry = match data {
			PlaceTileData::Terrarium(bytes) if tile.is_terrain() => {
				heights(bytes).map_or(Data::Failed, Data::Terrain)
			}
			PlaceTileData::Features(bytes) if !tile.is_terrain() => {
				FeatureTile::decode(bytes).map_or(Data::Failed, Data::Features)
			}
			PlaceTileData::Unavailable => Data::Unavailable,
			_ => Data::Failed,
		};
		self.dirty |= matches!(entry, Data::Terrain(_) | Data::Features(_));
		self.estimated.set(None);
		true
	}

	pub(crate) fn wants(&self, tile: PlaceTile) -> bool {
		self.tiles
			.iter()
			.any(|(key, entry)| *key == tile && matches!(entry, Data::Pending))
	}

	pub(crate) fn has_geometry(&self) -> bool {
		self.tiles
			.iter()
			.any(|(_, data)| matches!(data, Data::Features(_) | Data::Terrain(_)))
	}

	pub(crate) fn covers_view(&self, camera: &Camera) -> bool {
		if Self::opacity(camera) < 1.0 {
			return false;
		}
		let viewport = camera.viewport();
		let mut min = DVec2::splat(f64::INFINITY);
		let mut max = DVec2::splat(f64::NEG_INFINITY);
		for corner in [
			DVec2::ZERO,
			DVec2::new(viewport.x, 0.0),
			DVec2::new(0.0, viewport.y),
			viewport,
		] {
			let Some(point) = camera.unproject(corner) else {
				return false;
			};
			let world = PlaceTile::world(point, TERRAIN_ZOOM);
			min = min.min(world);
			max = max.max(world);
		}
		// Reserve neighbouring samples for seamless interpolation, the outer
		// feather, and the slightly shifted footprint from below-datum relief.
		let start = (min - 0.2).floor();
		let end = (max + 0.2).floor();
		if start.y < 0.0
			|| end.y >= f64::from(1_u32 << TERRAIN_ZOOM)
			|| (end - start).max_element() > 2.0
		{
			return false;
		}
		for y in start.y as i32..=end.y as i32 {
			for x in start.x as i32..=end.x as i32 {
				let tile = PlaceTile::locate(DVec2::new(f64::from(x), f64::from(y)), TERRAIN_ZOOM);
				if !self
					.tiles
					.iter()
					.any(|(key, data)| *key == tile && matches!(data, Data::Terrain(_)))
				{
					return false;
				}
			}
		}
		true
	}

	pub(crate) fn mesh(&self, origin: Position, low_quality: bool) -> Mesh {
		let terrain = Terrain::new(self.terrain(), if low_quality { GRID / 2 } else { GRID });
		Mesh::build(origin, &terrain, self.features())
	}

	fn terrain(&self) -> impl Iterator<Item = (PlaceTile, &[f32])> + '_ {
		self.tiles.iter().filter_map(|(key, data)| {
			match data {
				Data::Terrain(values) => Some((*key, values.as_ref())),
				_ => None,
			}
		})
	}

	pub(crate) fn terrain_elevation(&self, position: Position) -> Option<f64> {
		self.terrain_at(PlaceTile::world(position, TERRAIN_ZOOM))
	}

	pub(crate) fn terrain_envelope(&self, position: Position) -> (f64, f64) {
		let world = PlaceTile::world(position, TERRAIN_ZOOM);
		let tile_metres = 2.0 * PI * EQUATORIAL_RADIUS * position.latitude.to_radians().cos()
			/ f64::from(1_u32 << TERRAIN_ZOOM);
		let step = 400.0 / tile_metres.max(1.0);
		let samples = [DVec2::ZERO, DVec2::X, DVec2::NEG_X, DVec2::Y, DVec2::NEG_Y]
			.into_iter()
			.filter_map(|offset| self.terrain_at(world + offset * step));
		let (low, high) = samples
			.fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), height| {
				(low.min(height), high.max(height))
			});
		(high.max(0.0), (high - low).max(0.0))
	}

	fn terrain_at(&self, world: DVec2) -> Option<f64> {
		let tile = PlaceTile::locate(world, TERRAIN_ZOOM);
		let pixel = (world - world.floor()) * HEIGHT_EDGE as f64;
		self.terrain()
			.find(|(key, _)| *key == tile)
			.map(|(_, heights)| {
				f64::from(heights[pixel.y as usize * HEIGHT_EDGE + pixel.x as usize])
			})
	}

	fn features(&self) -> impl Iterator<Item = (PlaceTile, &FeatureTile)> + '_ {
		self.tiles.iter().filter_map(|(key, data)| {
			match data {
				Data::Features(tile) => Some((*key, tile)),
				_ => None,
			}
		})
	}

	pub(crate) fn coverage(&self, camera: &Camera, position: Position) -> PlaceCoverage {
		if Self::opacity(camera) <= 0.0 {
			return PlaceCoverage::default();
		}
		let mut result = PlaceCoverage {
			comparison_features: self.comparison.map(|_| FeatureCoverage::Inactive),
			..PlaceCoverage::default()
		};
		let feature = PlaceTile::locate(PlaceTile::world(position, FEATURE_ZOOM), FEATURE_ZOOM);
		let terrain = PlaceTile::locate(PlaceTile::world(position, TERRAIN_ZOOM), TERRAIN_ZOOM);

		let point = [
			(wrapped_longitude(position.longitude) * COORD_SCALE).round() as i32,
			(position.latitude * COORD_SCALE).round() as i32,
		];
		for (key, data) in &self.tiles {
			if *key == terrain && matches!(data, Data::Terrain(_)) {
				result.terrain_attribution = Some(
					"© DLR e.V. 2010–2014 and © Airbus Defence and Space GmbH 2014–2018 provided under COPERNICUS by the European Union and ESA; all rights reserved.",
				);
			}
			if *key != feature {
				continue;
			}
			result.features = match data {
				Data::Features(tile) => {
					let mut status = FeatureCoverage::Unsurveyed;
					let mut reference_surveyed = false;
					for survey in &tile.surveys {
						let [west, south, east, north] = survey.bounds;
						if (west..=east).contains(&point[0]) && (south..=north).contains(&point[1])
						{
							let extent = result
								.survey_extent
								.get_or_insert([survey.from, survey.through]);
							extent[0] = extent[0].min(survey.from);
							extent[1] = extent[1].max(survey.through);
							if (survey.from..=survey.through).contains(&self.current) {
								status = FeatureCoverage::Surveyed;
								result
									.current_survey
									.get_or_insert([survey.from, survey.through]);
							}
							reference_surveyed |= self.comparison.is_some_and(|second| {
								(survey.from..=survey.through).contains(&second)
							});
						}
					}
					if status == FeatureCoverage::Surveyed {
						result.feature_layer = Some(FEATURE_LAYER);
						result.feature_attribution = Some("© OpenStreetMap contributors");
					}
					if self.comparison.is_some() {
						result.comparison_features = Some(if reference_surveyed {
							FeatureCoverage::Surveyed
						} else {
							FeatureCoverage::Unsurveyed
						});
					}
					status
				}
				Data::Failed => FeatureCoverage::Failed,
				Data::Unavailable => FeatureCoverage::Unsurveyed,
				_ => FeatureCoverage::Loading,
			};
			if self.comparison.is_some() && !matches!(data, Data::Features(_)) {
				result.comparison_features = Some(result.features);
			}
		}

		result.estimated_buildings = self.estimated.get().unwrap_or_else(|| {
			let mut seen = std::collections::HashSet::new();
			let count = self
				.features()
				.flat_map(|(_, tile)| &tile.shapes)
				.filter(|shape| {
					shape.kind == Kind::Estimated
						&& shape.exists_at(self.current)
						&& seen.insert(shape.id)
				})
				.count();
			self.estimated.set(Some(count));
			count
		});
		result
	}

	pub(crate) fn height_at(&self, position: Position) -> Option<PlaceHeight> {
		let point = [
			wrapped_longitude(position.longitude) * COORD_SCALE,
			position.latitude * COORD_SCALE,
		];
		self.features()
			.flat_map(|(_, tile)| &tile.shapes)
			.filter(|shape| {
				shape.kind.building()
					&& shape.exists_at(self.current)
					&& inside(point, &shape.paths[0])
					&& !shape.paths[1..].iter().any(|hole| inside(point, hole))
			})
			.max_by_key(|shape| shape.height_cm)
			.map(|shape| {
				PlaceHeight {
					metres: f64::from(shape.height_cm) * 0.01,
					estimated: shape.kind == Kind::Estimated,
				}
			})
	}
}

pub(crate) const fn time_words(second: i64) -> [u32; 2] {
	// Bias the signed high word so unsigned lexicographic ordering is chronological.
	[((second >> 32) as u32) ^ 0x8000_0000, second as u32]
}

fn wrapped_longitude(longitude: f64) -> f64 {
	(longitude + 180.0).rem_euclid(360.0) - 180.0
}

fn inside([x, y]: [f64; 2], ring: &[[i32; 2]]) -> bool {
	let mut contained = false;
	for (a, b) in ring.iter().zip(ring.iter().cycle().skip(1)) {
		let [ax, ay] = a.map(f64::from);
		let [bx, by] = b.map(f64::from);
		if (ay > y) != (by > y) && x < ((bx - ax) * (y - ay) / (by - ay) + ax) {
			contained = !contained;
		}
	}
	contained
}

fn heights(bytes: &[u8]) -> Option<Box<[f32]>> {
	(bytes.len() == HEIGHT_EDGE * HEIGHT_EDGE * 4).then(|| {
		bytes
			.as_chunks::<4>()
			.0
			.iter()
			.map(|rgba| {
				f32::from(rgba[0]) * 256.0 + f32::from(rgba[1]) + f32::from(rgba[2]) / 256.0
					- 32768.0
			})
			.collect()
	})
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn distant_app_view_probes_only_the_terrain_at_its_inset_focus() {
		let focus = Position::new(25.9967, -97.1581, 130_000.0);
		let mut camera = Camera::new(crate::Viewpoint::nadir(focus), 390, 844);
		camera.set_insets(crate::Insets {
			bottom: 480.0,
			..crate::Insets::default()
		});
		let mut place = Place::new(0);
		assert_eq!(place.requests(&camera, false), Vec::<PlaceTile>::new());
		let expected = PlaceTile::locate(PlaceTile::world(focus, TERRAIN_ZOOM), TERRAIN_ZOOM);
		assert_eq!(place.requests(&camera, true), vec![expected]);
	}
}
