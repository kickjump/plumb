//! WGS84 terrain meshes and camera-relative feature extrusion.

use std::collections::HashSet;

use bytemuck::Pod;
use bytemuck::Zeroable;
use glam::DVec2;
use glam::DVec3;

use crate::EQUATORIAL_RADIUS;
use crate::Position;
use crate::earth::direction;
use crate::feature_wire::COORD_SCALE;
use crate::feature_wire::FeatureTile;
use crate::feature_wire::GEOMETRY_BUDGET;
use crate::feature_wire::Kind;
use crate::feature_wire::MAX_PIECES;
use crate::feature_wire::Shape;
use crate::feature_wire::VERTEX_BYTES;
use crate::place::HEIGHT_EDGE;
use crate::place::PlaceTile;
use crate::place::TERRAIN_ZOOM;
use crate::place::time_words;

pub(crate) const GRID: usize = 128;
const EDGE_FEATHER: f64 = 0.13;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct Vertex {
	local: [f32; 3],
	meters_up: f32,
	interval: [u32; 4],
	material: u32,
	surface_x: f32,
	surface_data: u32,
}

const _: () = assert!(size_of::<Vertex>() == VERTEX_BYTES);

#[derive(Default)]
pub(crate) struct Mesh {
	pub(crate) vertices: Vec<Vertex>,
	pub(crate) indices: Vec<u32>,
	pub(crate) ground_end: u32,
}

pub(crate) struct Terrain<'a> {
	tiles: Vec<(PlaceTile, &'a [f32])>,
	grid: usize,
}

impl<'a> Terrain<'a> {
	pub(crate) fn new(tiles: impl Iterator<Item = (PlaceTile, &'a [f32])>, grid: usize) -> Self {
		Self {
			tiles: tiles.collect(),
			grid,
		}
	}

	fn tile(&self, at: PlaceTile) -> Option<&[f32]> {
		self.tiles
			.iter()
			.find_map(|(tile, data)| (*tile == at).then_some(*data))
	}

	fn vertex_height(&self, uv: DVec2) -> (f64, f64) {
		let edge = HEIGHT_EDGE as f64;
		let pixel = uv * edge - 0.5;
		let origin = pixel.floor();
		let fraction = pixel - origin;
		let metres = |du: f64, dv: f64| {
			let at = origin + DVec2::new(du, dv);
			let tile = PlaceTile::locate((at + 0.5) / edge, TERRAIN_ZOOM);
			let x = (at.x as i64).rem_euclid(HEIGHT_EDGE as i64) as usize;
			let y = (at.y as i64).rem_euclid(HEIGHT_EDGE as i64) as usize;
			self.tile(tile)
				.map(|values| f64::from(values[y * HEIGHT_EDGE + x]))
		};
		let taps = [
			metres(0.0, 0.0),
			metres(1.0, 0.0),
			metres(0.0, 1.0),
			metres(1.0, 1.0),
		];
		let fallback = taps.iter().copied().flatten().next().unwrap_or(0.0);
		let [a, b, c, d] = taps.map(|tap| tap.unwrap_or(fallback));
		let north = (b - a).mul_add(fraction.x, a);
		let south = (d - c).mul_add(fraction.x, c);
		let opacity = self.feather(uv);

		(
			(south - north).mul_add(fraction.y, north) * opacity,
			opacity,
		)
	}

	fn feather(&self, uv: DVec2) -> f64 {
		let tile = PlaceTile::locate(uv, TERRAIN_ZOOM);
		let frac = uv - uv.floor();
		let mut weight: f64 = 1.0;

		for (x, y) in [
			(-1, 0),
			(0, -1),
			(1, 0),
			(0, 1),
			(-1, -1),
			(-1, 1),
			(1, -1),
			(1, 1),
		] {
			if tile
				.neighbour(x, y)
				.and_then(|key| self.tile(key))
				.is_some()
			{
				continue;
			}

			let distance = |axis: i32, t: f64| {
				match axis {
					-1 => t,
					1 => 1.0 - t,
					_ => 0.0,
				}
			};
			let d = distance(x, frac.x).hypot(distance(y, frac.y));
			weight = weight.min(d / EDGE_FEATHER);
		}

		if self.tile(tile).is_none() {
			return 0.0;
		}
		weight * weight * (3.0 - 2.0 * weight)
	}

	fn ground(&self, position: Position) -> f64 {
		let uv = PlaceTile::world(position, TERRAIN_ZOOM) * self.grid as f64;
		let i = uv.floor();
		let fr = uv - i;
		let height = |x, y| {
			self.vertex_height((i + DVec2::new(x, y)) / self.grid as f64)
				.0
		};
		let a = height(0.0, 0.0);
		let d = height(1.0, 1.0);
		let diag = fr.x.min(fr.y);
		if fr.x >= fr.y {
			let b = height(1.0, 0.0);
			(d - b).mul_add(diag, (b - a).mul_add(fr.x, a))
		} else {
			let c = height(0.0, 1.0);
			(d - c).mul_add(diag, (c - a).mul_add(fr.y, a))
		}
	}
}

impl Mesh {
	pub(crate) fn build<'a>(
		origin: Position,
		terrain: &Terrain<'_>,
		features: impl Iterator<Item = (PlaceTile, &'a FeatureTile)>,
	) -> Self {
		let mut mesh = Self::default();
		let origin = origin.to_ecef();
		let features = features.collect::<Vec<_>>();
		for (tile, _) in &terrain.tiles {
			mesh.terrain(*tile, terrain, origin);
		}
		let mut flat = HashSet::new();
		for (tile, _) in &features {
			let middle = tile.point(0.5, 0.5);
			let parent = PlaceTile::locate(PlaceTile::world(middle, TERRAIN_ZOOM), TERRAIN_ZOOM);
			if terrain.tile(parent).is_none() && flat.insert(parent) {
				mesh.terrain(parent, terrain, origin);
			}
		}
		mesh.ground_end = mesh.indices.len() as u32;

		for buildings in [true, false] {
			let mut seen = HashSet::new();
			for (_, tile) in &features {
				for shape in &tile.shapes {
					if shape.kind.building() != buildings
						|| !seen.insert((shape.id, shape.from, shape.until))
					{
						continue;
					}
					let vertices = mesh.vertices.len();
					let indices = mesh.indices.len();
					if !mesh.feature(shape, terrain, origin) {
						mesh.vertices.truncate(vertices);
						mesh.indices.truncate(indices);
						return mesh;
					}
				}
			}
		}

		mesh
	}

	fn terrain(&mut self, tile: PlaceTile, terrain: &Terrain<'_>, origin: DVec3) {
		let base = self.vertices.len() as u32;
		let flat = terrain.tile(tile).is_none();
		let grid = if flat { terrain.grid / 4 } else { terrain.grid };
		let stride = grid as u32 + 1;
		let sample = |x: f64, y: f64| {
			let world = tile.corner() + DVec2::new(x, y) / grid as f64;
			terrain.vertex_height(world)
		};
		let data = if flat {
			vec![(0.0, 0.0); (grid + 3).pow(2)]
		} else {
			let mut data = Vec::with_capacity((grid + 3).pow(2));
			for y in -1..=grid as i32 + 1 {
				for x in -1..=grid as i32 + 1 {
					data.push(sample(f64::from(x), f64::from(y)));
				}
			}
			data
		};
		let scan = grid + 3;

		for y in 0..=grid {
			for x in 0..=grid {
				let offset = DVec2::new(x as f64, y as f64) / grid as f64;
				let world = tile.corner() + offset;
				let mut point = PlaceTile::from_world(world, TERRAIN_ZOOM);
				let i = (y + 1) * scan + x + 1;
				let (height, fade) = data[i];
				let up = direction(point.latitude, point.longitude);
				let east = DVec3::Z.cross(up).normalize();
				let north = up.cross(east);
				let spacing = (std::f64::consts::TAU * EQUATORIAL_RADIUS
					/ f64::from(1_u32 << TERRAIN_ZOOM)
					/ grid as f64)
					* point.latitude.to_radians().cos();
				let slope_e = (data[i + 1].0 - data[i - 1].0) / (2.0 * spacing);
				let slope_n = (data[i - scan].0 - data[i + scan].0) / (2.0 * spacing);
				let normal = (up - east * slope_e - north * slope_n).normalize();
				point.altitude = height;
				self.vertices.push(Vertex {
					local: (point.to_ecef() - origin).as_vec3().to_array(),
					meters_up: 0.0,
					interval: [0; 4],
					material: 0,
					surface_x: fade as f32,
					surface_data: u32::from_le_bytes(
						normal
							.extend(0.0)
							.to_array()
							.map(|v| (v * 127.0).round() as i8 as u8),
					),
				});

				if x < grid && y < grid {
					let nw = base + y as u32 * stride + x as u32;
					let ne = nw + 1;
					let sw = nw + stride;
					let se = sw + 1;
					self.indices.extend([nw, se, ne, nw, sw, se]);
				}
			}
		}
	}

	fn feature(&mut self, shape: &Shape, terrain: &Terrain<'_>, origin: DVec3) -> bool {
		let [start_hi, start_lo] = time_words(shape.from);
		let [end_hi, end_lo] = time_words(shape.until);
		let interval = [start_hi, start_lo, end_hi, end_lo];
		let material = u32::from(shape.kind as u8) + 1;
		let vertex = |ecef: DVec3, elevation: f32| {
			Vertex {
				local: (ecef - origin).as_vec3().to_array(),
				meters_up: elevation,
				interval,
				material,
				surface_x: 1.0,
				surface_data: 0,
			}
		};
		let position = |coordinate: &[i32; 2]| {
			Position::new(
				f64::from(coordinate[1]) / COORD_SCALE,
				f64::from(coordinate[0]) / COORD_SCALE,
				0.0,
			)
		};
		if shape.kind.building() {
			let points = shape.paths.iter().map(Vec::len).sum::<usize>();
			if !self.fits(points * 5, points * 6 + shape.roof.len()) {
				return false;
			}
			let base = self.vertices.len() as u32;
			let mut roof: f64 = f64::NEG_INFINITY;
			let positions = shape
				.paths
				.iter()
				.flatten()
				.map(|coordinate| {
					let mut p = position(coordinate);
					p.altitude = terrain.ground(p);
					roof = roof.max(p.altitude);
					p
				})
				.collect::<Vec<_>>();
			roof += f64::from(shape.height_cm) / 100.0;
			let sample = roof_sample(&positions, &shape.roof);
			let vertex = |ecef, elevation| {
				// Buildings reuse the terrain opacity and normal slots for one roof sample.
				let mut vertex = vertex(ecef, elevation);
				vertex.surface_x = sample[0];
				vertex.surface_data = sample[1].to_bits();
				vertex
			};

			let top = |p: Position| {
				Position {
					altitude: roof,
					..p
				}
				.to_ecef()
			};
			self.vertices
				.extend(positions.iter().map(|p| vertex(top(*p), 2.0)));
			self.indices
				.extend(shape.roof.iter().map(|index| base + u32::from(*index)));

			let mut start = 0;
			for path in &shape.paths {
				let ring = &positions[start..start + path.len()];
				start += path.len();
				for (a, b) in ring.iter().zip(ring.iter().cycle().skip(1)) {
					let bottom = |p: Position| {
						Position {
							altitude: p.altitude - 0.15,
							..p
						}
						.to_ecef()
					};
					self.quad([
						vertex(bottom(*a), 0.0),
						vertex(bottom(*b), 0.0),
						vertex(top(*b), 1.0),
						vertex(top(*a), 1.0),
					]);
				}
			}
		} else {
			for path in &shape.paths {
				if shape.kind == Kind::Gate
					&& let [at] = path.as_slice()
				{
					if !self.fits(8, 12) {
						return false;
					}
					self.gate(position(at), terrain, vertex);
				}

				for pair in path.windows(2) {
					let a = position(&pair[0]);
					let b = position(&pair[1]);
					if !self.segment(a, b, terrain, shape.kind, vertex) {
						return false;
					}
				}
			}
		}
		true
	}

	fn gate(
		&mut self,
		mut p: Position,
		terrain: &Terrain<'_>,
		vertex: impl Fn(DVec3, f32) -> Vertex,
	) {
		p.altitude = terrain.ground(p);
		let center = p.to_ecef();
		let up = direction(p.latitude, p.longitude);
		let east = DVec3::Z.cross(up).normalize_or_zero();
		let north = up.cross(east);
		for offset in [east, north] {
			let a = center - offset * 1.5;
			let b = center + offset * 1.5;
			self.quad([
				vertex(a, 0.0),
				vertex(b, 0.0),
				vertex(b + up * 1.4, 1.0),
				vertex(a + up * 1.4, 1.0),
			]);
		}
	}

	fn segment(
		&mut self,
		a: Position,
		b: Position,
		terrain: &Terrain<'_>,
		kind: Kind,
		vertex: impl Fn(DVec3, f32) -> Vertex,
	) -> bool {
		let from = a.to_ecef();
		let to = b.to_ecef();
		let length = from.distance(to);
		if length < 0.02 {
			return true;
		}
		let pieces = (length / 22.0).ceil() as u32;
		let pieces = pieces.clamp(1, MAX_PIECES as u32);
		if !self.fits(pieces as usize * 4, pieces as usize * 6) {
			return false;
		}
		let point = |i: u32| {
			let from_to = from.lerp(to, f64::from(i) / f64::from(pieces));
			let mut p = Position::from_ecef(from_to).unwrap_or(a);
			p.altitude = terrain.ground(p);
			(p.to_ecef(), direction(p.latitude, p.longitude))
		};
		let half_width = match kind {
			Kind::Path => 0.8,
			Kind::Street => 2.35,
			Kind::Arterial => 4.5,
			Kind::Rail => 1.25,
			_ => 0.0,
		};
		let barrier_height = match kind {
			Kind::Wall => 2.2,
			Kind::Gate => 1.4,
			_ => 1.8,
		};
		let along = (to - from).normalize_or_zero();
		let mut last = point(0);
		for i in 1..=pieces {
			let next = point(i);
			let (a, a_up) = last;
			let (b, b_up) = next;
			let corners = if half_width > 0.0 {
				let ar = along.cross(a_up) * half_width;
				let br = along.cross(b_up) * half_width;
				let lift = |at, up| at + up * 0.32;
				let aa = lift(a, a_up);
				let bb = lift(b, b_up);
				[
					vertex(aa - ar, 0.0),
					vertex(aa + ar, 0.0),
					vertex(bb + br, 0.0),
					vertex(bb - br, 0.0),
				]
			} else {
				[
					vertex(a, 0.0),
					vertex(b, 0.0),
					vertex(b + b_up * barrier_height, 1.0),
					vertex(a + a_up * barrier_height, 1.0),
				]
			};
			self.quad(corners);
			last = next;
		}
		true
	}

	fn fits(&self, vertices: usize, indices: usize) -> bool {
		(self.vertices.len() + vertices) * VERTEX_BYTES
			+ (self.indices.len() + indices) * size_of::<u32>()
			<= GEOMETRY_BUDGET
	}

	fn quad(&mut self, corners: [Vertex; 4]) {
		let base = self.vertices.len() as u32;
		self.vertices.extend(corners);
		self.indices
			.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
	}
}

fn roof_sample(positions: &[Position], indices: &[u16]) -> [f32; 2] {
	let Some(first) = positions.first() else {
		return [0.0; 2];
	};
	let sample = indices.first_chunk::<3>().and_then(|triangle| {
		let [a, b, c] = triangle.map(|index| positions.get(usize::from(index)));
		Some((a?.to_ecef() + b?.to_ecef() + c?.to_ecef()) / 3.0)
	});
	let position = sample.and_then(Position::from_ecef).unwrap_or(*first);
	[
		position.longitude.to_radians() as f32,
		position.latitude.to_radians() as f32,
	]
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn two_terrain_tiles_share_the_same_bilinear_border() {
		let west = PlaceTile::locate(DVec2::new(2000.2, 1500.2), TERRAIN_ZOOM);
		let east = west.neighbour(1, 0).unwrap();
		let low = vec![100.0; HEIGHT_EDGE * HEIGHT_EDGE];
		let high = vec![200.0; HEIGHT_EDGE * HEIGHT_EDGE];
		let terrain = Terrain::new(
			[(west, low.as_slice()), (east, high.as_slice())].into_iter(),
			GRID,
		);
		let border = east.corner() + DVec2::new(0.0, 0.5);
		assert!((terrain.vertex_height(border).0 - 150.0).abs() < 1e-7);
		for epsilon in [-1e-7, 1e-7] {
			assert!((terrain.vertex_height(border + DVec2::X * epsilon).0 - 150.0).abs() < 0.01);
		}
		assert!(
			terrain
				.vertex_height(west.corner() + DVec2::new(0.0, 0.5))
				.0
				.abs()
				< 1e-7
		);
	}
}
