//! Plain HTTP `GET` endpoints for serving immutable stored tiles and the
//! pull-through NASA GIBS satellite imagery cache.
//!
//! # Routes (mounted under `/_leptoskit/services/atlas`)
//!
//! - `GET /features/{z}/{x}/{y}` — resolves the current survey revision of a
//!   drawing tile to its immutable stored URL, or returns 404 for no survey.
//! - `GET /tiles/{layer}/{time_key}/{z}/{x}/{y}` — serves any stored raster or
//!   terrain tile (e.g. `/tiles/copernicus-glo-30/static/12/2098/1351.png`) from
//!   `atlas_tiles` with `Cache-Control: public, max-age=31536000, immutable`
//!   and a strong SHA-256 `ETag`.
//! - `GET /gibs/{layer}/{date}/{z}/{row}/{col}` — pull-through cache for NASA
//!   GIBS EPSG:4326 WMTS tiles (accepting an optional `.jpeg`/`.png` suffix on
//!   `{col}`). Serves from `atlas_tiles` on hit (`X-Atlas-Cache: HIT`) without
//!   touching the network, or fetches and persists from NASA GIBS on miss
//!   (`X-Atlas-Cache: MISS`).

use std::sync::Arc;

use leptoskit_axum::axum::Router;
use leptoskit_axum::axum::body::Body;
use leptoskit_axum::axum::extract::Path;
use leptoskit_axum::axum::extract::State;
use leptoskit_axum::axum::http::HeaderMap;
use leptoskit_axum::axum::http::HeaderName;
use leptoskit_axum::axum::http::HeaderValue;
use leptoskit_axum::axum::http::StatusCode;
use leptoskit_axum::axum::http::header;
use leptoskit_axum::axum::response::IntoResponse;
use leptoskit_axum::axum::response::Response;
use leptoskit_axum::axum::routing::get;
use leptoskit_db::Db;

use crate::elevation::XyzTile;
use crate::feature_tiles::feature_tile;
use crate::feature_wire::FEATURE_LAYER;
use crate::feature_wire::FEATURE_ZOOM;
use crate::ingest::AtlasRuntime;
use crate::ingest::fetch_or_get_gibs_tile;
use crate::ingest::tile_key;
use crate::schema::AtlasTile;

/// Immutable caching directive for content-addressed / dated tiles that never change.
pub const IMMUTABLE_CACHE_CONTROL: &str = "public, max-age=31536000, immutable";

#[derive(Clone)]
struct TileRouterState {
	db: Db,
	runtime: Arc<AtlasRuntime>,
}

/// Builds the Axum router serving feature tiles, terrain and the pull-through GIBS cache.
pub fn tile_router(db: Db, runtime: AtlasRuntime) -> Router {
	let state = TileRouterState {
		db,
		runtime: Arc::new(runtime),
	};

	Router::new()
		.route("/features/{z}/{x}/{y}", get(get_feature_tile))
		.route(
			"/tiles/{layer}/{time_key}/{z}/{x}/{y}",
			get(get_stored_tile),
		)
		.route(
			"/gibs/{layer}/{date}/{z}/{row}/{col}",
			get(get_or_fetch_gibs_tile),
		)
		.with_state(state)
}

async fn get_feature_tile(
	State(state): State<TileRouterState>,
	Path((z, x, y)): Path<(u8, u32, u32)>,
) -> Response {
	if z != FEATURE_ZOOM || x >= 1 << z || y >= 1 << z {
		return tile_status(StatusCode::BAD_REQUEST, "invalid feature tile address");
	}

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
		Err(_) => {
			tile_status(
				StatusCode::INTERNAL_SERVER_ERROR,
				"feature tile could not be built",
			)
		}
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
	State(state): State<TileRouterState>,
	Path((layer, time_key, z, x, y_raw)): Path<(String, String, i32, i32, String)>,
	headers: HeaderMap,
) -> Response {
	let Ok(y) = parse_coord_with_optional_ext(&y_raw) else {
		return (StatusCode::BAD_REQUEST, "invalid tile y coordinate").into_response();
	};

	let key = tile_key(&layer, &time_key, z, x, y);
	let tile = match AtlasTile::query()
		.filter(|row| row.tile_key.eq(key.clone()))
		.first(&state.db)
		.await
	{
		Ok(Some(tile)) => tile,
		Ok(None) => return tile_status(StatusCode::NOT_FOUND, "tile not found"),
		Err(error) => {
			return (
				StatusCode::INTERNAL_SERVER_ERROR,
				format!("tile lookup failed: {error}"),
			)
				.into_response();
		}
	};

	tile_response(&tile, true, &headers)
}

async fn get_or_fetch_gibs_tile(
	State(state): State<TileRouterState>,
	Path((layer, date, z, row, col_raw)): Path<(String, String, u8, u32, String)>,
	headers: HeaderMap,
) -> Response {
	let Ok(col_i32) = parse_coord_with_optional_ext(&col_raw) else {
		return (StatusCode::BAD_REQUEST, "invalid GIBS column").into_response();
	};
	let Ok(col) = u32::try_from(col_i32) else {
		return (StatusCode::BAD_REQUEST, "negative GIBS column").into_response();
	};

	match fetch_or_get_gibs_tile(&state.db, &state.runtime, &layer, &date, z, row, col).await {
		Ok(outcome) => tile_response(&outcome.tile, outcome.cache_hit, &headers),
		Err(message) => {
			let status = if message.starts_with("unsupported")
				|| message.starts_with("invalid")
				|| message.contains("out of range")
			{
				StatusCode::BAD_REQUEST
			} else {
				StatusCode::BAD_GATEWAY
			};
			tile_status(status, &message)
		}
	}
}

fn parse_coord_with_optional_ext(raw: &str) -> Result<i32, ()> {
	let stem = raw.split('.').next().unwrap_or(raw);
	stem.parse::<i32>().map_err(|_| ())
}

fn tile_response(tile: &AtlasTile, cache_hit: bool, request_headers: &HeaderMap) -> Response {
	let quoted_etag = format!("\"{}\"", tile.etag);
	let cache_header = if cache_hit { "HIT" } else { "MISS" };

	if request_headers
		.get(header::IF_NONE_MATCH)
		.and_then(|v| v.to_str().ok())
		.is_some_and(|inm| inm.trim() == quoted_etag || inm.trim() == tile.etag)
	{
		let mut builder = Response::builder()
			.status(StatusCode::NOT_MODIFIED)
			.header(header::CACHE_CONTROL, IMMUTABLE_CACHE_CONTROL)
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
		.header(header::CACHE_CONTROL, IMMUTABLE_CACHE_CONTROL)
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
		.body(Body::from(tile.data.clone()))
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
