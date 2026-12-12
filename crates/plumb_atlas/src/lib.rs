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

/// The service name shared by RPC, live queries, jobs and the public URL prefix.
pub const SERVICE: &str = "atlas";

#[cfg(feature = "service")]
pub use schema::MIGRATIONS;

/// Builds the selected roles' Axum routes for the `atlas` service under
/// `/_leptoskit/services/atlas`: typed RPC operations, live WebSocket queries,
/// immutable stored tile endpoints, and the pull-through NASA GIBS cache.
///
/// Start the returned [`leptoskit_rpc::server::Live`] handle for the live role.
/// The web role installs Atlas as the SDK's in-process RPC server. Hosts
/// embedding Atlas must install their app server again before rendering.
#[cfg(feature = "service")]
pub fn routes(
	db: leptoskit_db::Db,
	origin: Option<&str>,
	runtime: ingest::AtlasRuntime,
	roles: leptoskit_rpc::server::Roles,
) -> (leptoskit_axum::axum::Router, leptoskit_rpc::server::Live) {
	use leptoskit_rpc::server::Anonymous;
	use leptoskit_rpc::server::ServiceCallers;

	routes_with(
		db,
		origin,
		runtime,
		ServiceCallers::for_service(Anonymous),
		roles,
	)
}

/// Like [`routes`], with explicit caller identification for tests.
#[cfg(feature = "service")]
pub fn routes_with(
	db: leptoskit_db::Db,
	origin: Option<&str>,
	runtime: ingest::AtlasRuntime,
	callers: leptoskit_rpc::server::ServiceCallers<leptoskit_rpc::server::Anonymous>,
	roles: leptoskit_rpc::server::Roles,
) -> (leptoskit_axum::axum::Router, leptoskit_rpc::server::Live) {
	let server = leptoskit_rpc::server::Server::new(db.clone())
		.service(SERVICE)
		.identify(callers);

	let live = match origin {
		Some(origin) => server.live().origin(origin),
		None => server.live(),
	};

	let mut nested = leptoskit_axum::axum::Router::new();
	if roles.web() {
		nested = server.router().merge(tiles::tile_router(db, runtime));
	}
	if roles.live() {
		nested = nested.merge(live.router());
	}

	let router =
		leptoskit_axum::axum::Router::new().nest(&leptoskit_rpc::service_prefix(SERVICE), nested);
	(router, live)
}

/// Configures workers for the Atlas database, independent of the installed SSR server.
#[cfg(feature = "service")]
pub fn jobs(db: leptoskit_db::Db, runtime: ingest::AtlasRuntime) -> leptoskit_rpc::server::Jobs {
	leptoskit_rpc::server::Jobs::new(db)
		.service(Some(SERVICE))
		.workers(2)
		.queue("ingest", 2)
		.state(runtime)
}
