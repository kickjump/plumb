//! Offline native GPU proof for CPU and WGSL tile addressing.

#[path = "../examples/support/mod.rs"]
mod support;

use super::*;
use crate::imagery::EDGE;
use crate::imagery::HEIGHTS;
use crate::imagery::Tile;
use crate::imagery::WIDTHS;

#[test]
fn address_colours_render_at_all_nine_matrix_levels() {
	let Some(gpu) = pollster::block_on(support::Gpu::request()).unwrap() else {
		eprintln!("skipping GIBS atlas test: no compatible native GPU");
		return;
	};
	eprintln!("testing GIBS address mapping on {}", gpu.info.name);

	let solid = |bytes| {
		RgbaImage {
			width: 1,
			height: 1,
			bytes,
		}
	};
	let textures = TextureSet::from_rgba8(
		&gpu.device,
		&gpu.queue,
		solid(&[0, 0, 0, 255]),
		solid(&[0, 0, 0, 255]),
		solid(&[128, 128, 0, 255]),
	)
	.unwrap();
	let target = support::Target::new(&gpu.device, 64, 64);
	let viewpoint = |lat, lon| Viewpoint::nadir(Position::new(lat, lon, 30_000.0));
	let camera = Camera::new(viewpoint(0.0, 0.0), 64, 64);
	let mut globe = Globe::new(
		&gpu.device,
		&gpu.queue,
		support::FORMAT,
		camera,
		1_700_000_000.0,
		&textures,
	);
	if !globe.enable_imagery() {
		eprintln!("skipping GIBS atlas test: 4096 × 4096 textures unavailable");
		return;
	}
	let date = globe.date.unwrap();

	for level in 0..=8u8 {
		let positions = samples(level);
		let (stream, atlas) = globe.imagery.as_mut().unwrap();
		assert!(!stream.has_uploads());
		atlas.update(|_| false);
		atlas.levels = ViewLevels {
			day: level,
			base: level,
			night: 0,
		};

		for (position, channel) in positions {
			let (address, _) = TileAddress::locate(level, position).unwrap();
			let tile = Tile {
				address,
				day: date,
				night: false,
			};
			let mut color = [28, 32 + (address.row() % 50) as u8, 28, 255];
			color[channel] = 220;
			let decoded = Decoded {
				observation: Observation {
					layer: "synthetic GIBS".into(),
					date,
				},
				pixels: color.repeat((EDGE * EDGE) as usize),
			};
			atlas.upload(
				&gpu.queue,
				imagery::composite(tile, Some(decoded), None).unwrap(),
				false,
			);
		}

		assert!(atlas.flush(&gpu.queue));

		for (position, channel) in positions {
			globe.set_viewpoint(viewpoint(position.latitude, position.longitude));
			globe.sun = crate::earth::direction(position.latitude, position.longitude);
			globe.draw(&target.view);
			let image = target.read(&gpu).unwrap();
			let pixel = image.get_pixel(32, 32).0;
			assert!(
				pixel[channel] > pixel[2 - channel] + 60,
				"level {level} {position:?}: {pixel:?}"
			);
			assert!(
				matches!(globe.imagery_at(position), ImagerySource::Daily { level: actual, .. } if actual == level)
			);
		}
	}

	let (_, atlas) = globe.imagery.as_ref().unwrap();
	assert_eq!(atlas.resident_count(), 18);
}

fn samples(level: u8) -> [(Position, usize); 2] {
	let width = WIDTHS[usize::from(level)];
	let height = HEIGHTS[usize::from(level)];
	let span = 288.0 / f64::from(1_u32 << level);
	let row = height / 2;
	let north = 90.0 - f64::from(row) * span;
	let latitude = north.midpoint((north - span).max(-90.0));

	[width - 2, width - 1].map(|column| {
		let west = -180.0 + f64::from(column) * span;
		let longitude = west.midpoint((west + span).min(180.0));
		(
			Position::new(latitude, longitude, 0.0),
			2 * (column % 2) as usize,
		)
	})
}

#[test]
#[expect(
	clippy::too_many_lines,
	reason = "keeps the synthetic globe scene and the sampled shadow measurement together"
)]
fn rendered_building_shadow_reaches_the_predicted_point() {
	use glam::DVec2;
	use glam::DVec3;

	use crate::earth::direction;
	use crate::feature_wire::COORD_SCALE;

	let Some(gpu) = pollster::block_on(support::Gpu::request()).unwrap() else {
		eprintln!("skipping place render test: no compatible native GPU");
		return;
	};
	let at = Position::new(51.92, 4.48, 0.0);
	let time = 1_710_932_400.0;
	let size = 512;
	let camera = Camera::new(
		Viewpoint::nadir(Position {
			altitude: 150.0,
			..at
		}),
		size,
		size,
	);
	let image = |bytes| {
		RgbaImage {
			width: 1,
			height: 1,
			bytes,
		}
	};
	let textures = TextureSet::from_rgba8(
		&gpu.device,
		&gpu.queue,
		image(&[160, 160, 160, 255]),
		image(&[0, 0, 0, 255]),
		image(&[128, 128, 0, 255]),
	)
	.unwrap();
	let mut globe = Globe::new(
		&gpu.device,
		&gpu.queue,
		support::FORMAT,
		camera,
		time,
		&textures,
	);
	let target = support::Target::new(&gpu.device, size, size);
	globe.enable_places();

	let terrain = [128, 0, 0, 255].repeat(256 * 256);
	let up = direction(at.latitude, at.longitude);
	let east = DVec3::Z.cross(up).normalize();
	let north = up.cross(east);
	let anchor = at.to_ecef();
	let square = [(-3.0, -3.0), (3.0, -3.0), (3.0, 3.0), (-3.0, 3.0)].map(|(x, y)| {
		let position = Position::from_ecef(anchor + east * x + north * y).unwrap();
		[
			(position.longitude * COORD_SCALE).round() as i32,
			(position.latitude * COORD_SCALE).round() as i32,
		]
	});
	let mut feature = None;
	for tile in globe.place_requests() {
		if tile.is_terrain() {
			globe.finish_place_tile(tile, crate::PlaceTileData::Terrarium(&terrain));
		} else if feature.is_none() {
			feature = Some(tile);
		}
	}
	globe.draw(&target.view);
	let clear = target.read(&gpu).unwrap();

	let bytes = sample_building(square);
	globe.finish_place_tile(feature.unwrap(), crate::PlaceTileData::Features(&bytes));
	globe.draw(&target.view);
	let shaded = target.read(&gpu).unwrap();

	let sun = crate::sun_direction(time);
	let horizontal = (up * sun.dot(up) - sun).normalize();
	let bearing = horizontal
		.dot(east)
		.atan2(horizontal.dot(north))
		.to_degrees()
		.rem_euclid(360.0);
	let height = 24.0;
	let length = height / sun.dot(up).asin().tan();
	let span = 3.0 / horizontal.dot(east).abs().max(horizontal.dot(north).abs());
	let across = horizontal.cross(up);
	let probe = |distance, offset| {
		let location =
			Position::from_ecef(anchor + horizontal * distance + across * offset).unwrap();
		let pixel = globe
			.camera()
			.project(Position {
				altitude: 0.0,
				..location
			})
			.unwrap();
		let DVec2 { x, y } = pixel.round();
		let (x, y) = (x as u32, y as u32);
		let baseline = clear.get_pixel(x, y)[0];
		let actual = shaded.get_pixel(x, y)[0];
		i16::from(baseline) - i16::from(actual)
	};

	let tip = (12..=100)
		.map(f64::from)
		.take_while(|d| *d < 48.0)
		.filter(|&distance| probe(distance, 0.0) > 8)
		.last()
		.expect("a rendered shadow");
	let measured = tip - span;
	let cross_section = length * 0.65;
	let mut outline = (-40..=40)
		.map(|step| f64::from(step) / 4.0)
		.filter(|&offset| probe(cross_section, offset) > 8);
	let left = outline.next().expect("shadow cross-section");
	let right = outline.next_back().expect("shadow cross-section");
	let measured_direction = horizontal * cross_section + across * left.midpoint(right);
	let measured_bearing = measured_direction
		.dot(east)
		.atan2(measured_direction.dot(north))
		.to_degrees()
		.rem_euclid(360.0);
	eprintln!(
		"24.0 m roof: expected {length:.2} m at {bearing:.2}°, raster {measured:.2} m at {measured_bearing:.2}°"
	);
	assert!(
		(measured - length).abs() < 3.0,
		"shadow span {measured:.2} m vs {length:.2} m"
	);
	assert!((measured_bearing - bearing).abs() < 3.0);
	assert!(
		probe(length + span + 4.0, 0.0) < 8,
		"ground beyond the shadow remains lit"
	);
}

fn sample_building(square: [[i32; 2]; 4]) -> Vec<u8> {
	let mut bytes = crate::feature_wire::MAGIC.to_vec();
	bytes.push(1);
	for value in [-1_800_000_000_i32, -900_000_000, 1_800_000_000, 900_000_000] {
		bytes.extend(value.to_le_bytes());
	}
	bytes.extend(0_i64.to_le_bytes());
	bytes.extend(i64::MAX.to_le_bytes());
	bytes.push(1);
	bytes.extend(1_u64.to_le_bytes());
	bytes.push(crate::feature_wire::Kind::Building as u8);
	bytes.extend(0_i64.to_le_bytes());
	bytes.extend(i64::MAX.to_le_bytes());
	bytes.extend(2400_u16.to_le_bytes());
	bytes.extend([1, 4]);
	let mut last = [0_i32; 2];
	for point in square {
		for (coordinate, previous) in point.into_iter().zip(last) {
			let delta = coordinate - previous;
			let mut zigzag = ((delta << 1) ^ (delta >> 31)) as u32;
			while zigzag >= 128 {
				bytes.push(zigzag as u8 | 128);
				zigzag >>= 7;
			}
			bytes.push(zigzag as u8);
		}
		last = point;
	}
	bytes.extend([6, 0, 1, 2, 0, 2, 3]);
	bytes
}
