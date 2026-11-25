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
