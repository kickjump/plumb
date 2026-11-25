//! Fetches verified source imagery and derives browser textures.

use std::env;
use std::error::Error;
use std::fs;
use std::io;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::ExitCode;

use image::GrayImage;
use image::ImageEncoder;
use image::Rgb;
use image::RgbImage;
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::imageops::resize;
use sha2::Digest;
use sha2::Sha256;

const NASA: &str = "https://assets.science.nasa.gov/content/dam/science/esd/eo/images";
const DAY: Source = Source {
	path: "bmng/bmng-base/july/world.200407.3x5400x2700.jpg",
	hash: "f55226d46d27e05511f2118dc6aa24f5dbf9b6b2cddc87cc6e0e7dd067c00b11",
};
const NIGHT: Source = Source {
	path: "imagerecords/144000/144897/BlackMarble_2016_3km_gray.jpg",
	hash: "3fbc8aae3529dc1ebfcf3aa9361bd3dfc11d19950a6af6d8ed2df61bd8b0134d",
};
const TOPOGRAPHY: Source = Source {
	path: "bmng/topography/gebco_08_rev_elev_5400x2700.jpg",
	hash: "97828a87bcb6549a527232455e478c5f9e4556f761b37d620a46446da17593ab",
};
const BATHYMETRY: Source = Source {
	path: "bmng/bathymetry/gebco_08_rev_bath_5400x2700.jpg",
	hash: "d2e5de09ccd154fdde4f8c45473f311b12230b0d998a19b0cdc042833f0e963e",
};

struct Source {
	path: &'static str,
	hash: &'static str,
}

struct Tier {
	name: &'static str,
	day_width: u32,
	night_width: u32,
	surface_width: u32,
	budget: usize,
}

const TIERS: [Tier; 2] = [
	Tier {
		name: "instant",
		day_width: 768,
		night_width: 512,
		surface_width: 512,
		budget: 120_000,
	},
	Tier {
		name: "standard",
		day_width: 4096,
		night_width: 3072,
		surface_width: 1536,
		budget: 1_480_000,
	},
];

/// Runs the asset generator, or prints its help.
pub fn run(args: &[String]) -> ExitCode {
	match args {
		[] => {
			match build() {
				Ok(()) => ExitCode::SUCCESS,
				Err(error) => {
					eprintln!("assets: {error}");
					ExitCode::FAILURE
				}
			}
		}
		[flag] if flag == "--help" || flag == "-h" => {
			println!(
				"usage: cargo xtask assets\n\nSet PLUMB_ASSET_CACHE to override the source cache."
			);
			ExitCode::SUCCESS
		}
		_ => {
			eprintln!("usage: cargo xtask assets");
			ExitCode::from(2)
		}
	}
}

fn build() -> Result<(), Box<dyn Error>> {
	let workspace = Path::new(env!("CARGO_MANIFEST_DIR"))
		.join("..")
		.canonicalize()?;
	let output = workspace.join("assets/generated/globe");
	let cache = cache_dir()?;
	fs::create_dir_all(&cache)?;
	let cache = cache.canonicalize()?;

	if cache.starts_with(&workspace) {
		return Err("the source cache must be outside this worktree".into());
	}

	let day = image::load_from_memory(&fetch(&cache, &DAY)?)?.into_rgb8();
	let night = image::load_from_memory(&fetch(&cache, &NIGHT)?)?.into_luma8();
	let topo = image::load_from_memory(&fetch(&cache, &TOPOGRAPHY)?)?.into_luma8();
	let bath = image::load_from_memory(&fetch(&cache, &BATHYMETRY)?)?.into_luma8();
	let water = GrayImage::from_fn(bath.width(), bath.height(), |x, y| {
		image::Luma([u8::from(bath.get_pixel(x, y)[0] < 249) * 255])
	});

	for tier in TIERS {
		let day = resize(
			&day,
			tier.day_width,
			tier.day_width / 2,
			FilterType::Lanczos3,
		);
		let night = resize(
			&night,
			tier.night_width,
			tier.night_width / 2,
			FilterType::CatmullRom,
		);
		let surface = surface_map(&topo, &water, tier.surface_width);
		write_tier(&output, &tier, &day, &night, &surface)?;
	}

	Ok(())
}

fn cache_dir() -> io::Result<PathBuf> {
	if let Some(path) = env::var_os("PLUMB_ASSET_CACHE") {
		return Ok(path.into());
	}

	let base = env::var_os("XDG_CACHE_HOME")
		.map(PathBuf::from)
		.or_else(|| {
			env::var_os("HOME").map(|home| {
				PathBuf::from(home).join(if cfg!(target_os = "macos") {
					"Library/Caches"
				} else {
					".cache"
				})
			})
		})
		.ok_or_else(|| {
			io::Error::other("set PLUMB_ASSET_CACHE to a directory outside the repository")
		})?;

	Ok(base.join("plumb/globe"))
}

fn fetch(cache: &Path, source: &Source) -> Result<Vec<u8>, Box<dyn Error>> {
	let name = source.path.rsplit('/').next().unwrap_or(source.path);
	let path = cache.join(name);

	match fs::read(&path) {
		Ok(bytes) => {
			verify(name, &bytes, source.hash)?;
			return Ok(bytes);
		}
		Err(error) if error.kind() == io::ErrorKind::NotFound => {}
		Err(error) => return Err(error.into()),
	}

	let temporary = cache.join(format!(".{name}.{}.part", std::process::id()));
	let attempt = (|| {
		let status = Command::new("curl")
			.args([
				"-q",
				"--fail",
				"--silent",
				"--show-error",
				"--location",
				"--proto",
				"=https",
				"--proto-redir",
				"=https",
				"--max-time",
				"120",
				"--output",
			])
			.arg(&temporary)
			.arg(format!("{NASA}/{}", source.path))
			.status()?;

		if !status.success() {
			return Err(format!("download failed for {name} ({status})").into());
		}

		let bytes = fs::read(&temporary)?;
		verify(name, &bytes, source.hash)?;
		fs::rename(&temporary, &path)?;
		Ok(bytes)
	})();

	if attempt.is_err() {
		let _ = fs::remove_file(temporary);
	}

	attempt
}

fn verify(name: &str, bytes: &[u8], expected: &str) -> Result<(), Box<dyn Error>> {
	let actual = format!("{:x}", Sha256::digest(bytes));

	if actual != expected {
		return Err(format!(
			"{name} has SHA-256 {actual}, expected {expected}. Remove the cached source to fetch it again."
		)
		.into());
	}

	Ok(())
}

fn surface_map(topo: &GrayImage, water: &GrayImage, width: u32) -> RgbImage {
	let height = width / 2;
	let elevations = resize(topo, width, height, FilterType::Triangle);
	let water = resize(water, width, height, FilterType::Triangle);
	let texel_metres = 40_075_017.0 / f64::from(width);
	let elevation = |x, y| f64::from(elevations.get_pixel(x, y)[0]) * (6400.0 / 255.0);
	// Terrain is subpixel at global scale. Sixfold vertical exaggeration retains
	// broad mountain shading without putting relief into the daytime albedo.
	let channel =
		|gradient: f64| (128.0 - 4.0 * (gradient.clamp(-0.52, 0.52) * (31.0 / 0.52)).round()) as u8;

	RgbImage::from_fn(width, height, |x, y| {
		let wet = water.get_pixel(x, y)[0];
		let latitude = std::f64::consts::PI * (0.5 - (f64::from(y) + 0.5) / f64::from(height));
		let east = elevation((x + 1) % width, y) - elevation((x + width - 1) % width, y);
		let north = elevation(x, y.saturating_sub(1)) - elevation(x, (y + 1).min(height - 1));
		let multiplier = 3.0 / texel_metres * (1.0 - f64::from(wet) / 255.0);
		Rgb([
			channel(east * multiplier / latitude.cos().max(0.08)),
			channel(north * multiplier),
			wet,
		])
	})
}

fn write_tier(
	output: &Path,
	tier: &Tier,
	day: &RgbImage,
	night: &GrayImage,
	surface: &RgbImage,
) -> Result<(), Box<dyn Error>> {
	let mut packed = Vec::new();
	image::codecs::png::PngEncoder::new_with_quality(
		&mut packed,
		image::codecs::png::CompressionType::Best,
		image::codecs::png::FilterType::Adaptive,
	)
	.write_image(
		surface,
		surface.width(),
		surface.height(),
		image::ExtendedColorType::Rgb8,
	)?;

	for quality in [90, 85, 80, 75, 70, 65, 60] {
		let mut day_bytes = Vec::new();
		let mut night_bytes = Vec::new();
		JpegEncoder::new_with_quality(&mut day_bytes, quality).encode_image(day)?;
		JpegEncoder::new_with_quality(&mut night_bytes, quality).encode_image(night)?;
		let total = day_bytes.len() + night_bytes.len() + packed.len();

		if total > tier.budget {
			continue;
		}

		let directory = output.join(tier.name);
		fs::create_dir_all(&directory)?;

		for (name, bytes) in [
			("day.jpg", &day_bytes),
			("night.jpg", &night_bytes),
			("surface.png", &packed),
		] {
			let temporary = directory.join(format!(".{name}.{}.part", std::process::id()));
			fs::write(&temporary, bytes)?;
			fs::rename(temporary, directory.join(name))?;
			println!("{}/{name}: {} bytes", tier.name, bytes.len());
		}

		println!("{}: {total} bytes (JPEG quality {quality})", tier.name);
		return Ok(());
	}

	Err(format!("{} texture set exceeds {} bytes", tier.name, tier.budget).into())
}
