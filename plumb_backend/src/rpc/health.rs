//! The backend's server functions. `#[api]` publishes each one, so the RPC
//! spec and the clients `leptoskit rpc generate` writes describe it.

use leptoskit::rpc::api;
use leptoskit::rpc::server_fn::ServerFnError;
use leptoskit::rpc::server_fn::codec::GetUrl;
use leptoskit::rpc::server_fn::server;
use plumb_shared::Health;

/// Reports whether the backend is ready to receive requests.
#[api(crate = "leptoskit::rpc", tag = "health")]
// `name` keeps the struct `#[server]` generates apart from the `Health` it
// returns.
#[server(name = CheckHealth, endpoint = "health", input = GetUrl)]
pub async fn health() -> Result<Health, ServerFnError> {
	Ok(Health { ready: true })
}
