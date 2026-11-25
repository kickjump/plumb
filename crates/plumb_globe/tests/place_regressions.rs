//! Native place rendering and tile lifecycle regressions.
#![cfg(not(target_arch = "wasm32"))]

#[path = "../examples/support/mod.rs"]
mod support;

use plumb_globe::Camera;
use plumb_globe::FeatureCoverage;
use plumb_globe::Globe;
use plumb_globe::PlaceStyle;
use plumb_globe::PlaceTile;
use plumb_globe::PlaceTileData;
use plumb_globe::Position;
use plumb_globe::RgbaImage;
use plumb_globe::TextureSet;
use plumb_globe::Viewpoint;

const ROTTERDAM: Position = Position::new(51.92, 4.48, 150.0);
const DAY: i64 = 1_710_932_400;
const SIZE: u32 = 64;

struct Scene {
	gpu: support::Gpu,
	target: support::Target,
	globe: Globe,
}

impl Scene {
	fn new(at: Position, second: i64) -> Option<Self> {
		let gpu = pollster::block_on(support::Gpu::request()).unwrap()?;
		eprintln!("Place render adapter: {}", gpu.info.name);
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
			solid(&[180, 180, 180, 255]),
			solid(&[0, 0, 0, 255]),
			solid(&[128, 128, 0, 255]),
		)
		.unwrap();
		let camera = Camera::new(Viewpoint::nadir(at), SIZE, SIZE);
		let globe = Globe::new(
			&gpu.device,
			&gpu.queue,
			support::FORMAT,
			camera,
			second as f64,
			&textures,
		);
		let target = support::Target::new(&gpu.device, SIZE, SIZE);
		Some(Self { gpu, target, globe })
	}

	fn load_ground(&mut self, height: i16) -> Option<PlaceTile> {
		let [r, g] = (i32::from(height) + 32_768).to_be_bytes()[2..]
			.try_into()
			.unwrap();
		let terrain = [r, g, 0, 255].repeat(256 * 256);
		let mut center = None;
		for tile in self.globe.place_requests() {
			if tile.is_terrain() {
				self.globe
					.finish_place_tile(tile, PlaceTileData::Terrarium(&terrain));
			} else if center.is_none() {
				center = Some(tile);
			} else {
				self.globe
					.finish_place_tile(tile, PlaceTileData::Unavailable);
			}
		}
		center
	}

	fn pixel(&mut self) -> [u8; 4] {
		self.globe.draw(&self.target.view);
		self.target
			.read(&self.gpu)
			.unwrap()
			.get_pixel(SIZE / 2, SIZE / 2)
			.0
	}
}

fn building_tile(estimated: bool, survey: [i64; 2], validity: [i64; 2]) -> Vec<u8> {
	let mut bytes = b"PLF\x01".to_vec();
	bytes.push(1);
	for bound in [-1_800_000_000_i32, -900_000_000, 1_800_000_000, 900_000_000] {
		bytes.extend(bound.to_le_bytes());
	}
	for bound in survey {
		bytes.extend(bound.to_le_bytes());
	}
	bytes.push(1);
	bytes.extend(99_u64.to_le_bytes());
	bytes.push(u8::from(estimated));
	for bound in validity {
		bytes.extend(bound.to_le_bytes());
	}
	bytes.extend(3000_u16.to_le_bytes());
	bytes.extend([1, 4]);
	let mut last = [0_i32; 2];
	for point in [
		[44_799_000, 519_199_000],
		[44_801_000, 519_199_000],
		[44_801_000, 519_201_000],
		[44_799_000, 519_201_000],
	] {
		for (coordinate, previous) in point.into_iter().zip(last) {
			let delta = coordinate - previous;
			let mut value = ((delta << 1) ^ (delta >> 31)) as u32;
			while value >= 128 {
				bytes.push((value as u8 & 127) | 128);
				value >>= 7;
			}
			bytes.push(value as u8);
		}
		last = point;
	}
	bytes.extend([6, 0, 1, 2, 0, 2, 3]);
	bytes
}

#[test]
fn terrain_never_replaces_earth_outside_mercator() {
	let Some(mut scene) = Scene::new(Position::new(86.0, 0.0, 1_000.0), 1_718_971_200) else {
		return;
	};
	let baseline = scene.pixel();
	assert_ne!(baseline, [0, 0, 0, 255]);
	scene.globe.enable_places();
	scene.load_ground(0);
	assert_eq!(scene.pixel(), baseline);
}

#[test]
fn gpu_and_cpu_agree_at_signed_time_boundaries() {
	for (second, interval, exists) in [
		(DAY, [-100, -50], false),
		(-101, [-100, -50], false),
		(-100, [-100, -50], true),
		(-50, [-100, -50], false),
		(4_294_967_295, [0, i64::MAX], true),
		(4_294_967_301, [4_294_967_300, i64::MAX], true),
	] {
		let Some(mut scene) = Scene::new(ROTTERDAM, second) else {
			return;
		};
		scene.globe.set_place_style(PlaceStyle::Sketch);
		scene.globe.enable_places();
		let tile = scene.load_ground(0).unwrap();
		let terrain = scene.pixel();
		let bytes = building_tile(false, [i64::MIN, i64::MAX], interval);
		scene
			.globe
			.finish_place_tile(tile, PlaceTileData::Features(&bytes));
		assert_eq!(
			scene.globe.place_height_at(ROTTERDAM).is_some(),
			exists,
			"{second}"
		);
		assert_eq!(terrain != scene.pixel(), exists, "{second}");
	}
}

#[test]
fn out_of_range_tiles_are_evicted() {
	let Some(mut scene) = Scene::new(ROTTERDAM, DAY) else {
		return;
	};
	scene.globe.enable_places();
	let tile = scene.load_ground(0).unwrap();
	scene.pixel();
	scene.globe.set_viewpoint(Viewpoint::nadir(Position {
		altitude: 100_000.0,
		..ROTTERDAM
	}));
	scene.pixel();
	assert!(!scene.globe.wants_place_tile(tile));
	assert_eq!(scene.globe.place_requests(), Vec::<PlaceTile>::new());
	scene.globe.set_viewpoint(Viewpoint::nadir(ROTTERDAM));
	assert!(scene.globe.place_requests().contains(&tile));
}

#[test]
fn coverage_and_height_wrap_longitude_and_report_the_current_survey() {
	let Some(mut scene) = Scene::new(ROTTERDAM, DAY) else {
		return;
	};
	scene.globe.enable_places();
	let tile = scene.load_ground(0).unwrap();
	let report = |globe: &Globe| globe.place_coverage_at(ROTTERDAM);
	assert_eq!(report(&scene.globe).features, FeatureCoverage::Loading);
	let bounds = [DAY - 1, DAY + 1];
	let bytes = building_tile(false, bounds, [DAY - 1, DAY + 2]);
	scene
		.globe
		.finish_place_tile(tile, PlaceTileData::Features(&bytes));
	let wrapped = Position {
		longitude: ROTTERDAM.longitude + 360.0,
		..ROTTERDAM
	};
	let coverage = report(&scene.globe);
	assert_eq!(coverage, scene.globe.place_coverage_at(wrapped));
	assert_eq!(coverage.features, FeatureCoverage::Surveyed);
	assert_eq!(coverage.current_survey, Some(bounds));
	let attribution = coverage.terrain_attribution.unwrap();
	assert!(attribution.contains("DLR") && attribution.contains("Airbus"));
	assert_eq!(
		scene.globe.place_height_at(ROTTERDAM),
		scene.globe.place_height_at(wrapped)
	);
	let distant = Position::new(-33.86, 151.20, 0.0);
	assert_eq!(
		scene.globe.place_coverage_at(distant).features,
		FeatureCoverage::Inactive
	);
	scene.globe.set_time((DAY + 10) as f64);
	let gap = report(&scene.globe);
	assert_eq!(gap.features, FeatureCoverage::Unsurveyed);
	assert_eq!(gap.current_survey, None);
}

#[test]
fn style_set_before_enabling_places_is_retained() {
	let Some(mut scene) = Scene::new(ROTTERDAM, DAY) else {
		return;
	};
	scene.globe.set_place_style(PlaceStyle::Sketch);
	scene.globe.enable_places();
	scene.load_ground(0);
	let initial = scene.pixel();
	scene.globe.set_place_style(PlaceStyle::Plain);
	assert_ne!(initial, scene.pixel());
	scene.globe.set_place_style(PlaceStyle::Sketch);
	assert_eq!(initial, scene.pixel());
}

#[test]
fn failed_tiles_can_be_retried_and_pending_tiles_can_be_cancelled() {
	let Some(mut scene) = Scene::new(ROTTERDAM, DAY) else {
		return;
	};
	scene.globe.enable_places();
	let tile = scene.load_ground(0).unwrap();
	assert_eq!(tile.zoom(), 13);
	assert!(tile.x() < 8192 && tile.y() < 8192);
	assert!(scene.globe.wants_place_tile(tile));
	scene.globe.finish_place_tile(tile, PlaceTileData::Failed);
	assert_eq!(
		scene.globe.place_coverage_at(ROTTERDAM).features,
		FeatureCoverage::Failed
	);
	scene.globe.retry_failed_place_tiles();
	assert_eq!(scene.globe.place_requests(), vec![tile]);
	assert!(scene.globe.wants_place_tile(tile));
	scene
		.globe
		.set_viewpoint(Viewpoint::nadir(Position::new(5.0, 5.0, 150.0)));
	scene.globe.place_requests();
	assert!(!scene.globe.wants_place_tile(tile));
}

#[test]
fn survey_gap_does_not_color_a_building_added() {
	let Some(mut scene) = Scene::new(ROTTERDAM, DAY) else {
		return;
	};
	scene.globe.set_place_comparison(Some(DAY - 30));
	scene.globe.enable_places();
	let tile = scene.load_ground(0).unwrap();
	let bytes = building_tile(false, [DAY - 10, DAY + 10], [DAY - 1, DAY + 11]);
	scene
		.globe
		.finish_place_tile(tile, PlaceTileData::Features(&bytes));
	let coverage = scene.globe.place_coverage_at(ROTTERDAM);
	assert_eq!(coverage.features, FeatureCoverage::Surveyed);
	assert_eq!(
		coverage.comparison_features,
		Some(FeatureCoverage::Unsurveyed)
	);
	let unsurveyed = scene.pixel();
	scene.globe.set_place_comparison(None);
	assert_eq!(unsurveyed, scene.pixel());
	scene.globe.set_place_comparison(Some(DAY - 5));
	let surveyed = scene.pixel();
	assert_ne!(surveyed, unsurveyed);
	let coverage = scene.globe.place_coverage_at(ROTTERDAM);
	assert_eq!(
		coverage.comparison_features,
		Some(FeatureCoverage::Surveyed)
	);
	scene.globe.set_place_comparison(Some(DAY));
	scene.globe.set_time((DAY + 20) as f64);
	scene.globe.advance_places(1.0);
	let coverage = scene.globe.place_coverage_at(ROTTERDAM);
	assert_eq!(coverage.features, FeatureCoverage::Unsurveyed);
	assert_eq!(
		coverage.comparison_features,
		Some(FeatureCoverage::Surveyed)
	);
	let [red, green, _, _] = scene.pixel();
	assert!(
		red.saturating_sub(green) < 30,
		"unsurveyed ground showed a removed building"
	);
}

#[test]
fn estimate_is_distinct_in_both_styles() {
	let render = |estimated| {
		let mut scene = Scene::new(ROTTERDAM, DAY)?;
		scene.globe.enable_places();
		let tile = scene.load_ground(0).unwrap();
		let bytes = building_tile(estimated, [0, i64::MAX], [0, i64::MAX]);
		scene
			.globe
			.finish_place_tile(tile, PlaceTileData::Features(&bytes));
		Some([PlaceStyle::Plain, PlaceStyle::Sketch].map(|style| {
			scene.globe.set_place_style(style);
			scene.pixel()
		}))
	};
	let Some(measured) = render(false) else {
		return;
	};
	for (known, estimated) in measured.into_iter().zip(render(true).unwrap()) {
		assert_ne!(known, estimated);
	}
}

#[test]
fn high_terrain_fifty_metres_below_camera_is_visible() {
	let Some(mut scene) = Scene::new(Position::new(-16.5, -68.15, 3_700.0), DAY) else {
		return;
	};
	scene.globe.enable_places();
	scene.globe.set_place_style(PlaceStyle::Sketch);
	scene.load_ground(3_650);
	let pixel = scene.pixel();
	assert!(
		pixel[0] > 170 && pixel[0].saturating_sub(pixel[2]) > 12,
		"{pixel:?}"
	);
}

#[test]
fn scrubbing_between_post_demolition_dates_keeps_the_comparison_visible() {
	let Some(mut scene) = Scene::new(ROTTERDAM, DAY) else {
		return;
	};
	scene.globe.set_place_comparison(Some(DAY - 90));
	scene.globe.enable_places();
	let tile = scene.load_ground(0).unwrap();
	let bytes = building_tile(false, [0, i64::MAX], [DAY - 120, DAY - 60]);
	scene
		.globe
		.finish_place_tile(tile, PlaceTileData::Features(&bytes));
	let ghost = scene.pixel();
	scene.globe.set_time((DAY + 1) as f64);
	assert!(
		ghost
			.into_iter()
			.zip(scene.pixel())
			.all(|(a, b)| a.abs_diff(b) <= 1),
		"removed building flashed during a move between dates where it was absent",
	);
}

#[test]
fn flat_terrain_matches_the_analytic_globe_at_low_sun() {
	let up = Position {
		altitude: 0.0,
		..ROTTERDAM
	}
	.to_ecef()
	.normalize();
	let second = (DAY..DAY + 43_200)
		.step_by(60)
		.find(|second| (0.075..0.09).contains(&up.dot(plumb_globe::sun_direction(*second as f64))))
		.unwrap();
	let Some(mut scene) = Scene::new(ROTTERDAM, second) else {
		return;
	};
	scene.globe.set_quality(plumb_globe::Quality::Low);
	let analytic = scene.pixel();
	scene.globe.enable_places();
	scene.load_ground(0);
	let terrain = scene.pixel();
	assert!(
		analytic
			.into_iter()
			.zip(terrain)
			.all(|(a, b)| a.abs_diff(b) <= 9),
		"analytic {analytic:?}, terrain {terrain:?}",
	);
}

fn test_ground_photo(bounds: [f64; 4]) -> plumb_globe::GroundCapture {
	use plumb_globe::GroundCapture;
	use plumb_globe::GroundImage;

	GroundCapture {
		scene: "synthetic".to_owned(),
		source: "fixture".to_owned(),
		licence: "fixture".to_owned(),
		credit: "fixture".to_owned(),
		captured: DAY,
		date_only: false,
		capture_through: None,
		native_metres: 10.0,
		cloud_percent: Some(0.0),
		overview_cloud_percent: None,
		detail: GroundImage {
			digest: "a".repeat(64),
			bounds,
			size: [1, 1],
			bytes: 24,
			metres_per_pixel: 10.0,
		},
		overview: None,
	}
}

#[test]
fn building_outside_photo_uses_daylight_context_in_photograph_mode() {
	let Some(mut scene) = Scene::new(ROTTERDAM, DAY) else {
		return;
	};
	scene.globe.enable_places();
	let tile = scene.load_ground(0).unwrap();
	let photo = test_ground_photo([4.481, 51.89, 4.51, 51.95]);
	scene
		.globe
		.set_ground_photo(
			photo,
			RgbaImage {
				width: 1,
				height: 1,
				bytes: &[112, 157, 91, 255],
			},
			None,
		)
		.unwrap();
	let empty = scene.pixel();
	let features = building_tile(false, [DAY - 86_400, DAY + 86_400], [0, i64::MAX]);
	scene
		.globe
		.finish_place_tile(tile, PlaceTileData::Features(&features));
	let day = scene.pixel();
	assert_ne!(day, empty, "centre pixel should show the building");
	scene.globe.set_time((DAY + 12 * 3600) as f64);
	assert_eq!(scene.pixel(), day);
}

#[test]
fn dated_photo_keeps_its_light_on_the_ellipsoid_and_the_terrain() {
	let Some(mut scene) = Scene::new(ROTTERDAM, DAY) else {
		return;
	};
	let photo = test_ground_photo([4.45, 51.89, 4.51, 51.95]);
	let original = scene.pixel();
	scene
		.globe
		.set_ground_photo(
			photo,
			RgbaImage {
				width: 1,
				height: 1,
				bytes: &[112, 157, 91, 255],
			},
			None,
		)
		.unwrap();
	let under_daylight = scene.pixel();
	assert!((scene.globe.camera().position().altitude - 640.0).abs() < 1.0);
	assert_ne!(original, under_daylight);
	assert!(under_daylight[0].abs_diff(112) <= 1);
	assert!(under_daylight[1].abs_diff(157) <= 1);
	assert!(under_daylight[2].abs_diff(91) <= 1);
	scene.globe.enable_places();
	scene.load_ground(0);
	assert_eq!(scene.pixel(), under_daylight);
	scene.globe.set_time((DAY + 12 * 3600) as f64);
	assert_eq!(scene.pixel(), under_daylight);
	scene
		.globe
		.set_ground_lighting(plumb_globe::GroundLighting::ComputedShadows);
	let selected_night = scene.pixel();
	assert!(
		selected_night[..3]
			.iter()
			.zip(under_daylight)
			.all(|(night, photo)| *night < photo)
	);
}
