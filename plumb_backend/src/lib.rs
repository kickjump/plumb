//! Backend implementation, kept out of browser and native application bundles.
//!
//! The server's RPC and health endpoints.

#[cfg(feature = "server")]
use leptoskit::db::Db;
#[cfg(feature = "server")]
use leptoskit::rpc::server::Server;
#[cfg(feature = "server")]
use leptoskit::server::axum;

#[cfg(feature = "server")]
mod narration;
#[cfg(feature = "server")]
mod rates;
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
	Server::new(db).rate_limit(rates::APP_RATES.rpc())
}

/// Installs the RPC and walkthrough audio routes.
///
/// Wrap these routes in the sign-in layer so the audio handlers receive a
/// database scoped to the caller, including anonymous readers.
#[cfg(feature = "server")]
pub fn router<S>(operations: &Server) -> axum::Router<S>
where
	S: Clone + Send + Sync + 'static,
{
	narration::start_cleanup(operations.db().clone());
	operations.router().merge(narration::routes(
		narration::Narrator::from_env(),
		rates::APP_RATES.clone(),
	))
}

#[cfg(feature = "server")]
pub use plumb_db::import_bundled_cases as publish_bundled_cases;
