//! Plain HTTP `GET` endpoints for serving immutable stored tiles and the
//! pull-through NASA GIBS satellite imagery cache.
//!
//! # Routes (mounted under `/_leptoskit/services/atlas`)
//!
//! - `GET /features/{z}/{x}/{y}` — resolves the current survey revision of a
//!   drawing tile to its immutable stored URL, or returns 404 for no survey.
//! - `GET /tiles/{layer}/{time_key}/{z}/{x}/{y}` — serves stored tiles with a
//!   strong SHA-256 `ETag`. Only content-addressed feature tiles are immutable.
//! - `GET /gibs/{layer}/{date}/{z}/{row}/{col}` — pull-through cache for NASA
//!   GIBS EPSG:4326 WMTS tiles (accepting an optional `.jpeg`/`.png` suffix on
//!   `{col}`). Serves from `atlas_tiles` on hit (`X-Atlas-Cache: HIT`) without
//!   touching the network, or fetches and persists from NASA GIBS on miss
//!   (`X-Atlas-Cache: MISS`).

use std::net::IpAddr;
use std::net::SocketAddr;
use std::sync::Arc;

use leptoskit_axum::axum::Router;
use leptoskit_axum::axum::body::Body;
use leptoskit_axum::axum::extract::ConnectInfo;
use leptoskit_axum::axum::extract::Path;
use leptoskit_axum::axum::extract::Request;
use leptoskit_axum::axum::extract::State;
use leptoskit_axum::axum::http::HeaderMap;
use leptoskit_axum::axum::http::HeaderName;
use leptoskit_axum::axum::http::HeaderValue;
use leptoskit_axum::axum::http::StatusCode;
use leptoskit_axum::axum::http::header;
use leptoskit_axum::axum::middleware;
use leptoskit_axum::axum::middleware::Next;
use leptoskit_axum::axum::response::IntoResponse;
use leptoskit_axum::axum::response::Response;
use leptoskit_axum::axum::routing::get;
use leptoskit_db::Db;
use leptoskit_rpc::server::MemoryStore;
use leptoskit_rpc::server::Rate;
use leptoskit_rpc::server::RateStore;
use tokio::sync::Mutex;
use tokio::sync::Semaphore;

use crate::elevation::XyzTile;
use crate::feature_tiles::OVERSIZED;
use crate::feature_tiles::feature_tile;
use crate::feature_wire::FEATURE_LAYER;
use crate::feature_wire::FEATURE_ZOOM;
use crate::feature_wire::MAX_TILE_BYTES;
use crate::gibs::find_gibs_layer;
use crate::gibs::gibs_date_for_layer;
use crate::gibs::validate_gibs_address;
use crate::ingest::AtlasRuntime;
use crate::ingest::GIBS_CACHE_FULL;
use crate::ingest::fetch_or_get_gibs_tile;
use crate::ingest::tile_key;
use crate::schema::AtlasTile;
use crate::terrain::COPERNICUS_TERRAIN_LAYER;
use crate::terrain::COPERNICUS_TERRAIN_TIME_KEY;

/// Immutable caching directive for content-addressed tiles.
pub const IMMUTABLE_CACHE_CONTROL: &str = "public, max-age=31536000, immutable";

const REVALIDATE: &str = "public, max-age=300";
const WORK_SLOTS: usize = 16;

/// `LeptosKit` 0.5 can race SQLite transaction cleanup against a queued commit on disconnect.
/// Only spawn local work. Acquire before spawning and keep the slot until the transaction
/// finishes, even if the handler drops its join handle and releases its request permit.
pub(crate) async fn run_tile_transaction<T: Send + 'static>(
	work: impl Future<Output = Result<T, String>> + Send + 'static,
) -> Result<T, String> {
	static SLOTS: Semaphore = Semaphore::const_new(WORK_SLOTS);
	let permit = SLOTS.acquire().await.map_err(|error| error.to_string())?;
	tokio::spawn(async move {
		let _permit = permit;
		work.await
	})
	.await
	.map_err(|error| format!("tile transaction task failed: {error}"))?
}

/// Tile requests one caller may make a minute. A GIBS miss fetches from NASA and stores a
/// megabyte, so the public routes need their own per-caller allowance.
const TILE_REQUESTS_PER_MINUTE: Rate = Rate::per_minute(120);

struct TileRouterState {
	db: Db,
	runtime: AtlasRuntime,
	active: Semaphore,
	in_flight: [Mutex<()>; WORK_SLOTS],
	callers: MemoryStore,
}

impl TileRouterState {
	fn gate(&self, x: u32, y: u32) -> &Mutex<()> {
		&self.in_flight[(x.wrapping_add(y.wrapping_mul(31)) as usize) % WORK_SLOTS]
	}

	async fn allow(&self, peer: Option<SocketAddr>) -> Result<(), std::time::Duration> {
		self.callers
			.hit(&caller_key(peer), TILE_REQUESTS_PER_MINUTE)
			.await
	}
}

/// The bucket key for a caller: one allowance per address, with IPv6 limited to its /64 so a
/// single host cannot rotate through the addresses in its own subnet.
fn caller_key(peer: Option<SocketAddr>) -> String {
	match peer.map(|peer| peer.ip().to_canonical()) {
		Some(IpAddr::V4(ip)) => format!("address:{ip}"),
		Some(IpAddr::V6(ip)) => {
			let [a, b, c, d, ..] = ip.segments();
			format!("address:{a:x}:{b:x}:{c:x}:{d:x}::/64")
		}
		// A server that does not attach the peer address still gets a bounded shared allowance.
		None => "address:unknown".to_owned(),
	}
}

async fn limit_tiles(
	State(state): State<Arc<TileRouterState>>,
	request: Request,
	next: Next,
) -> Response {
	let peer = request
		.extensions()
		.get::<ConnectInfo<SocketAddr>>()
		.map(|peer| peer.0);
	if let Err(wait) = state.allow(peer).await {
		let seconds = wait.as_secs().max(1).to_string();
		let mut response = tile_status(
			StatusCode::TOO_MANY_REQUESTS,
			"atlas tile requests are too frequent; wait a moment and try again",
		);
		response.headers_mut().insert(
			header::RETRY_AFTER,
			HeaderValue::from_str(&seconds).unwrap_or_else(|_| HeaderValue::from_static("60")),
		);
		return response;
	}
	next.run(request).await
}

fn busy() -> Response {
	tile_status(
		StatusCode::SERVICE_UNAVAILABLE,
		"atlas tile service is busy",
	)
}

/// Builds the Axum router serving feature tiles, terrain and the pull-through GIBS cache.
pub fn tile_router(db: Db, runtime: AtlasRuntime) -> Router {
	let state = Arc::new(TileRouterState {
		db,
		runtime,
		active: Semaphore::new(WORK_SLOTS),
		in_flight: std::array::from_fn(|_| Mutex::new(())),
		callers: MemoryStore::new(),
	});

	Router::new()
		.route("/features/{z}/{x}/{y}", get(get_feature_tile))
		.route("/ground/{latitude}/{longitude}/{at}", get(discover_ground))
		.route("/ground-image/{digest}", get(get_ground_image))
		.route(
			"/tiles/{layer}/{time_key}/{z}/{x}/{y}",
			get(get_stored_tile),
		)
		.route(
			"/gibs/{layer}/{date}/{z}/{row}/{col}",
			get(get_or_fetch_gibs_tile),
		)
		.layer(middleware::from_fn_with_state(state.clone(), limit_tiles))
		.with_state(state)
}

async fn get_feature_tile(
	State(state): State<Arc<TileRouterState>>,
	Path((z, x, y)): Path<(String, String, String)>,
) -> Response {
	let Some((z, x, y)) = zoom(&z)
		.zip(decimal(&x))
		.zip(decimal(&y))
		.map(|((z, x), y)| (z, x, y))
	else {
		return tile_status(StatusCode::BAD_REQUEST, "invalid feature tile address");
	};
	if z != FEATURE_ZOOM || x >= 1 << z || y >= 1 << z {
		return tile_status(StatusCode::BAD_REQUEST, "invalid feature tile address");
	}

	let Ok(_permit) = state.active.try_acquire() else {
		return busy();
	};
	let _build = state.gate(x, y).lock().await;
	match feature_tile(&state.db, XyzTile { z, x, y }).await {
		Ok(Some(tile)) => {
			let location = format!(
				"../../../tiles/{FEATURE_LAYER}/{}/{z}/{x}/{y}.plf",
				tile.time_key
			);
			(
				StatusCode::TEMPORARY_REDIRECT,
				[
					(header::LOCATION, location.as_str()),
					(header::CACHE_CONTROL, "no-cache"),
					(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*"),
				],
			)
				.into_response()
		}
		Ok(None) => tile_status(StatusCode::NOT_FOUND, "atlas has no features survey here"),
		Err(error) if error == OVERSIZED => {
			tile_status(StatusCode::UNPROCESSABLE_ENTITY, OVERSIZED)
		}
		Err(_) => {
			tile_status(
				StatusCode::INTERNAL_SERVER_ERROR,
				"feature tile could not be built",
			)
		}
	}
}

async fn discover_ground(
	State(state): State<Arc<TileRouterState>>,
	Path((latitude, longitude, at)): Path<(String, String, String)>,
) -> Response {
	let Some((bbox, at)) = crate::ground::discovery_address(&latitude, &longitude, &at) else {
		return tile_status(StatusCode::BAD_REQUEST, "invalid photo discovery address");
	};
	let Ok(_permit) = state.active.try_acquire() else {
		return busy();
	};
	match crate::ground::discover(&state.db, bbox, at).await {
		Ok(photos) => {
			(
				[
					(header::CACHE_CONTROL, "no-cache"),
					(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*"),
				],
				leptoskit_axum::axum::Json(photos),
			)
				.into_response()
		}
		Err(_) => tile_status(StatusCode::INTERNAL_SERVER_ERROR, "photo discovery failed"),
	}
}

async fn get_ground_image(
	State(state): State<Arc<TileRouterState>>,
	Path(digest): Path<String>,
	headers: HeaderMap,
) -> Response {
	if !crate::ground_wire::valid_digest(&digest) {
		return tile_status(StatusCode::BAD_REQUEST, "invalid photo address");
	}
	let Ok(_permit) = state.active.try_acquire() else {
		return busy();
	};
	let key = tile_key(crate::ground::LAYER, &digest, 0, 0, 0);
	match AtlasTile::query()
		.filter(|row| {
			row.tile_key.eq(key)
				& row
					.byte_len
					.lte(crate::ground_wire::MAX_CAPTURE_BYTES as i64)
		})
		.first(&state.db)
		.await
	{
		Ok(Some(tile)) if tile.etag == digest => {
			let mut response = tile_response(tile, true, true, &headers);
			response.headers_mut().remove("x-atlas-acquired-at");
			response.headers_mut().remove("x-atlas-source");
			response
		}
		Ok(_) => tile_status(StatusCode::NOT_FOUND, "photo not collected"),
		Err(_) => tile_status(StatusCode::INTERNAL_SERVER_ERROR, "photo lookup failed"),
	}
}

fn tile_status(status: StatusCode, text: &str) -> Response {
	(
		status,
		[
			(header::CACHE_CONTROL, "no-store"),
			(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*"),
		],
		text.to_owned(),
	)
		.into_response()
}

async fn get_stored_tile(
	State(state): State<Arc<TileRouterState>>,
	Path((layer, time_key, z, x, y_raw)): Path<(String, String, String, String, String)>,
	headers: HeaderMap,
) -> Response {
	let Some((z, x)) = zoom(&z).zip(decimal(&x)) else {
		return tile_status(StatusCode::BAD_REQUEST, "invalid stored tile address");
	};
	let Some((y, format)) = stored_address(&layer, &time_key, z, x, &y_raw) else {
		return tile_status(StatusCode::BAD_REQUEST, "invalid stored tile address");
	};
	let Ok(_permit) = state.active.try_acquire() else {
		return busy();
	};
	let key = tile_key(&layer, &time_key, i32::from(z), x as i32, y as i32);
	let tile = match AtlasTile::query()
		.filter(|row| {
			row.tile_key.eq(key)
				& row.format.eq(format.to_owned())
				& row.byte_len.lte(MAX_TILE_BYTES as i64)
		})
		.first(&state.db)
		.await
	{
		Ok(Some(tile)) => tile,
		Ok(None) => return tile_status(StatusCode::NOT_FOUND, "tile not found"),
		Err(_) => return tile_status(StatusCode::INTERNAL_SERVER_ERROR, "tile lookup failed"),
	};
	let immutable = layer == FEATURE_LAYER;
	if immutable && tile.etag.get(..32) != time_key.get(32..) {
		return tile_status(StatusCode::NOT_FOUND, "tile not found");
	}
	tile_response(tile, true, immutable, &headers)
}

fn stored_address(
	layer: &str,
	time_key: &str,
	z: u8,
	x: u32,
	y_raw: &str,
) -> Option<(u32, &'static str)> {
	if let Some(id) = layer.strip_prefix("gibs/") {
		let spec = find_gibs_layer(id)?;
		let y = coordinate(y_raw, spec.format, false)?;
		gibs_date_for_layer(spec, time_key).ok()?;
		validate_gibs_address(z, y, x).ok()?;
		return Some((y, spec.format));
	}
	let format = match layer {
		FEATURE_LAYER
			if z == FEATURE_ZOOM
				&& time_key.len() == 64
				&& time_key
					.bytes()
					.all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)) =>
		{
			"plf"
		}
		COPERNICUS_TERRAIN_LAYER if time_key == COPERNICUS_TERRAIN_TIME_KEY && z <= 14 => "png",
		_ => return None,
	};
	let y = coordinate(y_raw, format, false)?;
	(x < 1 << z && y < 1 << z).then_some((y, format))
}

async fn get_or_fetch_gibs_tile(
	State(state): State<Arc<TileRouterState>>,
	Path((layer, date, z, row, col_raw)): Path<(String, String, String, String, String)>,
	headers: HeaderMap,
) -> Response {
	let Some((z, row)) = zoom(&z).zip(decimal(&row)) else {
		return tile_status(StatusCode::BAD_REQUEST, "invalid GIBS tile address");
	};
	let Some(col) = find_gibs_layer(&layer).and_then(|spec| {
		let col = coordinate(&col_raw, spec.format, true)?;
		gibs_date_for_layer(spec, &date).ok()?;
		validate_gibs_address(z, row, col).ok()?;
		Some(col)
	}) else {
		return tile_status(StatusCode::BAD_REQUEST, "invalid GIBS tile address");
	};
	let Ok(_permit) = state.active.try_acquire() else {
		return busy();
	};
	let _fetch = state.gate(col, row).lock().await;
	match fetch_or_get_gibs_tile(&state.db, &state.runtime, &layer, &date, z, row, col).await {
		Ok(outcome) => tile_response(outcome.tile, outcome.cache_hit, false, &headers),
		Err(message) if message == GIBS_CACHE_FULL => {
			tile_status(StatusCode::SERVICE_UNAVAILABLE, GIBS_CACHE_FULL)
		}
		Err(_) => tile_status(StatusCode::BAD_GATEWAY, "GIBS tile unavailable"),
	}
}

fn coordinate(raw: &str, format: &str, optional: bool) -> Option<u32> {
	let digits = match raw.split_once('.') {
		Some((digits, extension)) if extension == format => digits,
		None if optional => raw,
		_ => return None,
	};
	decimal(digits)
}

fn zoom(raw: &str) -> Option<u8> {
	u8::try_from(decimal(raw)?).ok()
}

fn decimal(digits: &str) -> Option<u32> {
	(digits.len() <= 10 && digits.bytes().all(|byte| byte.is_ascii_digit()))
		.then(|| digits.parse().ok())
		.flatten()
}

fn tile_response(
	tile: AtlasTile,
	cache_hit: bool,
	immutable: bool,
	request_headers: &HeaderMap,
) -> Response {
	let cache_control = if immutable {
		IMMUTABLE_CACHE_CONTROL
	} else {
		REVALIDATE
	};
	let quoted_etag = format!("\"{}\"", tile.etag);
	let cache_header = if cache_hit { "HIT" } else { "MISS" };

	if request_headers
		.get(header::IF_NONE_MATCH)
		.and_then(|v| v.to_str().ok())
		.is_some_and(|inm| inm.trim() == quoted_etag || inm.trim() == tile.etag)
	{
		let mut builder = Response::builder()
			.status(StatusCode::NOT_MODIFIED)
			.header(header::CACHE_CONTROL, cache_control)
			.header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
			.header(header::ETAG, &quoted_etag)
			.header(HeaderName::from_static("x-atlas-cache"), cache_header)
			.header(
				HeaderName::from_static("x-atlas-source"),
				tile.source_slug.as_str(),
			);

		if let Some(actual_layer) = &tile.actual_layer {
			builder = builder.header(
				HeaderName::from_static("layer-identifier-actual"),
				actual_layer.as_str(),
			);
		}

		if let Some(actual_time) = &tile.actual_time {
			builder = builder.header(
				HeaderName::from_static("layer-time-actual"),
				actual_time.as_str(),
			);
		}

		return builder
			.body(Body::empty())
			.unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response());
	}

	let mut response = Response::builder()
		.status(StatusCode::OK)
		.header(header::CONTENT_TYPE, tile.content_type.as_str())
		.header(header::CACHE_CONTROL, cache_control)
		.header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
		.header(header::ETAG, &quoted_etag)
		.header(HeaderName::from_static("x-atlas-cache"), cache_header)
		.header(
			HeaderName::from_static("x-atlas-source"),
			tile.source_slug.as_str(),
		)
		.header(
			HeaderName::from_static("x-atlas-acquired-at"),
			tile.acquired_at.to_rfc3339(),
		)
		.body(Body::from(tile.data))
		.unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response());

	if let Some(actual_layer) = &tile.actual_layer
		&& let Ok(val) = HeaderValue::from_str(actual_layer)
	{
		response
			.headers_mut()
			.insert(HeaderName::from_static("layer-identifier-actual"), val);
	}

	if let Some(actual_time) = &tile.actual_time
		&& let Ok(val) = HeaderValue::from_str(actual_time)
	{
		response
			.headers_mut()
			.insert(HeaderName::from_static("layer-time-actual"), val);
	}

	response.headers_mut().insert(
		header::ACCESS_CONTROL_EXPOSE_HEADERS,
		HeaderValue::from_static(
			"etag, x-atlas-cache, x-atlas-source, x-atlas-acquired-at, layer-identifier-actual, layer-time-actual",
		),
	);

	response
}

#[cfg(test)]
mod tests {
	use tokio::sync::oneshot;

	use super::run_tile_transaction;
	use crate::ingest::SOURCE_NASA_GIBS;
	use crate::ingest::ensure_builtin_source;
	use crate::schema::AtlasSource;

	#[tokio::test]
	async fn disconnect_does_not_cancel_a_tile_transaction() {
		let db = leptoskit_db::testing::sqlite_migrated(crate::MIGRATIONS).await;
		let writer = db.clone();
		let (started, ready) = oneshot::channel();
		let (resume, paused) = oneshot::channel();
		let (finished, committed) = oneshot::channel();
		let request = tokio::spawn(run_tile_transaction(async move {
			let tx = writer.begin().await.map_err(|error| error.to_string())?;
			ensure_builtin_source(&tx, SOURCE_NASA_GIBS).await?;
			started.send(()).unwrap();
			paused.await.unwrap();
			tx.commit().await.map_err(|error| error.to_string())?;
			finished.send(()).unwrap();
			Ok(())
		}));

		ready.await.unwrap();
		request.abort();
		assert!(request.await.unwrap_err().is_cancelled());
		resume.send(()).unwrap();
		committed.await.unwrap();
		assert_eq!(AtlasSource::query().count(&db).await.unwrap(), 1);
	}

	#[tokio::test]
	async fn connected_caller_receives_the_tile_transaction_error() {
		let result = run_tile_transaction(async { Err::<(), _>("cache full".to_owned()) }).await;
		assert_eq!(result.unwrap_err(), "cache full");
	}
}
