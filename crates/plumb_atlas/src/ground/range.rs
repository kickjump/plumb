use std::path::Path as FilePath;
use std::sync::Arc;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;
use std::time::Duration;

use leptoskit_axum::axum::Router;
use leptoskit_axum::axum::extract::Path;
use leptoskit_axum::axum::extract::State;
use leptoskit_axum::axum::http::HeaderMap;
use leptoskit_axum::axum::http::Method;
use leptoskit_axum::axum::http::StatusCode;
use leptoskit_axum::axum::http::header;
use leptoskit_axum::axum::response::IntoResponse;
use leptoskit_axum::axum::response::Response;
use leptoskit_axum::axum::routing::get;
use reqwest::Client;
use reqwest::Url;

use crate::http_client::ATLAS_USER_AGENT;

const MAX_REQUESTS: usize = 256;
const MAX_TRANSFER: usize = 96 * 1024 * 1024;
const MAX_RANGE: usize = 16 * 1024 * 1024;

/// GDAL reads only from this temporary loopback endpoint. Only the relay can
/// read the original URLs, with redirects and ambient proxies disabled.
pub(super) struct RangeRelay {
	pub urls: Vec<Url>,
	task: tokio::task::JoinHandle<()>,
}

impl RangeRelay {
	pub async fn start(assets: Vec<Url>) -> Result<Self, String> {
		if !assets.iter().all(allowed_asset) {
			return Err("unexpected COG asset address".to_owned());
		}
		let client = asset_client()
			.https_only(true)
			.build()
			.map_err(|error| error.to_string())?;
		let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
			.await
			.map_err(|error| error.to_string())?;
		let prefix = format!(
			"http://{}/{}",
			listener.local_addr().map_err(|error| error.to_string())?,
			uuid::Uuid::new_v4()
		);
		let urls = (0..assets.len())
			.map(|index| Url::parse(&format!("{prefix}/{index}.tif")))
			.collect::<Result<Vec<_>, _>>()
			.map_err(|error| error.to_string())?;
		let route = Url::parse(&prefix).map_err(|error| error.to_string())?;
		let router = Router::new()
			.route(&format!("{}/{{file}}", route.path()), get(serve_range))
			.with_state(Arc::new(Transfer {
				client,
				assets,
				requests: AtomicUsize::new(MAX_REQUESTS),
				bytes: AtomicUsize::new(MAX_TRANSFER),
			}));
		let task = tokio::spawn(async move {
			let _ = leptoskit_axum::axum::serve(listener, router).await;
		});
		Ok(Self { urls, task })
	}
}

fn asset_client() -> reqwest::ClientBuilder {
	Client::builder()
		.no_proxy()
		.redirect(reqwest::redirect::Policy::none())
		.user_agent(ATLAS_USER_AGENT)
		.connect_timeout(Duration::from_secs(10))
		.timeout(Duration::from_secs(35))
}

impl Drop for RangeRelay {
	fn drop(&mut self) {
		self.task.abort();
	}
}

struct Transfer {
	client: Client,
	assets: Vec<Url>,
	requests: AtomicUsize,
	bytes: AtomicUsize,
}

fn allowed_asset(url: &Url) -> bool {
	url.scheme() == "https"
		&& url.port().is_none()
		&& url.username().is_empty()
		&& url.password().is_none()
		&& url.query().is_none()
		&& url.fragment().is_none()
		&& FilePath::new(url.path())
			.extension()
			.is_some_and(|extension| extension.eq_ignore_ascii_case("tif"))
		&& match url.host_str() {
			Some("sentinel-cogs.s3.us-west-2.amazonaws.com") => {
				url.path().starts_with("/sentinel-s2-l2a-cogs/")
			}
			Some("data.source.coop") => url.path().starts_with("/nthh/naip/"),
			_ => false,
		}
}

async fn serve_range(
	State(transfer): State<Arc<Transfer>>,
	Path(file): Path<String>,
	method: Method,
	headers: HeaderMap,
) -> Response {
	let asset = file
		.strip_suffix(".tif")
		.and_then(|index| index.parse::<usize>().ok())
		.and_then(|index| transfer.assets.get(index));
	let Some(asset) = asset else {
		return StatusCode::NOT_FOUND.into_response();
	};
	let head = method == Method::HEAD;
	let mut request = transfer.client.request(method, asset.clone());
	let budget = if head {
		0
	} else {
		let range = headers
			.get(header::RANGE)
			.and_then(|value| value.to_str().ok());
		let Some((range, budget)) = range.and_then(bounded_range) else {
			return StatusCode::RANGE_NOT_SATISFIABLE.into_response();
		};
		request = request.header(header::RANGE, range);
		budget
	};
	if !reserve(&transfer.requests, 1) || !reserve(&transfer.bytes, budget) {
		return StatusCode::PAYLOAD_TOO_LARGE.into_response();
	}
	let Ok(mut upstream) = request.send().await else {
		return StatusCode::BAD_GATEWAY.into_response();
	};
	let expected = if head {
		StatusCode::OK
	} else {
		StatusCode::PARTIAL_CONTENT
	};
	if upstream.status() != expected {
		return StatusCode::BAD_GATEWAY.into_response();
	}
	if !head
		&& upstream
			.content_length()
			.is_some_and(|length| length > budget as u64)
	{
		return StatusCode::BAD_GATEWAY.into_response();
	}
	let mut response = Response::builder().status(expected);
	for header in [
		header::CONTENT_LENGTH,
		header::CONTENT_RANGE,
		header::ACCEPT_RANGES,
	] {
		if let Some(value) = upstream.headers().get(&header) {
			response = response.header(header, value);
		}
	}
	let mut body = Vec::new();
	if !head {
		loop {
			match upstream.chunk().await {
				Ok(Some(chunk)) if chunk.len() <= budget - body.len() => {
					body.extend_from_slice(&chunk);
				}
				Ok(None) => break,
				_ => return StatusCode::BAD_GATEWAY.into_response(),
			}
		}
	}
	response
		.body(body.into())
		.unwrap_or_else(|_| StatusCode::BAD_GATEWAY.into_response())
}

fn bounded_range(range: &str) -> Option<(&str, usize)> {
	let (start, end) = range.strip_prefix("bytes=")?.split_once('-')?;
	let start = start.parse::<u64>().ok()?;
	let end = end.parse::<u64>().ok()?;
	let len = usize::try_from(end.checked_sub(start)?.checked_add(1)?).ok()?;
	(len <= MAX_RANGE).then_some((range, len))
}

fn reserve(remaining: &AtomicUsize, bytes: usize) -> bool {
	let mut left = remaining.load(Ordering::Relaxed);
	while let Some(next) = left.checked_sub(bytes) {
		match remaining.compare_exchange_weak(left, next, Ordering::Relaxed, Ordering::Relaxed) {
			Ok(_) => return true,
			Err(current) => left = current,
		}
	}
	false
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn cog_bounds_reject_excess_ranges_and_addresses() {
		assert_eq!(bounded_range("bytes=10-19"), Some(("bytes=10-19", 10)));
		for range in ["bytes=0-", "bytes=0-1,7-8", "bytes=0-99999999", "bytes=5-4"] {
			assert_eq!(bounded_range(range), None);
		}
		let budget = AtomicUsize::new(16);
		assert!(reserve(&budget, 10));
		assert!(!reserve(&budget, 7));
		assert!(reserve(&budget, 6));
		assert!(!allowed_asset(
			&Url::parse("https://data.source.coop.example/nthh/naip/cutout.tif").unwrap()
		));
		assert!(!allowed_asset(
			&Url::parse("https://operator@data.source.coop/nthh/naip/cutout.tif").unwrap()
		));
	}

	#[tokio::test]
	async fn cog_transport_refuses_redirects() {
		use leptoskit_axum::axum::response::Redirect;
		let hits = Arc::new(AtomicUsize::new(0));
		let count = Arc::clone(&hits);
		let router = Router::new()
			.route(
				"/input",
				get(|| async { Redirect::temporary("/different-asset") }),
			)
			.route(
				"/different-asset",
				get(move || {
					let count = Arc::clone(&count);
					async move {
						count.fetch_add(1, Ordering::Relaxed);
						StatusCode::PARTIAL_CONTENT
					}
				}),
			);
		let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
		let asset = format!("http://{}/input", listener.local_addr().unwrap());
		let task = tokio::spawn(async move {
			leptoskit_axum::axum::serve(listener, router).await.unwrap();
		});
		let response = asset_client()
			.build()
			.unwrap()
			.get(asset)
			.header(header::RANGE, "bytes=0-15")
			.send()
			.await;
		task.abort();
		assert_eq!(response.unwrap().status(), StatusCode::TEMPORARY_REDIRECT);
		assert_eq!(hits.load(Ordering::Relaxed), 0);
	}
}
