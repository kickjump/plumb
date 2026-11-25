//! Optional HTTP RPC client for a user-configured Plumb server.
//!
//! No client is constructed and no outbound request is made unless the user
//! explicitly supplies a server address through `--server` or `PLUMB_SERVER_URL`.
//! Bearer tokens are read only from `PLUMB_SERVER_TOKEN` and never from CLI arguments.

use std::error::Error as _;
use std::fmt;
use std::time::Duration;

use plumb_shared::records::CaseDetail;
use plumb_shared::records::CaseSummary;
use plumb_shared::records::Page;
use plumb_shared::records::PageRequest;
use plumb_shared::validation;
use serde::Serialize;
use serde::de::DeserializeOwned;
use url::Url;

use crate::error::CliError;
use crate::error::Result;

/// Environment variable holding the optional Plumb server base URL.
pub const SERVER_URL_ENV: &str = "PLUMB_SERVER_URL";

/// Environment variable holding the optional bearer token for the Plumb server.
pub const SERVER_TOKEN_ENV: &str = "PLUMB_SERVER_TOKEN";

const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_RESPONSE_BYTES: usize = 4 * 1024 * 1024;

/// Configuration for talking to a user-selected Plumb server.
#[derive(Clone)]
pub struct ServerConfig {
	base_url: Url,
	bearer_token: Option<String>,
}

impl fmt::Debug for ServerConfig {
	fn fmt(&self, fmt: &mut fmt::Formatter<'_>) -> fmt::Result {
		fmt.debug_struct("ServerConfig")
			.field("has_bearer_token", &self.bearer_token.is_some())
			.finish_non_exhaustive()
	}
}

impl ServerConfig {
	/// Builds a validated server configuration.
	///
	/// # Errors
	///
	/// Returns [`CliError::Validation`] if `base_url` is not a valid HTTP(S) URL
	/// without embedded credentials, or [`CliError::InvalidArgument`] if the token
	/// contains invalid header characters.
	pub fn new(base_url: &str, bearer_token: Option<String>) -> Result<Self> {
		validation::web_url("server", base_url)?;
		let mut parsed = Url::parse(base_url)
			.map_err(|error| CliError::InvalidArgument(format!("invalid server URL: {error}")))?;
		let token = match bearer_token {
			Some(raw) => {
				let trimmed = raw.trim().to_owned();
				if trimmed.is_empty() {
					None
				} else if trimmed.bytes().any(|byte| byte < 0x20 || byte == 0x7f) {
					return Err(CliError::InvalidArgument(
						"PLUMB_SERVER_TOKEN contains control characters".to_owned(),
					));
				} else {
					Some(trimmed)
				}
			}
			None => None,
		};
		let loopback = match parsed.host() {
			Some(url::Host::Ipv4(address)) => address.is_loopback(),
			Some(url::Host::Ipv6(address)) => address.is_loopback(),
			_ => false,
		};
		if token.is_some() && parsed.scheme() != "https" && !loopback {
			return Err(CliError::InvalidArgument(
				"PLUMB_SERVER_URL: a bearer token requires HTTPS or a loopback IP address"
					.to_owned(),
			));
		}
		parsed.set_query(None);
		parsed.set_fragment(None);
		Ok(Self {
			base_url: parsed,
			bearer_token: token,
		})
	}

	/// Resolves configuration from an explicit URL (from `--server` or `PLUMB_SERVER_URL`)
	/// and the `PLUMB_SERVER_TOKEN` environment variable.
	///
	/// # Errors
	///
	/// Returns an error if the configured URL or token is invalid.
	pub fn from_optional_url(url: Option<String>) -> Result<Option<Self>> {
		let Some(url) = url.filter(|value| !value.trim().is_empty()) else {
			return Ok(None);
		};
		let token = std::env::var(SERVER_TOKEN_ENV).ok();
		Ok(Some(Self::new(&url, token)?))
	}

	/// The normalized base URL of the configured server.
	pub fn base_url(&self) -> &Url {
		&self.base_url
	}
}

/// HTTP client for Plumb's `LeptosKit` JSON RPC endpoints (`POST /rpc/<operation>`).
#[derive(Clone)]
pub struct ServerClient {
	config: ServerConfig,
	http: reqwest::Client,
}

impl fmt::Debug for ServerClient {
	fn fmt(&self, fmt: &mut fmt::Formatter<'_>) -> fmt::Result {
		fmt.debug_struct("ServerClient")
			.field("config", &self.config)
			.finish_non_exhaustive()
	}
}

impl ServerClient {
	/// Creates a new RPC client for `config`.
	///
	/// # Errors
	///
	/// Returns [`CliError::Server`] if the HTTP client cannot be initialised.
	pub fn new(config: ServerConfig) -> Result<Self> {
		Self::with_timeout(config, REQUEST_TIMEOUT)
	}

	fn with_timeout(config: ServerConfig, timeout: Duration) -> Result<Self> {
		let http = reqwest::Client::builder()
			.user_agent(concat!("plumb-cli/", env!("CARGO_PKG_VERSION")))
			.connect_timeout(CONNECT_TIMEOUT)
			.timeout(timeout)
			.redirect(reqwest::redirect::Policy::none())
			.referer(false)
			.no_proxy()
			.build()
			.map_err(|error| transport_error(error, config.bearer_token.as_deref()))?;
		Ok(Self { config, http })
	}

	/// Calls `POST /rpc/list_public_cases`.
	///
	/// # Errors
	///
	/// Returns an error if pagination bounds are invalid or the server call fails.
	pub async fn list_public_cases(&self, page: PageRequest) -> Result<Page<CaseSummary>> {
		#[derive(Serialize)]
		struct Body {
			page: PageRequest,
		}
		page.window()
			.map_err(|error| validation::InvalidField::new("limit", error.message))?;
		self.rpc("list_public_cases", &Body { page }).await
	}

	/// Calls `POST /rpc/get_case`.
	///
	/// # Errors
	///
	/// Returns an error if the slug is invalid or the server call fails.
	pub async fn get_case(&self, slug: &str) -> Result<CaseDetail> {
		#[derive(Serialize)]
		struct Body<'a> {
			slug: &'a str,
		}
		validation::slug("slug", slug)?;
		self.rpc("get_case", &Body { slug }).await
	}

	async fn rpc<Req: Serialize, Resp: DeserializeOwned>(
		&self,
		operation: &str,
		body: &Req,
	) -> Result<Resp> {
		let mut endpoint = self.config.base_url.clone();
		{
			let mut segments = endpoint.path_segments_mut().map_err(|()| {
				CliError::Server("server URL cannot take path segments".to_owned())
			})?;
			segments.pop_if_empty();
			segments.push("rpc");
			segments.push(operation);
		}

		let mut request = self.http.post(endpoint).json(body);
		if let Some(token) = &self.config.bearer_token {
			request = request.bearer_auth(token);
		}

		let transport_error = |error| transport_error(error, self.config.bearer_token.as_deref());
		let mut response = request.send().await.map_err(transport_error)?;
		let status = response.status();

		if !status.is_success() {
			return Err(CliError::Server(format!(
				"HTTP {} from {operation}",
				status.as_u16()
			)));
		}

		let too_large = || CliError::Server("response too large (limit 4 MiB)".to_owned());
		if response
			.content_length()
			.is_some_and(|length| length > MAX_RESPONSE_BYTES as u64)
		{
			return Err(too_large());
		}
		let mut bytes = Vec::new();
		while let Some(chunk) = response.chunk().await.map_err(transport_error)? {
			if chunk.len() > MAX_RESPONSE_BYTES - bytes.len() {
				return Err(too_large());
			}
			bytes.extend_from_slice(&chunk);
		}

		let bad_response = |_| CliError::Server(format!("could not decode {operation} response"));
		if let Some(token) = &self.config.bearer_token {
			let value: serde_json::Value = serde_json::from_slice(&bytes).map_err(bad_response)?;
			if contains_token(&value, token) {
				return Err(CliError::Server(
					"server response contained the authentication credential".to_owned(),
				));
			}
			serde_json::from_value(value).map_err(bad_response)
		} else {
			serde_json::from_slice(&bytes).map_err(bad_response)
		}
	}
}

fn transport_error(error: reqwest::Error, token: Option<&str>) -> CliError {
	use std::fmt::Write as _;

	if error.is_timeout() {
		return CliError::Server("request timed out".to_owned());
	}
	let error = error.without_url();
	let mut message = error.to_string();
	let mut cause = error.source();
	while let Some(error) = cause {
		let _ = write!(message, ": {error}");
		cause = error.source();
	}
	if let Some(token) = token {
		message = message.replace(token, "[redacted]");
	}
	CliError::Server(message)
}

fn contains_token(value: &serde_json::Value, token: &str) -> bool {
	match value {
		serde_json::Value::String(text) => text.contains(token),
		serde_json::Value::Array(items) => items.iter().any(|item| contains_token(item, token)),
		serde_json::Value::Object(fields) => {
			fields
				.iter()
				.any(|(key, value)| key.contains(token) || contains_token(value, token))
		}
		_ => false,
	}
}
