//! Backend implementation, kept out of browser and native application bundles.
//!
//! The server's RPC and health endpoints.

#[cfg(feature = "server")]
use leptoskit::db::Db;
#[cfg(feature = "server")]
use leptoskit::rpc::server::RateLimit;
#[cfg(feature = "server")]
use leptoskit::rpc::server::Server;
#[cfg(feature = "server")]
use leptoskit::server::axum;

pub mod rpc;

/// The app's queries and mutations, run on `db`. Every caller is anonymous
/// until [`Server::identify`] says who they are; [`Server::live`] serves the
/// same operations over the live socket.
///
/// Each caller may make 120 calls a minute from an address nobody is signed
/// in from, or 600 once signed in, over HTTP and the live socket together;
/// past that they are answered `429` with how long to wait. Tune it with
/// `RateLimit::new().anonymous(…)` and `.signed_in(…)`, and narrow one
/// operation with `#[rpc::mutation(rate_limit = 5 / 1h)]`. Behind a proxy,
/// add `.client_ip_header("…")` with the header it sets, so callers are
/// counted by their own address rather than the proxy's.
#[cfg(feature = "server")]
pub fn operations(db: Db) -> Server {
	Server::new(db).rate_limit(RateLimit::new())
}

/// Installs `POST /api/<name>` for every query and mutation in
/// `operations`, and the backend's own axum routes.
#[cfg(feature = "server")]
pub fn router<S>(operations: &Server) -> axum::Router<S>
where
	S: Clone + Send + Sync + 'static,
{
	operations.router()
}

#[cfg(feature = "server")]
mod bundle;

#[cfg(feature = "server")]
pub use bundle::publish_bundled_cases;
#[cfg(feature = "server")]
pub use bundle::publish_cases;
