//! Short-lived grants for a single immutable snapshot. No account, RPC or
//! database handle is available to the agent tools.

mod mcp;

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;

use leptoskit::auth::Auth;
use leptoskit::server::axum::Json;
use leptoskit::server::axum::Router;
use leptoskit::server::axum::extract::ConnectInfo;
use leptoskit::server::axum::extract::DefaultBodyLimit;
use leptoskit::server::axum::extract::Request;
use leptoskit::server::axum::extract::State;
use leptoskit::server::axum::extract::rejection::JsonRejection;
use leptoskit::server::axum::http::HeaderMap;
use leptoskit::server::axum::http::HeaderValue;
use leptoskit::server::axum::http::StatusCode;
use leptoskit::server::axum::http::header;
use leptoskit::server::axum::http::uri::Authority;
use leptoskit::server::axum::middleware;
use leptoskit::server::axum::middleware::Next;
use leptoskit::server::axum::response::IntoResponse;
use leptoskit::server::axum::response::Response;
use leptoskit::server::axum::routing::get;
use leptoskit::server::axum::routing::post;
use leptoskit::server::tokio;
use leptoskit::server::tokio::time::Instant;
use plumb_shared::case::CASE_JSON_LIMIT;
use plumb_shared::investigation::Investigation;
use plumb_shared::investigation::evaluate;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;
use serde_json::json;
use sha2::Digest;
use sha2::Sha256;

use crate::rates::APP_RATES;

const LIFETIME: Duration = Duration::from_secs(1800);
const MAX_GRANTS: usize = 256;
// Leave space for JSON-RPC and client metadata around a full CLI document.
const MAX_BODY: usize = CASE_JSON_LIMIT + 16 * 1024;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CaseInput {
	/// A complete investigation, up to 256 KiB of compact JSON.
	case: Investigation,
}

impl CaseInput {
	fn check_size(&self) -> Result<(), StatusCode> {
		let compact =
			serde_json::to_vec(&self.case).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
		if compact.len() > CASE_JSON_LIMIT {
			return Err(StatusCode::PAYLOAD_TOO_LARGE);
		}
		Ok(())
	}
}

struct Grant {
	expires: Instant,
	snapshot: Investigation,
	proposal: Option<Investigation>,
}

type Key = [u8; 32];
type Grants = Arc<Mutex<HashMap<Key, Grant>>>;

pub(crate) fn routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
	let grants = Grants::default();
	// Reclaim idle snapshots too. Access always checks the deadline itself.
	if let Ok(runtime) = tokio::runtime::Handle::try_current() {
		let weak = Arc::downgrade(&grants);
		runtime.spawn(async move {
			loop {
				tokio::time::sleep(Duration::from_secs(60)).await;
				let Some(grants) = weak.upgrade() else { break };
				prune(&mut grants.lock().expect("agent grants poisoned"));
			}
		});
	}
	Router::new()
		.route("/agent/pair", post(pair).delete(revoke))
		.route("/agent/proposal", get(proposal))
		.route("/mcp", post(mcp::handle))
		.layer(DefaultBodyLimit::max(MAX_BODY))
		.layer(middleware::from_fn(protect))
		.with_state(grants)
}

fn prune(grants: &mut HashMap<Key, Grant>) {
	let now = Instant::now();
	grants.retain(|_, grant| grant.expires > now);
}

fn allowed_origin(request: &Request) -> bool {
	let headers = request.headers();
	if headers
		.get_all("sec-fetch-site")
		.iter()
		.any(|site| site != "same-origin" && site != "none")
	{
		return false;
	}
	let mut origins = headers.get_all(header::ORIGIN).iter();
	let Some(origin) = origins.next() else {
		return true; // Native MCP clients generally omit Origin.
	};
	if origins.next().is_some() {
		return false;
	}
	if let Some(expected) = request.extensions().get::<Auth>().and_then(Auth::origin) {
		return origin == expected;
	}
	// Without an explicitly configured site, trust only the local development
	// listener. Comparing an arbitrary Origin to Host alone permits DNS rebinding.
	let Some(host) = headers.get(header::HOST).and_then(|h| h.to_str().ok()) else {
		return false;
	};
	let Ok(authority) = host.parse::<Authority>() else {
		return false;
	};
	matches!(authority.host(), "localhost" | "127.0.0.1" | "[::1]")
		&& !host.contains('@')
		&& origin.as_bytes().strip_prefix(b"http://") == Some(host.as_bytes())
}

async fn protect(mut request: Request, next: Next) -> Response {
	for (name, value) in request.headers_mut() {
		if name == header::AUTHORIZATION {
			value.set_sensitive(true);
		}
	}
	let address = request
		.extensions()
		.get::<ConnectInfo<SocketAddr>>()
		.map(|peer| peer.0.ip());
	let mut response = if !allowed_origin(&request) {
		StatusCode::FORBIDDEN.into_response()
	} else if request.uri().query().is_some() {
		StatusCode::BAD_REQUEST.into_response()
	} else if let Err(error) = APP_RATES.http(None, address).await {
		let mut response = StatusCode::TOO_MANY_REQUESTS.into_response();
		if let Some(wait) = error.retry_after() {
			let seconds = wait.as_secs() + u64::from(wait.subsec_nanos() > 0);
			response
				.headers_mut()
				.insert(header::RETRY_AFTER, seconds.into());
		}
		response
	} else {
		next.run(request).await
	};
	response
		.headers_mut()
		.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
	if response.status() == StatusCode::UNAUTHORIZED {
		response
			.headers_mut()
			.insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
	}
	response
}

fn bearer(headers: &HeaderMap) -> Option<Key> {
	let mut values = headers.get_all(header::AUTHORIZATION).iter();
	let (scheme, token) = values.next()?.to_str().ok()?.split_once(' ')?;
	if values.next().is_some()
		|| !scheme.eq_ignore_ascii_case("Bearer")
		|| token.len() != 64
		|| !token.bytes().all(|b| b.is_ascii_hexdigit())
	{
		return None;
	}
	Some(Sha256::digest(token).into())
}

// Selection and access are atomic with respect to revoke. Never hand a grant
// reference to an async task, or hold the lock across validation or I/O.
fn access<T>(
	grants: &Grants,
	headers: &HeaderMap,
	action: impl FnOnce(&mut Grant) -> T,
) -> Option<T> {
	let key = bearer(headers)?;
	let mut grants = grants.lock().expect("agent grants poisoned");
	let grant = grants.get_mut(&key)?;
	(grant.expires > Instant::now()).then(|| action(grant))
}

async fn pair(
	State(grants): State<Grants>,
	input: Result<Json<CaseInput>, JsonRejection>,
) -> Result<Json<Value>, StatusCode> {
	let Json(input) = input.map_err(|error| error.status())?;
	input.check_size()?;
	let case = input.case;
	evaluate(&case).map_err(|_| StatusCode::UNPROCESSABLE_ENTITY)?;
	let mut random = [0; 32];
	getrandom::fill(&mut random).map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
	let token = hex::encode(random);
	let key = Sha256::digest(&token).into();
	let mut grants = grants.lock().expect("agent grants poisoned");
	prune(&mut grants);
	if grants.len() >= MAX_GRANTS || grants.contains_key(&key) {
		return Err(StatusCode::SERVICE_UNAVAILABLE);
	}
	grants.insert(
		key,
		Grant {
			expires: Instant::now() + LIFETIME,
			snapshot: case,
			proposal: None,
		},
	);
	Ok(Json(
		json!({"token": token, "expires_in": LIFETIME.as_secs()}),
	))
}

async fn proposal(
	State(grants): State<Grants>,
	headers: HeaderMap,
) -> Result<Json<Value>, StatusCode> {
	let proposal = access(&grants, &headers, |grant| grant.proposal.clone())
		.ok_or(StatusCode::UNAUTHORIZED)?;
	Ok(Json(json!({"proposal": proposal})))
}

async fn revoke(
	State(grants): State<Grants>,
	headers: HeaderMap,
) -> Result<StatusCode, StatusCode> {
	let key = bearer(&headers).ok_or(StatusCode::UNAUTHORIZED)?;
	let grant = grants.lock().expect("agent grants poisoned").remove(&key);
	if grant.is_some_and(|grant| grant.expires > Instant::now()) {
		Ok(StatusCode::NO_CONTENT)
	} else {
		Err(StatusCode::UNAUTHORIZED)
	}
}
