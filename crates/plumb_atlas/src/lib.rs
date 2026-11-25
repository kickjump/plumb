//! Plumb atlas service: a living map data store with versioned features through
//! time, Copernicus GLO-30 terrain elevation tiles, and a pull-through NASA GIBS
//! imagery cache.
//!
//! This crate works in two modes:
//! - Without the `service` feature, it exports the typed operation structs,
//!   shared data types, tile math, and elevation codec so the app and clients
//!   can call the service without compiling database or HTTP server code.
//! - With the `service` feature enabled (used by the `plumb_atlas` service
//!   binary, CLI commands, and integration tests), it compiles the SQLite
//!   storage layer, source adapters, background ingestion jobs, and HTTP tile
//!   endpoints.

#[cfg(feature = "service")]
pub mod context_ingest;
pub mod context_ops;
pub mod elevation;
#[cfg(feature = "service")]
pub mod eonet;
pub mod events;
#[cfg(feature = "service")]
pub mod feature_tiles;
pub mod feature_wire;
#[cfg(feature = "service")]
pub mod gdelt;
pub mod gibs;
#[cfg(feature = "service")]
pub mod ground;
pub mod ground_wire;
#[cfg(feature = "service")]
pub mod http_client;
#[cfg(feature = "service")]
pub mod ingest;
pub mod ops;
#[cfg(feature = "service")]
pub mod osm;
pub mod schema;
#[cfg(feature = "service")]
pub mod terrain;
#[cfg(feature = "service")]
pub mod tiles;
pub mod types;
#[cfg(feature = "service")]
pub mod usgs;
#[cfg(feature = "service")]
pub mod wikipedia;

/// The service name declared under `[services.atlas]` in `leptoskit.toml`.
pub const SERVICE: &str = "atlas";

#[cfg(feature = "service")]
pub use schema::MIGRATIONS;

/// Builds the complete Axum router for the `atlas` service under
/// `/_leptoskit/services/atlas`: typed RPC operations, live WebSocket queries,
/// immutable stored tile endpoints, and the pull-through NASA GIBS cache.
///
/// Start the returned [`leptoskit_rpc::server::Live`] handle before serving.
#[cfg(feature = "service")]
pub fn routes(
	db: leptoskit_db::Db,
	origin: Option<&str>,
	runtime: ingest::AtlasRuntime,
) -> (leptoskit_axum::axum::Router, leptoskit_rpc::server::Live) {
	use leptoskit_rpc::server::Anonymous;
	use leptoskit_rpc::server::ServiceCallers;

	routes_with(db, origin, runtime, ServiceCallers::for_service(Anonymous))
}

/// Like [`routes`], with explicit caller identification for tests.
#[cfg(feature = "service")]
pub fn routes_with(
	db: leptoskit_db::Db,
	origin: Option<&str>,
	runtime: ingest::AtlasRuntime,
	callers: leptoskit_rpc::server::ServiceCallers<leptoskit_rpc::server::Anonymous>,
) -> (leptoskit_axum::axum::Router, leptoskit_rpc::server::Live) {
	let server = leptoskit_rpc::server::Server::new(db.clone())
		.service(SERVICE)
		.identify(callers);

	let live = match origin {
		Some(origin) => server.live().origin(origin),
		None => server.live(),
	};

	let nested = server
		.router()
		.merge(live.router())
		.merge(tiles::tile_router(db, runtime));

	let router =
		leptoskit_axum::axum::Router::new().nest(&leptoskit_rpc::service_prefix(SERVICE), nested);
	(router, live)
}
