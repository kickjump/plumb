//! The dependency-free feature tile wire format shared with the globe.

/// Address zoom for feature tiles.
pub const FEATURE_ZOOM: u8 = 13;
/// Stored layer for this revision of the wire format.
pub const FEATURE_LAYER: &str = "features-v1";
/// Header magic and major version.
pub const MAGIC: [u8; 4] = *b"PLF\x01";
/// Degrees per coordinate unit.
pub const COORD_SCALE: f64 = 10_000_000.0;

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
		self.from <= second && second < self.until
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
		if bytes.len() > 8 * 1024 * 1024 {
			return None;
		}

		let mut input = Input(bytes.strip_prefix(&MAGIC)?);
		let surveys = input.list(|input| {
			let bounds = [
				input.fixed()?,
				input.fixed()?,
				input.fixed()?,
				input.fixed()?,
			];
			let from = input.fixed()?;
			let through = input.fixed()?;
			(bounds[0] <= bounds[2] && bounds[1] <= bounds[3] && from <= through).then_some(
				Survey {
					bounds,
					from,
					through,
				},
			)
		})?;
		let shapes = input.list(Shape::decode)?;
		(input.0.is_empty() && !surveys.is_empty()).then_some(Self { surveys, shapes })
	}
}

impl Shape {
	fn decode(input: &mut Input<'_>) -> Option<Self> {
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
		let paths = input.list(|input| {
			let mut last = [0_i32; 2];
			input.list(|input| {
				for coordinate in &mut last {
					let value = input.var()?;
					let delta = (value >> 1) as i32 ^ -((value & 1) as i32);
					*coordinate = coordinate.wrapping_add(delta);
				}

				(last[0].abs_diff(0) <= 1_800_000_000 && last[1].abs_diff(0) <= 900_000_000)
					.then_some(last)
			})
		})?;
		let roof = if kind.building() {
			let count = paths.iter().map(Vec::len).sum::<usize>();
			let indices = input.list(|input| {
				let index = u16::try_from(input.var()?).ok()?;
				(usize::from(index) < count).then_some(index)
			})?;

			if indices.is_empty() || indices.len() % 3 != 0 || paths.iter().any(|p| p.len() < 3) {
				return None;
			}

			indices
		} else {
			Vec::new()
		};
		(from < until && !paths.is_empty() && paths.iter().all(|p| !p.is_empty())).then_some(Self {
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

	fn list<T>(&mut self, mut read: impl FnMut(&mut Self) -> Option<T>) -> Option<Vec<T>> {
		let count = self.var()? as usize;
		if count > self.0.len() {
			return None;
		}
		(0..count).map(|_| read(self)).collect()
	}
}
