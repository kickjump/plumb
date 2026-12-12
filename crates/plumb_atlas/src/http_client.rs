//! Polite HTTP client with per-host concurrency limits, bounded exponential
//! backoff, and a persistent raw-response cache outside the repository.

use std::collections::BTreeMap;
use std::collections::HashMap;
use std::env;
use std::net::IpAddr;
use std::net::Ipv4Addr;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use std::time::Duration;

use chrono::DateTime;
use chrono::Utc;
use reqwest::Client;
use reqwest::Method;
use reqwest::StatusCode;
use serde::Deserialize;
use serde::Serialize;
use sha2::Digest;
use sha2::Sha256;
use tokio::sync::Semaphore;

/// Generic client identifier sent on every outbound request.
///
/// Intentionally carries no personal, machine, or repository information.
pub const ATLAS_USER_AGENT: &str = "map-data-client/1.0";

/// Maximum concurrent in-flight requests allowed per upstream host.
pub const MAX_CONCURRENT_PER_HOST: usize = 2;

/// Maximum attempts per request (1 initial attempt + 4 retries).
pub const DEFAULT_MAX_ATTEMPTS: u32 = 5;

/// Response returned by [`PoliteHttpClient`], either from the disk cache or the network.
#[derive(Clone, Debug)]
pub struct CachedHttpResponse {
	/// HTTP status code (typically `200`).
	pub status: u16,
	/// Response body bytes.
	pub body: Vec<u8>,
	/// Selected lowercase response headers preserved in the disk cache.
	pub headers: BTreeMap<String, String>,
	/// Timestamp when the response was originally fetched over the network.
	pub fetched_at: DateTime<Utc>,
	/// Whether this response was served from the on-disk raw cache.
	pub from_cache: bool,
}

impl CachedHttpResponse {
	/// Reads a cached response header by case-insensitive name.
	pub fn header(&self, name: &str) -> Option<&str> {
		self.headers
			.get(&name.to_ascii_lowercase())
			.map(String::as_str)
	}
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct DiskCacheMeta {
	url: String,
	method: String,
	status: u16,
	headers: BTreeMap<String, String>,
	fetched_at: DateTime<Utc>,
}

/// Errors returned by [`PoliteHttpClient`].
#[derive(Debug, thiserror::Error)]
pub enum HttpError {
	/// URL could not be parsed.
	#[error("invalid URL `{0}`")]
	InvalidUrl(String),
	/// Local cache directory could not be resolved or written.
	#[error("atlas cache error: {0}")]
	Cache(String),
	/// Upstream returned a non-success HTTP status.
	#[error("HTTP {status} from {url}: {snippet}")]
	HttpStatus {
		/// HTTP status code.
		status: u16,
		/// Requested URL.
		url: String,
		/// Short body excerpt for diagnostics.
		snippet: String,
	},
	/// Transport failure after exhausting retries.
	#[error("network request to {url} failed after {attempts} attempt(s): {message}")]
	Transport {
		/// Requested URL.
		url: String,
		/// Number of attempts made.
		attempts: u32,
		/// Underlying transport error text.
		message: String,
	},
}

/// Configuration for [`PoliteHttpClient`].
#[derive(Clone, Debug)]
pub struct HttpClientConfig {
	/// Directory where raw upstream responses are cached.
	pub cache_dir: PathBuf,
	/// Maximum concurrent requests per host (clamped to `1..=2`).
	pub max_concurrent_per_host: usize,
	/// Maximum total attempts per request (clamped to `1..=6`).
	pub max_attempts: u32,
	/// Initial exponential backoff delay before the first retry.
	pub base_backoff: Duration,
	/// Maximum backoff delay per retry.
	pub max_backoff: Duration,
	/// Per-request read/total timeout.
	pub request_timeout: Duration,
}

impl HttpClientConfig {
	/// Builds the default polite configuration using `${XDG_CACHE_HOME:-$HOME/.cache}/plumb/atlas`.
	///
	/// # Errors
	///
	/// Returns an error if neither `PLUMB_ATLAS_CACHE`, `XDG_CACHE_HOME`, nor `HOME` is set.
	pub fn default_config() -> Result<Self, HttpError> {
		Ok(Self::for_cache(default_cache_dir()?))
	}

	fn for_cache(cache_dir: PathBuf) -> Self {
		Self {
			cache_dir,
			max_concurrent_per_host: MAX_CONCURRENT_PER_HOST,
			max_attempts: DEFAULT_MAX_ATTEMPTS,
			base_backoff: Duration::from_secs(2),
			max_backoff: Duration::from_secs(30),
			request_timeout: Duration::from_secs(180),
		}
	}
}

/// Resolves the raw-response cache directory outside the repository.
///
/// Honors `PLUMB_ATLAS_CACHE` when explicitly set (for isolated tests), then
/// `${XDG_CACHE_HOME:-$HOME/.cache}/plumb/atlas`.
///
/// # Errors
///
/// Returns an error if no cache root can be determined from the environment.
pub fn default_cache_dir() -> Result<PathBuf, HttpError> {
	if let Some(custom) = env::var_os("PLUMB_ATLAS_CACHE").filter(|v| !v.is_empty()) {
		return Ok(PathBuf::from(custom));
	}

	let base = env::var_os("XDG_CACHE_HOME")
		.filter(|v| !v.is_empty())
		.map(PathBuf::from)
		.or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")))
		.ok_or_else(|| {
			HttpError::Cache(
				"set PLUMB_ATLAS_CACHE, XDG_CACHE_HOME, or HOME for raw response caching"
					.to_owned(),
			)
		})?;

	Ok(base.join("plumb").join("atlas"))
}

type HostAttemptSlot = Arc<tokio::sync::Mutex<Option<tokio::time::Instant>>>;
type HostLastAttemptMap = Arc<Mutex<HashMap<String, HostAttemptSlot>>>;

/// Polite, disk-cached HTTP client shared by all atlas source adapters.
#[derive(Clone)]
pub struct PoliteHttpClient {
	client: Client,
	config: HttpClientConfig,
	offline: bool,
	refresh_cached_gets: bool,
	host_semaphores: Arc<Mutex<HashMap<String, Arc<Semaphore>>>>,
	host_min_intervals: Arc<Mutex<HashMap<String, Duration>>>,
	host_last_attempt: HostLastAttemptMap,
	network_requests: Arc<AtomicU64>,
}

impl PoliteHttpClient {
	/// Creates a new polite HTTP client with the given configuration.
	///
	/// # Errors
	///
	/// Returns an error if the underlying TLS/HTTP client cannot be built.
	pub fn new(mut config: HttpClientConfig) -> Result<Self, HttpError> {
		config.max_concurrent_per_host = config
			.max_concurrent_per_host
			.clamp(1, MAX_CONCURRENT_PER_HOST);
		config.max_attempts = config.max_attempts.clamp(1, 6);

		let client = Client::builder()
			.user_agent(ATLAS_USER_AGENT)
			.no_proxy()
			.referer(false)
			.redirect(reqwest::redirect::Policy::custom(|attempt| {
				if attempt.previous().len() >= 10 {
					return attempt.error("too many atlas redirects");
				}
				if attempt.previous().first().is_some_and(|first| {
					first.scheme() == attempt.url().scheme()
						&& first.host_str() == attempt.url().host_str()
						&& first.port_or_known_default() == attempt.url().port_or_known_default()
				}) {
					attempt.follow()
				} else {
					attempt.error("atlas redirect changed origin")
				}
			}))
			.connect_timeout(Duration::from_secs(15))
			.timeout(config.request_timeout)
			.local_address(IpAddr::V4(Ipv4Addr::UNSPECIFIED))
			.build()
			.map_err(|error| HttpError::Cache(format!("failed to build HTTP client: {error}")))?;

		Ok(Self {
			client,
			config,
			offline: false,
			refresh_cached_gets: false,
			host_semaphores: Arc::new(Mutex::new(HashMap::new())),
			host_min_intervals: Arc::new(Mutex::new(HashMap::new())),
			host_last_attempt: Arc::new(Mutex::new(HashMap::new())),
			network_requests: Arc::new(AtomicU64::new(0)),
		})
	}

	/// Creates a client with ten-second spacing for event and news providers.
	///
	/// # Errors
	///
	/// Returns an error if the cache directory or HTTP client cannot be initialized.
	pub fn with_defaults() -> Result<Self, HttpError> {
		Self::with_cache_dir(default_cache_dir()?)
	}

	pub(crate) fn with_cache_dir(cache_dir: PathBuf) -> Result<Self, HttpError> {
		let client = Self::new(HttpClientConfig::for_cache(cache_dir))?;
		// GDELT DOC 2.0 asks callers to limit requests to at most one every 5 seconds.
		for host in [
			"api.gdeltproject.org",
			"earthquake.usgs.gov",
			"eonet.gsfc.nasa.gov",
			"en.wikipedia.org",
		] {
			client.set_host_min_interval(host, Duration::from_secs(10));
		}
		Ok(client)
	}

	/// Configures a minimum delay between outbound network attempts to `host`.
	pub fn set_host_min_interval(&self, host: impl Into<String>, interval: Duration) {
		let mut guard = self
			.host_min_intervals
			.lock()
			.unwrap_or_else(std::sync::PoisonError::into_inner);
		guard.insert(host.into().to_ascii_lowercase(), interval);
	}

	/// Returns the configured raw-response cache directory.
	pub fn cache_dir(&self) -> &Path {
		&self.config.cache_dir
	}

	/// Reads recorded raw responses and reports a cache miss without making a network request.
	#[must_use]
	pub fn offline(mut self) -> Self {
		self.offline = true;
		self
	}

	/// Refreshes responses requested via [`Self::get_cached`] and replaces their raw cache entries.
	#[must_use]
	pub fn refreshing_gets(mut self) -> Self {
		self.refresh_cached_gets = true;
		self
	}

	/// Returns the number of actual outbound network attempts issued by this client instance.
	pub fn network_request_count(&self) -> u64 {
		self.network_requests.load(Ordering::Relaxed)
	}

	/// Fetches a `GET` URL, returning a cached copy if present on disk.
	///
	/// # Errors
	///
	/// Returns [`HttpError`] on invalid URL, cache I/O failure, non-2xx status,
	/// or exhausted retries.
	pub async fn get_cached(&self, url: &str) -> Result<CachedHttpResponse, HttpError> {
		self.fetch_cached(
			Method::GET,
			url,
			None,
			None,
			None,
			!self.refresh_cached_gets,
		)
		.await
	}

	/// Fetches a `GET` URL while enforcing an upper bound (`max_bytes`) on the
	/// response body size, returning a cached copy if present on disk and within
	/// the byte limit.
	///
	/// # Errors
	///
	/// Returns [`HttpError`] on invalid URL, response exceeding `max_bytes`,
	/// cache I/O failure, non-2xx status, or exhausted retries.
	pub async fn get_cached_bounded(
		&self,
		url: &str,
		max_bytes: usize,
	) -> Result<CachedHttpResponse, HttpError> {
		self.fetch_cached(Method::GET, url, None, None, Some(max_bytes), true)
			.await
	}

	/// Refreshes a bounded GET response from the upstream server and replaces the raw cache entry.
	///
	/// # Errors
	///
	/// Returns an error on HTTP failure, an oversized body, or a failed cache write.
	pub async fn get_fresh_bounded(
		&self,
		url: &str,
		max_bytes: usize,
	) -> Result<CachedHttpResponse, HttpError> {
		self.fetch_cached(Method::GET, url, None, None, Some(max_bytes), false)
			.await
	}

	/// Sends a `POST` with `application/x-www-form-urlencoded` body, cached on disk by request hash.
	///
	/// # Errors
	///
	/// Returns [`HttpError`] on invalid URL, cache I/O failure, non-2xx status,
	/// or exhausted retries.
	pub async fn post_form_cached(
		&self,
		url: &str,
		form_body: &str,
	) -> Result<CachedHttpResponse, HttpError> {
		self.fetch_cached(
			Method::POST,
			url,
			Some("application/x-www-form-urlencoded"),
			Some(form_body.as_bytes()),
			None,
			true,
		)
		.await
	}

	pub(crate) async fn cached_form(
		&self,
		url: &str,
		body: &str,
	) -> Result<CachedHttpResponse, HttpError> {
		let parsed = reqwest::Url::parse(url).map_err(|_| HttpError::InvalidUrl(url.to_owned()))?;
		let host = parsed
			.host_str()
			.ok_or_else(|| HttpError::InvalidUrl(url.to_owned()))?;
		let key = cache_key("POST", url, body.as_bytes());
		let (response, meta) = self.cache_paths(host, &key);
		read_cache_entry(&response, &meta).await?.ok_or_else(|| {
			HttpError::Cache("OSM history response is missing from the local cache".to_owned())
		})
	}

	async fn fetch_cached(
		&self,
		method: Method,
		url: &str,
		content_type: Option<&str>,
		body: Option<&[u8]>,
		max_bytes: Option<usize>,
		reuse_cache: bool,
	) -> Result<CachedHttpResponse, HttpError> {
		let parsed = reqwest::Url::parse(url).map_err(|_| HttpError::InvalidUrl(url.to_owned()))?;
		let host = parsed
			.host_str()
			.ok_or_else(|| HttpError::InvalidUrl(url.to_owned()))?
			.to_ascii_lowercase();

		let key = cache_key(method.as_str(), url, body.unwrap_or(&[]));
		let (body_path, meta_path) = self.cache_paths(&host, &key);

		if reuse_cache
			&& let Some(hit) = read_cache_entry(&body_path, &meta_path).await?
			&& max_bytes.is_none_or(|limit| hit.body.len() <= limit)
		{
			return Ok(hit);
		}
		if self.offline {
			return Err(HttpError::Cache(format!(
				"no reusable recorded response for {url}"
			)));
		}

		let semaphore = self.host_semaphore(&host);
		let _permit = semaphore
			.acquire_owned()
			.await
			.map_err(|_| HttpError::Cache("host semaphore closed".to_owned()))?;

		// Re-check disk cache after acquiring the per-host permit in case a
		// sibling task just finished downloading the exact same request.
		if reuse_cache
			&& let Some(hit) = read_cache_entry(&body_path, &meta_path).await?
			&& max_bytes.is_none_or(|limit| hit.body.len() <= limit)
		{
			return Ok(hit);
		}

		let entry = self
			.send_with_retries(&host, &method, url, content_type, body, max_bytes)
			.await?;
		write_cache_entry(
			&body_path,
			&meta_path,
			&DiskCacheMeta {
				url: url.to_owned(),
				method: method.as_str().to_owned(),
				status: entry.status,
				headers: entry.headers.clone(),
				fetched_at: entry.fetched_at,
			},
			&entry.body,
		)
		.await?;
		Ok(entry)
	}

	// The atlas database is the write cache for imagery; this also reuses earlier raw downloads.
	pub(crate) async fn get_tile(
		&self,
		url: &str,
		max_bytes: usize,
		reuse: impl FnOnce(&CachedHttpResponse) -> bool,
	) -> Result<CachedHttpResponse, HttpError> {
		let parsed = reqwest::Url::parse(url).map_err(|_| HttpError::InvalidUrl(url.to_owned()))?;
		let host = parsed
			.host_str()
			.ok_or_else(|| HttpError::InvalidUrl(url.to_owned()))?
			.to_ascii_lowercase();
		{
			let key = cache_key("GET", url, &[]);
			let (body, meta) = self.cache_paths(&host, &key);
			if tokio::fs::metadata(&body)
				.await
				.is_ok_and(|file| file.len() <= max_bytes as u64)
				&& let Some(cached) = read_cache_entry(&body, &meta).await?
				&& cached.body.len() <= max_bytes
				&& reuse(&cached)
			{
				return Ok(cached);
			}
		}
		let semaphore = self.host_semaphore(&host);
		let _permit = semaphore
			.acquire()
			.await
			.map_err(|_| HttpError::Cache("host semaphore closed".to_owned()))?;
		self.send_with_retries(&host, &Method::GET, url, None, None, Some(max_bytes))
			.await
	}

	async fn send_with_retries(
		&self,
		host: &str,
		method: &Method,
		url: &str,
		content_type: Option<&str>,
		body: Option<&[u8]>,
		max_bytes: Option<usize>,
	) -> Result<CachedHttpResponse, HttpError> {
		let mut last_error: Option<HttpError> = None;
		let min_interval = self.host_min_interval(host);

		for attempt in 1..=self.config.max_attempts {
			self.pace_host(host, min_interval).await;
			self.network_requests.fetch_add(1, Ordering::Relaxed);
			let mut req = self.client.request(method.clone(), url);

			if let Some(ct) = content_type {
				req = req.header(reqwest::header::CONTENT_TYPE, ct);
			}

			if let Some(payload) = body {
				req = req.body(payload.to_vec());
			}

			match req.send().await {
				Ok(response) => {
					let status = response.status();
					let retry_after = parse_retry_after(&response);
					let headers = extract_headers(&response);

					if status.is_success() {
						let failure = |message| {
							HttpError::Transport {
								url: url.to_owned(),
								attempts: attempt,
								message,
							}
						};
						let bytes = read_response_body(response, max_bytes)
							.await
							.map_err(failure)?;
						self.record_host_completion(host, min_interval).await;
						return Ok(CachedHttpResponse {
							status: status.as_u16(),
							body: bytes,
							headers,
							fetched_at: Utc::now(),
							from_cache: false,
						});
					}

					let snippet = read_error_snippet(response, max_bytes).await;
					self.record_host_completion(host, min_interval).await;

					let err = HttpError::HttpStatus {
						status: status.as_u16(),
						url: url.to_owned(),
						snippet,
					};

					if !is_retryable_status(status) || attempt == self.config.max_attempts {
						return Err(err);
					}

					last_error = Some(err);
					let delay = self.retry_delay_for_host(attempt, retry_after, min_interval);
					tokio::time::sleep(delay).await;
				}
				Err(error) => {
					let err = HttpError::Transport {
						url: url.to_owned(),
						attempts: attempt,
						message: error.to_string(),
					};

					if attempt == self.config.max_attempts {
						return Err(err);
					}

					last_error = Some(err);
					let delay = self.backoff_delay(attempt, None);
					tokio::time::sleep(delay).await;
				}
			}
		}

		Err(last_error.unwrap_or_else(|| {
			HttpError::Transport {
				url: url.to_owned(),
				attempts: self.config.max_attempts,
				message: "request failed without response".to_owned(),
			}
		}))
	}

	fn host_min_interval(&self, host: &str) -> Option<Duration> {
		let guard = self
			.host_min_intervals
			.lock()
			.unwrap_or_else(std::sync::PoisonError::into_inner);
		guard.get(host).copied()
	}

	fn retry_delay_for_host(
		&self,
		attempt: u32,
		retry_after: Option<Duration>,
		min_interval: Option<Duration>,
	) -> Duration {
		let mut delay = self.backoff_delay(attempt, retry_after);
		if let Some(interval) = min_interval {
			let scaled = interval
				.saturating_mul(1_u32 << attempt.saturating_sub(1).min(3))
				.min(Duration::from_secs(30));
			delay = delay.max(scaled);
		}
		delay
	}

	fn host_attempt_slot(&self, host: &str) -> HostAttemptSlot {
		let mut guard = self
			.host_last_attempt
			.lock()
			.unwrap_or_else(std::sync::PoisonError::into_inner);
		Arc::clone(
			guard
				.entry(host.to_owned())
				.or_insert_with(|| Arc::new(tokio::sync::Mutex::new(None))),
		)
	}

	async fn pace_host(&self, host: &str, min_interval: Option<Duration>) {
		let Some(interval) = min_interval else {
			return;
		};
		if interval.is_zero() {
			return;
		}
		let slot = self.host_attempt_slot(host);
		let mut last = slot.lock().await;
		if let Some(prev) = *last
			&& let Some(remaining) = interval.checked_sub(prev.elapsed())
			&& !remaining.is_zero()
		{
			tokio::time::sleep(remaining).await;
		}
		*last = Some(tokio::time::Instant::now());
	}

	async fn record_host_completion(&self, host: &str, min_interval: Option<Duration>) {
		if min_interval.is_none_or(|d| d.is_zero()) {
			return;
		}
		let slot = self.host_attempt_slot(host);
		let mut last = slot.lock().await;
		*last = Some(tokio::time::Instant::now());
	}

	fn host_semaphore(&self, host: &str) -> Arc<Semaphore> {
		let mut guard = self
			.host_semaphores
			.lock()
			.unwrap_or_else(std::sync::PoisonError::into_inner);
		Arc::clone(
			guard
				.entry(host.to_owned())
				.or_insert_with(|| Arc::new(Semaphore::new(self.config.max_concurrent_per_host))),
		)
	}

	fn cache_paths(&self, host: &str, key: &str) -> (PathBuf, PathBuf) {
		let safe_host: String = host
			.chars()
			.map(|c| {
				if c.is_ascii_alphanumeric() || c == '.' || c == '-' {
					c
				} else {
					'_'
				}
			})
			.collect();
		let shard = &key[..2];
		let dir = self.config.cache_dir.join(safe_host).join(shard);
		(
			dir.join(format!("{key}.bin")),
			dir.join(format!("{key}.meta.json")),
		)
	}

	fn backoff_delay(&self, attempt: u32, retry_after: Option<Duration>) -> Duration {
		let exp = 1_u32.checked_shl(attempt.saturating_sub(1)).unwrap_or(16);
		let computed = self
			.config
			.base_backoff
			.saturating_mul(exp)
			.min(self.config.max_backoff);
		match retry_after {
			Some(server_wait) => server_wait.min(Duration::from_secs(60)).max(computed),
			None => computed,
		}
	}
}

fn cache_key(method: &str, url: &str, body: &[u8]) -> String {
	let mut hasher = Sha256::new();
	hasher.update(method.as_bytes());
	hasher.update(b"\n");
	hasher.update(url.as_bytes());
	hasher.update(b"\n");
	hasher.update(body);
	hex::encode(hasher.finalize())
}

fn is_retryable_status(status: StatusCode) -> bool {
	matches!(
		status,
		StatusCode::INTERNAL_SERVER_ERROR
			| StatusCode::BAD_GATEWAY
			| StatusCode::SERVICE_UNAVAILABLE
			| StatusCode::GATEWAY_TIMEOUT
	)
}

fn parse_retry_after(response: &reqwest::Response) -> Option<Duration> {
	let header = response.headers().get(reqwest::header::RETRY_AFTER)?;
	let text = header.to_str().ok()?.trim();
	let secs = text.parse::<u64>().ok()?;
	Some(Duration::from_secs(secs))
}

async fn read_response_body(
	mut response: reqwest::Response,
	limit: Option<usize>,
) -> Result<Vec<u8>, String> {
	let Some(limit) = limit else {
		return response
			.bytes()
			.await
			.map(|body| body.to_vec())
			.map_err(|error| error.to_string());
	};
	let exceeded = || "tile response exceeds the byte limit".to_owned();
	if response
		.content_length()
		.is_some_and(|size| size > limit as u64)
	{
		return Err(exceeded());
	}
	let mut bytes = Vec::new();
	while let Some(chunk) = response.chunk().await.map_err(|error| error.to_string())? {
		if chunk.len() > limit - bytes.len() {
			return Err(exceeded());
		}
		bytes.extend_from_slice(&chunk);
	}
	Ok(bytes)
}

async fn read_error_snippet(response: reqwest::Response, max_bytes: Option<usize>) -> String {
	if max_bytes.is_some() {
		return String::new();
	}
	response
		.text()
		.await
		.unwrap_or_default()
		.chars()
		.take(240)
		.collect()
}

fn extract_headers(response: &reqwest::Response) -> BTreeMap<String, String> {
	let mut map = BTreeMap::new();
	let wanted = [
		"content-type",
		"etag",
		"last-modified",
		"layer-identifier-actual",
		"layer-time-actual",
	];

	for name in wanted {
		if let Some(value) = response.headers().get(name).and_then(|v| v.to_str().ok()) {
			map.insert(name.to_owned(), value.to_owned());
		}
	}

	map
}

async fn read_cache_entry(
	body_path: &Path,
	meta_path: &Path,
) -> Result<Option<CachedHttpResponse>, HttpError> {
	let meta_bytes = match tokio::fs::read(meta_path).await {
		Ok(bytes) => bytes,
		Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
		Err(error) => return Err(HttpError::Cache(error.to_string())),
	};
	let body = match tokio::fs::read(body_path).await {
		Ok(bytes) => bytes,
		Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
		Err(error) => return Err(HttpError::Cache(error.to_string())),
	};
	let meta: DiskCacheMeta = serde_json::from_slice(&meta_bytes)
		.map_err(|error| HttpError::Cache(format!("corrupt cache metadata: {error}")))?;

	Ok(Some(CachedHttpResponse {
		status: meta.status,
		body,
		headers: meta.headers,
		fetched_at: meta.fetched_at,
		from_cache: true,
	}))
}

async fn write_cache_entry(
	body_path: &Path,
	meta_path: &Path,
	meta: &DiskCacheMeta,
	body: &[u8],
) -> Result<(), HttpError> {
	if let Some(parent) = body_path.parent() {
		tokio::fs::create_dir_all(parent)
			.await
			.map_err(|error| HttpError::Cache(error.to_string()))?;
	}

	let suffix = uuid::Uuid::new_v4();
	let tmp_body = body_path.with_extension(format!("bin.{suffix}.part"));
	let tmp_meta = meta_path.with_extension(format!("json.{suffix}.part"));

	let meta_json =
		serde_json::to_vec_pretty(meta).map_err(|error| HttpError::Cache(error.to_string()))?;

	tokio::fs::write(&tmp_body, body)
		.await
		.map_err(|error| HttpError::Cache(error.to_string()))?;
	tokio::fs::write(&tmp_meta, &meta_json)
		.await
		.map_err(|error| HttpError::Cache(error.to_string()))?;

	tokio::fs::rename(&tmp_body, body_path)
		.await
		.map_err(|error| HttpError::Cache(error.to_string()))?;
	tokio::fs::rename(&tmp_meta, meta_path)
		.await
		.map_err(|error| HttpError::Cache(error.to_string()))?;

	Ok(())
}
