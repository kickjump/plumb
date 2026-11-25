//! The dependency-free feature tile wire format shared with the globe.

/// Address zoom for feature tiles.
pub const FEATURE_ZOOM: u8 = 13;
/// Stored layer for this revision of the wire format.
pub const FEATURE_LAYER: &str = "features-v1";
/// Header magic and major version.
pub const MAGIC: [u8; 4] = *b"PLF\x01";
/// Degrees per coordinate unit.
pub const COORD_SCALE: f64 = 10_000_000.0;
/// Maximum network payload in bytes.
pub const MAX_TILE_BYTES: usize = 8 * 1024 * 1024;
/// Whether a streamed payload can accept this many additional bytes.
pub const fn fits_tile_bytes(received: usize, chunk: usize) -> bool {
	received <= MAX_TILE_BYTES && chunk <= MAX_TILE_BYTES - received
}

/// Maximum completed coverage rectangles in one tile.
pub const MAX_SURVEYS: usize = 48;
/// Maximum physical height in centimetres.
pub const MAX_HEIGHT_CM: u32 = 3_276_800;
/// Maximum individual shapes in one tile.
pub const MAX_SHAPES: usize = 24_000;
/// Maximum points in a single shape.
pub const MAX_POINTS: usize = 65_536;
/// Maximum rings or strokes in a single shape.
pub const MAX_PATHS: usize = 256;
/// Maximum space occupied by one drawable mesh.
pub const GEOMETRY_BUDGET: usize = 24 * 1024 * 1024;
/// Bytes for each GPU vertex, including its validity interval.
pub const VERTEX_BYTES: usize = 44;
/// Maximum subdivisions in one line segment.
pub const MAX_PIECES: usize = 2048;
const QUAD_BYTES: usize = 4 * VERTEX_BYTES + 6 * size_of::<u32>();

/// Collected rectangle and inclusive survey endpoints.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Survey {
	/// West, south, east and north, in coordinate units.
	pub bounds: [i32; 4],
	/// First collected UTC Unix second.
	pub from: i64,
	/// Last collected UTC Unix second.
	pub through: i64,
}

/// What a row draws, in wire order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Kind {
	/// Building with a surveyed or tagged height.
	Building = 0,
	/// Building with an inferred height.
	Estimated = 1,
	/// Minor road or path.
	Path = 2,
	/// Local street.
	Street = 3,
	/// Major road.
	Arterial = 4,
	/// Railway.
	Rail = 5,
	/// Fence or similar barrier.
	Fence = 6,
	/// Gate, bollard or entrance.
	Gate = 7,
	/// Solid wall.
	Wall = 8,
}

impl Kind {
	/// Whether rings and triangles describe a building footprint.
	pub const fn building(self) -> bool {
		matches!(self, Self::Building | Self::Estimated)
	}

	fn parse(value: u8) -> Option<Self> {
		[
			Self::Building,
			Self::Estimated,
			Self::Path,
			Self::Street,
			Self::Arterial,
			Self::Rail,
			Self::Fence,
			Self::Gate,
			Self::Wall,
		]
		.get(usize::from(value))
		.copied()
	}
}

/// A polygon (including any holes), line, or gate position.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shape {
	/// Identifier for duplicate geometry returned on neighbouring tiles.
	pub id: u64,
	/// Graphic class.
	pub kind: Kind,
	/// Inclusive UTC Unix second.
	pub from: i64,
	/// Exclusive UTC Unix second, or `i64::MAX` for an open interval.
	pub until: i64,
	/// Building height in centimetres. Zero for linear or point features.
	pub height_cm: u32,
	/// Paths in longitude–latitude coordinate units. No repeated closing vertex for rings.
	pub paths: Vec<Vec<[i32; 2]>>,
	/// Roof indices into the concatenated rings, in groups of three.
	pub roof: Vec<u16>,
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn interval_start_is_inclusive_and_end_is_exclusive() {
		let shape = Shape {
			id: 0,
			kind: Kind::Gate,
			from: 11,
			until: 17,
			height_cm: 0,
			paths: vec![vec![[0, 0]]],
			roof: Vec::new(),
		};
		assert!(!shape.exists_at(10));
		assert!(shape.exists_at(11));
		assert!(shape.exists_at(16));
		assert!(!shape.exists_at(17));
	}
}

impl Shape {
	/// Tests the record's half-open validity interval.
	pub fn exists_at(&self, second: i64) -> bool {
		self.from <= second && (second < self.until || self.until == i64::MAX)
	}
}

/// Feature records and the spatial/temporal coverage of their source.
#[derive(Debug, PartialEq, Eq)]
pub struct FeatureTile {
	/// Completed surveys of this area.
	pub surveys: Vec<Survey>,
	/// Shapes from every collected date.
	pub shapes: Vec<Shape>,
}

impl FeatureTile {
	/// Decodes a v1 tile. Rejects oversized, unsupported and malformed payloads.
	pub fn decode(bytes: &[u8]) -> Option<Self> {
		if !fits_tile_bytes(0, bytes.len()) {
			return None;
		}

		let mut input = Input(bytes.strip_prefix(&MAGIC)?);
		let surveys = input.list(MAX_SURVEYS, 32, |input| {
			let bounds = [
				input.fixed()?,
				input.fixed()?,
				input.fixed()?,
				input.fixed()?,
			];
			let from = input.fixed()?;
			let through = input.fixed()?;
			(bounds[0] >= -1_800_000_000
				&& bounds[2] <= 1_800_000_000
				&& bounds[1] >= -900_000_000
				&& bounds[3] <= 900_000_000
				&& bounds[0] <= bounds[2]
				&& bounds[1] <= bounds[3]
				&& from <= through)
				.then_some(Survey {
					bounds,
					from,
					through,
				})
		})?;
		let mut budget = GEOMETRY_BUDGET;
		let shapes = input.list(MAX_SHAPES, 30, |input| Shape::decode(input, &mut budget))?;
		(input.0.is_empty() && !surveys.is_empty()).then_some(Self { surveys, shapes })
	}
}

impl Shape {
	fn decode(input: &mut Input<'_>, budget: &mut usize) -> Option<Self> {
		let id = input.fixed()?;
		let kind = Kind::parse(input.fixed()?)?;
		let from = input.fixed()?;
		let until = input.fixed()?;
		let height: u16 = input.fixed()?;
		let height_cm = if height == u16::MAX {
			input.var()?
		} else {
			u32::from(height)
		};
		if from >= until
			|| if kind.building() {
				!(1..=MAX_HEIGHT_CM).contains(&height_cm)
			} else {
				height_cm != 0
			} {
			return None;
		}

		let mut count = 0;
		let paths = input.list(MAX_PATHS, 3, |input| {
			let mut last = [0_i32; 2];
			let mut first = true;
			let path = input.list(MAX_POINTS - count, 2, |input| {
				let previous = last;
				for coordinate in &mut last {
					let value = input.var()?;
					let delta = (value >> 1) as i32 ^ -((value & 1) as i32);
					*coordinate = coordinate.wrapping_add(delta);
				}
				if last[0].abs_diff(0) > 1_800_000_000 || last[1].abs_diff(0) > 900_000_000 {
					return None;
				}

				let cost = if kind.building() {
					VERTEX_BYTES + QUAD_BYTES
				} else if first {
					2 * QUAD_BYTES
				} else {
					segment_upper_bound(previous, last) * QUAD_BYTES
				};
				*budget = budget.checked_sub(cost)?;
				first = false;
				Some(last)
			})?;
			let minimum = if kind.building() {
				3
			} else if kind == Kind::Gate {
				1
			} else {
				2
			};
			if path.len() < minimum {
				return None;
			}
			count += path.len();
			Some(path)
		})?;
		let roof = if kind.building() {
			// Triangulating an n-vertex polygon with h holes takes at most
			// n + 2h - 2 triangles. The first path is the exterior.
			let max_triangles = (count + 2 * paths.len()).checked_sub(4)?;
			let indices = input.list(3 * max_triangles, 1, |input| {
				let index = u16::try_from(input.var()?).ok()?;
				*budget = budget.checked_sub(size_of::<u32>())?;
				(usize::from(index) < count).then_some(index)
			})?;
			let (triangles, rest) = indices.as_chunks::<3>();
			if triangles.is_empty()
				|| !rest.is_empty()
				|| triangles.iter().any(|[a, b, c]| a == b || b == c || a == c)
			{
				return None;
			}
			indices
		} else {
			Vec::new()
		};
		(!paths.is_empty()).then_some(Self {
			id,
			kind,
			from,
			until,
			height_cm,
			paths,
			roof,
		})
	}
}

fn segment_upper_bound(a: [i32; 2], b: [i32; 2]) -> usize {
	let longitude = i64::from(a[0].abs_diff(b[0]));
	let horizontal = longitude.min(3_600_000_000 - longitude);
	let vertical = i64::from(a[1].abs_diff(b[1]));
	// 112 km per degree bounds both meridional and equatorial arcs.
	let degrees = (horizontal + vertical) as f64 / COORD_SCALE;
	(degrees.mul_add(112_000.0, 1e-6) / 22.0)
		.ceil()
		.clamp(1.0, MAX_PIECES as f64) as usize
}

struct Input<'a>(&'a [u8]);

trait LittleEndian<const N: usize> {
	fn read(bytes: [u8; N]) -> Self;
}

macro_rules! little_endian {
	($($ty:ty),+) => {$(
		impl LittleEndian<{size_of::<Self>()}> for $ty {
			fn read(bytes: [u8; size_of::<Self>()]) -> Self {
				Self::from_le_bytes(bytes)
			}
		}
	)+};
}

little_endian!(u8, u16, u64, i32, i64);

impl Input<'_> {
	fn fixed<T: LittleEndian<N>, const N: usize>(&mut self) -> Option<T> {
		let (head, rest) = self.0.split_first_chunk::<N>()?;
		self.0 = rest;
		Some(T::read(*head))
	}

	fn var(&mut self) -> Option<u32> {
		let mut value = 0;

		for shift in (0..=28).step_by(7) {
			let byte = self.fixed::<u8, 1>()?;
			if shift == 28 && byte > 15 {
				return None;
			}
			value |= u32::from(byte & 127) << shift;
			if byte < 128 {
				return Some(value);
			}
		}

		None
	}

	fn list<T>(
		&mut self,
		max: usize,
		min_bytes: usize,
		mut read: impl FnMut(&mut Self) -> Option<T>,
	) -> Option<Vec<T>> {
		let count = self.var()? as usize;
		if count > max || count > self.0.len() / min_bytes {
			return None;
		}
		let mut values = Vec::new();
		for _ in 0..count {
			values.push(read(self)?);
		}
		Some(values)
	}
}

#[cfg(test)]
mod decoder_regressions {
	use super::*;

	#[test]
	fn roof_indices_must_form_nondegenerate_triangles() {
		let mut bytes = MAGIC.to_vec();
		bytes.push(1);
		bytes.extend([0; 32]);
		bytes.push(1);
		bytes.extend([0; 17]);
		bytes.extend(1_i64.to_le_bytes());
		bytes.extend(100_u16.to_le_bytes());
		bytes.extend([1, 3, 0, 0, 2, 0, 1, 2, 3]);
		for roof in [[0, 1, 3], [0, 0, 0]] {
			let mut input = bytes.clone();
			input.extend(roof);
			assert!(FeatureTile::decode(&input).is_none(), "{roof:?}");
		}
		bytes.extend([0, 1, 2]);
		assert!(FeatureTile::decode(&bytes).is_some());
	}

	#[test]
	fn invalid_wire_values_are_rejected() {
		for malformed in [
			&[][..],
			b"PLF\x02\x00\x00",
			b"PLF\x01\x80",
			b"PLF\x01\x80\x80\x80\x80\x10",
			b"PLF\x01\xff\xff\xff\xff\x0f",
			b"PLF\x01\x00\x00",
		] {
			assert!(FeatureTile::decode(malformed).is_none(), "{malformed:?}");
		}
		let mut full = MAGIC.to_vec();
		full.push(1);
		full.extend([0; 32]);
		full.push(0);
		assert_eq!(
			FeatureTile::decode(&full).unwrap().shapes,
			Vec::<Shape>::new()
		);
		assert!(FeatureTile::decode(&full[..full.len() - 1]).is_none());
		full.resize(8 * 1024 * 1024, 0);
		assert!(FeatureTile::decode(&full).is_none());
		full.push(0);
		assert!(FeatureTile::decode(&full).is_none());
	}

	#[test]
	fn streamed_length_arithmetic_stays_within_the_budget() {
		assert!(fits_tile_bytes(MAX_TILE_BYTES - 1, 1));
		assert!(!fits_tile_bytes(MAX_TILE_BYTES, 1));
		assert!(!fits_tile_bytes(usize::MAX, 1));
		assert!(!fits_tile_bytes(1, usize::MAX));
	}

	fn line(segments: usize) -> Vec<u8> {
		fn var(bytes: &mut Vec<u8>, mut value: u32) {
			while value >= 128 {
				bytes.push((value as u8 & 127) | 128);
				value >>= 7;
			}
			bytes.push(value as u8);
		}

		let mut bytes = MAGIC.to_vec();
		bytes.extend([1]);
		bytes.extend([0; 32]);
		bytes.extend([1]);
		bytes.extend(0_u64.to_le_bytes());
		bytes.push(Kind::Path as u8);
		bytes.extend(0_i64.to_le_bytes());
		bytes.extend(1_i64.to_le_bytes());
		bytes.extend(0_u16.to_le_bytes());
		bytes.push(1);
		var(&mut bytes, (segments + 1) as u32);
		bytes.extend([0, 0]);
		for segment in 0..segments {
			let delta: i32 = if segment % 2 == 0 {
				10_000_000
			} else {
				-10_000_000
			};
			var(&mut bytes, ((delta << 1) ^ (delta >> 31)) as u32);
			bytes.push(0);
		}
		bytes
	}

	#[test]
	fn decoder_rejects_a_tile_when_expanded_geometry_exceeds_its_budget() {
		let count = (GEOMETRY_BUDGET - 2 * QUAD_BYTES) / (QUAD_BYTES * MAX_PIECES);
		assert!(FeatureTile::decode(&line(count)).is_some());
		assert!(FeatureTile::decode(&line(count + 1)).is_none());
	}

	#[test]
	fn geographic_coordinates_cannot_use_nonfinite_float_encodings() {
		let mut bytes = line(1);
		// First latitude uses zero at byte 68. NaN's bits are outside the latitude domain.
		let float_bits = f32::NAN.to_bits() << 1;
		let bad = [
			(float_bits as u8 & 127) | 128,
			((float_bits >> 7) as u8 & 127) | 128,
			((float_bits >> 14) as u8 & 127) | 128,
			((float_bits >> 21) as u8 & 127) | 128,
			(float_bits >> 28) as u8,
		];
		bytes.splice(68..69, bad);
		assert!(FeatureTile::decode(&bytes).is_none());
	}
}
