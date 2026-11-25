//! Registers EPIC discs and compares their display colors with offscreen globe renders.

#[cfg(not(target_arch = "wasm32"))]
mod native {
	use std::error::Error;

	use image::Rgb;
	use image::RgbImage;
	use plumb_globe::Camera;
	use plumb_globe::Position;
	use plumb_globe::Viewpoint;

	const CLASSES: [&str; 5] = ["disc", "clear ocean", "clear land", "cloud", "limb"];

	pub fn run() -> Result<(), Box<dyn Error>> {
		let args = std::env::args().skip(1).collect::<Vec<_>>();
		let [
			photo,
			before,
			after,
			latitude,
			longitude,
			altitude,
			fov,
			sheet,
		] = args.as_slice()
		else {
			return Err("compare <photo.png> <before.png> <after.png> <latitude> <longitude> <altitude-km> <vertical-fov> <sheet.png>".into());
		};
		let photo = image::open(photo)?.into_rgb8();
		let before = image::open(before)?.into_rgb8();
		let after = image::open(after)?.into_rgb8();

		if before.dimensions() != after.dimensions() {
			return Err("renders must have equal dimensions".into());
		}

		let (width, height) = before.dimensions();
		let camera = Camera::new(
			Viewpoint {
				field_of_view: fov.parse()?,
				..Viewpoint::nadir(Position::new(
					latitude.parse()?,
					longitude.parse()?,
					altitude.parse::<f64>()? * 1000.0,
				))
			},
			width,
			height,
		);
		let surface = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
			.join("../../assets/generated/globe/standard/surface.png");
		let surface = image::open(surface)?.into_rgb8();
		let registered = register(&photo, &before)?;
		let output = compare(&camera, &surface, &registered, &before, &after)?;

		let mut combined = RgbImage::new(3 * width, height);
		for (column, image) in [&registered, &before, &after].into_iter().enumerate() {
			image::imageops::replace(&mut combined, image, i64::from(width) * column as i64, 0);
		}
		combined.save(sheet)?;
		output.print();
		Ok(())
	}

	#[derive(Clone, Copy)]
	struct Disc {
		centre: [f64; 2],
		radius: [f64; 2],
	}

	impl Disc {
		fn fit(image: &RgbImage) -> Result<Self, Box<dyn Error>> {
			let (width, height) = image.dimensions();
			let lit = |x, y| image.get_pixel(x, y).0.into_iter().max().unwrap_or(0) > 18;
			let bounds = |v: Vec<u32>| {
				v.first()
					.zip(v.last())
					.map(|(&a, &bottom)| (f64::from(a), f64::from(bottom)))
			};
			let (left, right) = bounds(
				(0..width)
					.filter(|&x| {
						(height / 3..2 * height / 3)
							.step_by(4)
							.filter(|&y| lit(x, y))
							.count()
							> 4
					})
					.collect(),
			)
			.ok_or("could not fit disc width")?;
			let (top, bottom) = bounds(
				(0..height)
					.filter(|&y| {
						(width / 3..2 * width / 3)
							.step_by(4)
							.filter(|&x| lit(x, y))
							.count()
							> 4
					})
					.collect(),
			)
			.ok_or("could not fit disc height")?;
			Ok(Self {
				centre: [left.midpoint(right), top.midpoint(bottom)],
				radius: [(right - left) * 0.5, (bottom - top) * 0.5],
			})
		}

		fn normalized(self, x: u32, y: u32) -> [f64; 2] {
			[
				(f64::from(x) - self.centre[0]) / self.radius[0],
				(f64::from(y) - self.centre[1]) / self.radius[1],
			]
		}
	}

	fn register(photo: &RgbImage, render: &RgbImage) -> Result<RgbImage, Box<dyn Error>> {
		let reference = Disc::fit(photo)?;
		let target = Disc::fit(render)?;
		Ok(RgbImage::from_fn(
			render.width(),
			render.height(),
			|x, y| {
				let [u, v] = target.normalized(x, y);
				let [sx, sy] = [
					u.mul_add(reference.radius[0], reference.centre[0]),
					v.mul_add(reference.radius[1], reference.centre[1]),
				];

				if sx < 0.0
					|| sy < 0.0
					|| sx >= f64::from(photo.width() - 1)
					|| sy >= f64::from(photo.height() - 1)
				{
					return Rgb([0; 3]);
				}

				image::imageops::interpolate_bilinear(photo, sx as f32, sy as f32)
					.unwrap_or(Rgb([0; 3]))
			},
		))
	}

	#[derive(Default)]
	struct Metrics {
		counts: [u32; 5],
		delta: [[f64; 5]; 2],
		light: [Vec<f64>; 3],
	}

	impl Metrics {
		fn print(mut self) {
			for (i, class) in CLASSES.iter().enumerate() {
				let n = self.counts[i];
				println!(
					"{class:11} {n:7}  {:5.2} → {:5.2}",
					self.delta[0][i] / f64::from(n),
					self.delta[1][i] / f64::from(n)
				);
			}

			for (name, values) in ["Photo", "Before", "After"].iter().zip(&mut self.light) {
				values.sort_unstable_by(f64::total_cmp);
				let [lo, mid, hi] = [0.05, 0.50, 0.95]
					.map(|p| values[((values.len() - 1) as f64 * p).round() as usize]);
				println!("{name:7} Y p05/p50/p95  {lo:.4} {mid:.4} {hi:.4}");
			}
		}
	}

	fn compare(
		camera: &Camera,
		surface: &RgbImage,
		photo: &RgbImage,
		before: &RgbImage,
		after: &RgbImage,
	) -> Result<Metrics, Box<dyn Error>> {
		let disc = Disc::fit(before)?;
		let mut metrics = Metrics::default();

		for (x, y, pixel) in photo.enumerate_pixels() {
			let [u, v] = disc.normalized(x, y);
			let radius = u.hypot(v);
			if radius > 1.0 || x % 2 != 0 || y % 2 != 0 {
				continue;
			}

			let channels = [*pixel, *before.get_pixel(x, y), *after.get_pixel(x, y)].map(color);
			let [(reference, y_photo), (old, y_before), (new, y_after)] = channels;
			let delta = [ciede(reference, old), ciede(reference, new)];
			let class = if radius >= 0.92 {
				Some(4)
			} else {
				camera
					.unproject(glam::DVec2::new(f64::from(x) + 0.5, f64::from(y) + 0.5))
					.and_then(|position| scene_class(surface, position, reference, y_photo))
			};

			for i in [Some(0), class].into_iter().flatten() {
				metrics.counts[i] += 1;
				for (values, distance) in metrics.delta.iter_mut().zip(delta) {
					values[i] += distance;
				}
			}

			for (values, luminance) in metrics.light.iter_mut().zip([y_photo, y_before, y_after]) {
				values.push(luminance);
			}
		}

		if metrics.counts[0] == 0 {
			return Err("no registered disc pixels".into());
		}
		Ok(metrics)
	}

	fn scene_class(surface: &RgbImage, position: Position, lab: [f64; 3], y: f64) -> Option<usize> {
		let u = (position.longitude + 180.0).rem_euclid(360.0) / 360.0;
		let v = (90.0 - position.latitude) / 180.0;
		let water = surface.get_pixel(
			(u * f64::from(surface.width())) as u32,
			((v * f64::from(surface.height())) as u32).min(surface.height() - 1),
		)[2];
		let chroma = lab[1].hypot(lab[2]);

		if y > 0.23 && chroma < 17.0 {
			Some(3)
		} else if water > 240 && y < 0.085 && lab[2] < -3.0 {
			Some(1)
		} else if water < 15 && y < 0.19 && chroma > 8.0 && lab[2] > 0.0 {
			Some(2)
		} else {
			None
		}
	}

	#[allow(clippy::many_single_char_names)]
	fn color(rgb: Rgb<u8>) -> ([f64; 3], f64) {
		let [r, g, b] = rgb.0.map(|channel| {
			let value = f64::from(channel) / 255.0;
			if value < 0.04045 {
				value / 12.92
			} else {
				((value + 0.055) / 1.055).powf(2.4)
			}
		});
		let x = 0.412_456_4 * r + 0.357_576_1 * g + 0.180_437_5 * b;
		let y = 0.212_672_9 * r + 0.715_152_2 * g + 0.072_175 * b;
		let z = 0.019_333_9 * r + 0.119_192 * g + 0.950_304_1 * b;
		let [fx, fy, fz] = [x / 0.95047, y, z / 1.08883].map(|t| {
			let d = 6.0_f64 / 29.0;
			if t > d.powi(3) {
				t.cbrt()
			} else {
				t / (3.0 * d * d) + 4.0 / 29.0
			}
		});
		([116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz)], y)
	}

	// Sharma, Wu and Dalal, Color Research & Application 30(1), 2005.
	fn ciede([l1, a1, b1]: [f64; 3], [l2, a2, b2]: [f64; 3]) -> f64 {
		let chroma_term =
			|chroma: f64| (chroma.powi(7) / (chroma.powi(7) + 25.0_f64.powi(7))).sqrt();
		let gain = 1.0 + 0.5 * (1.0 - chroma_term(a1.hypot(b1).midpoint(a2.hypot(b2))));
		let [c1, c2] = [(gain * a1).hypot(b1), (gain * a2).hypot(b2)];
		let [h1, h2] =
			[b1.atan2(gain * a1), b2.atan2(gain * a2)].map(|h| h.to_degrees().rem_euclid(360.0));
		let achromatic = c1 * c2 == 0.0;
		let difference = h2 - h1;
		let delta_h = if achromatic {
			0.0
		} else if difference.abs() <= 180.0 {
			difference
		} else {
			difference - difference.signum() * 360.0
		};
		let h = if achromatic {
			h1 + h2
		} else {
			(h1 + delta_h * 0.5).rem_euclid(360.0)
		};
		let c = c1.midpoint(c2);
		let l = l1.midpoint(l2) - 50.0;
		let cos = |degrees: f64| degrees.to_radians().cos();
		let t = 1.0 - 0.17 * cos(h - 30.0) + 0.24 * cos(2.0 * h) + 0.32 * cos(3.0 * h + 6.0)
			- 0.20 * cos(4.0 * h - 63.0);
		let light = (l2 - l1) / (1.0 + 0.015 * l * l / (20.0 + l * l).sqrt());
		let chroma = (c2 - c1) / (1.0 + 0.045 * c);
		let hue =
			2.0 * (c1 * c2).sqrt() * (0.5 * delta_h).to_radians().sin() / (1.0 + 0.015 * c * t);
		let rotation = -2.0
			* chroma_term(c)
			* (60.0 * (-((h - 275.0) / 25.0).powi(2)).exp())
				.to_radians()
				.sin();
		(light * light + chroma * chroma + hue * hue + rotation * chroma * hue).sqrt()
	}

	#[test]
	fn agrees_with_published_ciede2000_pairs() {
		for (a, b, expected) in [
			([50.0, 2.6772, -79.7751], [50.0, 0.0, -82.7485], 2.0425),
			([50.0, 3.1571, -77.2803], [50.0, 0.0, -82.7485], 2.8615),
			([50.0, 0.0, 0.0], [50.0, -1.0, 2.0], 2.3669),
		] {
			assert!((ciede(a, b) - expected).abs() < 0.00005);
			assert!((ciede(b, a) - expected).abs() < 0.00005);
		}
	}
}

#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
	native::run()
}

#[cfg(target_arch = "wasm32")]
fn main() {}
