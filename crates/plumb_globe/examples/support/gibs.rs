//! Native snapshot adapter for the public GIBS transport.

use std::error::Error;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::time::SystemTime;

use plumb_globe::Globe;
use plumb_globe::Observation;
use plumb_globe::TileRequest;

type Tile = Option<(Observation, Vec<u8>)>;
const CACHE_LIMIT: usize = 256;

pub fn load(globe: &mut Globe, atlas: Option<&str>) -> Result<(), Box<dyn Error>> {
	if !globe.enable_imagery() {
		return Err("the GPU cannot hold the GIBS imagery atlas".into());
	}

	let directory = cache_dir()?;
	fs::create_dir_all(&directory)?;
	let mut downloaded = 0;
	let mut count = 0;

	loop {
		let work = globe.imagery_requests();

		if work.start.is_empty() {
			break;
		}

		let batch = std::thread::scope(|scope| {
			work.start
				.iter()
				.map(|&request| {
					let directory = &directory;
					scope.spawn(move || (request, load_tile(directory, request, atlas)))
				})
				.collect::<Vec<_>>()
				.into_iter()
				.map(std::thread::ScopedJoinHandle::join)
				.collect::<Result<Vec<_>, _>>()
		})
		.map_err(|_| "GIBS worker panicked")?;

		for (request, (result, bytes)) in batch {
			globe.finish_tile(request, result);
			count += usize::from(bytes != 0);
			downloaded += bytes;
		}
	}

	while globe.needs_frame() {
		// Finish preparing GPU uploads before the first timed submission.
		let work = globe.imagery_requests();
		debug_assert_eq!(work.start, [] as [TileRequest; 0]);
		if !globe.has_pending_imagery_uploads() {
			break;
		}
	}

	prune(&directory)?;
	println!("GIBS: downloaded {downloaded} bytes across {count} responses");
	Ok(())
}

fn cache_dir() -> Result<PathBuf, Box<dyn Error>> {
	if let Some(base) = std::env::var_os("XDG_CACHE_HOME").filter(|p| Path::new(p).is_absolute()) {
		return Ok(PathBuf::from(base).join("plumb-gibs"));
	}

	let home = std::env::home_dir().ok_or("no cache directory or home directory")?;
	let relative = if cfg!(target_os = "macos") {
		"Library/Caches/plumb-gibs"
	} else {
		".cache/plumb-gibs"
	};
	Ok(home.join(relative))
}

fn load_tile(directory: &Path, request: TileRequest, atlas: Option<&str>) -> (Tile, usize) {
	let address = request.address;
	let path = directory.join(format!(
		"{}-{}-{}-{}-{}.tile",
		request.layer.identifier(),
		request.date,
		address.level(),
		address.row(),
		address.column()
	));
	let historical = atlas.is_none()
		&& SystemTime::now()
			.duration_since(SystemTime::UNIX_EPOCH)
			.ok()
			.and_then(|duration| {
				time::OffsetDateTime::from_unix_timestamp(duration.as_secs() as i64).ok()
			})
			.is_some_and(|now| now.date().to_julian_day() - request.date.to_julian_day() > 2);

	if historical
		&& let Ok(cached) = fs::read(&path)
		&& let Some(tile) = decode(&cached)
	{
		return (Some(tile), 0);
	}

	let url = atlas.map_or_else(|| request.url(), |base| request.atlas_url(base));
	let Ok(response) = Command::new("curl")
		.args([
			"-q",
			"--silent",
			"--show-error",
			"--include",
			"--user-agent",
			"map-data-client/1.0",
			"--suppress-connect-headers",
			"--max-time",
			"25",
			"--max-filesize",
			"2000000",
			"--",
			&url,
		])
		.output()
	else {
		return (None, 0);
	};
	let decoded = decode(&response.stdout);
	let bytes = split_http(&response.stdout).map_or(0, |(_, body)| body.len());

	if response.status.success() && historical && decoded.is_some() {
		write_cache(&path, &response.stdout);
	}

	(decoded, bytes)
}

fn write_cache(path: &Path, bytes: &[u8]) {
	// The temporary name is private to this process. Rename publishes a complete response.
	let temporary = path.with_extension(format!("{}.tmp", std::process::id()));

	if fs::write(&temporary, bytes).is_ok() && fs::rename(&temporary, path).is_err() {
		let _ = fs::remove_file(temporary);
	}
}

fn split_http(response: &[u8]) -> Option<(&str, &[u8])> {
	let index = response.windows(4).position(|bytes| bytes == b"\r\n\r\n")?;
	Some((
		std::str::from_utf8(&response[..index]).ok()?,
		&response[index + 4..],
	))
}

fn decode(response: &[u8]) -> Tile {
	let (headers, body) = split_http(response)?;
	let mut lines = headers.lines();

	if lines.next()?.split_ascii_whitespace().nth(1)? != "200" {
		return None;
	}

	let headers = lines
		.filter_map(|line| line.split_once(':'))
		.collect::<Vec<_>>();
	let get = |name| {
		headers
			.iter()
			.find(|(key, _)| key.eq_ignore_ascii_case(name))
			.map(|(_, v)| v.trim())
	};
	let observation = Observation::from_headers(
		get("layer-identifier-actual")?.to_owned(),
		get("layer-time-actual")?,
	)?;
	let image = image::load_from_memory(body).ok()?.into_rgba8();
	Some((observation, image.into_raw()))
}

fn prune(directory: &Path) -> std::io::Result<()> {
	let mut entries = fs::read_dir(directory)?
		.filter_map(Result::ok)
		.filter(|entry| {
			entry
				.path()
				.extension()
				.is_some_and(|suffix| suffix == "tile")
		})
		.collect::<Vec<_>>();
	if entries.len() <= CACHE_LIMIT {
		return Ok(());
	}

	entries.sort_by_cached_key(|entry| {
		entry
			.metadata()
			.and_then(|meta| meta.modified())
			.unwrap_or(SystemTime::UNIX_EPOCH)
	});
	let excess = entries.len() - CACHE_LIMIT;
	for entry in entries.into_iter().take(excess) {
		let _ = fs::remove_file(entry.path());
	}

	Ok(())
}
