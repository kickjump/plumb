//! Optional HTTP RPC client for a user-configured Plumb server.
//!
//! No client is constructed and no outbound request is made unless the user
//! explicitly supplies a server address through `--server` or `PLUMB_SERVER_URL`.
//! Bearer tokens are read only from `PLUMB_SERVER_TOKEN` and never from CLI arguments.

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

/// Configuration for talking to a user-selected Plumb server.
#[derive(Debug, Clone)]
pub struct ServerConfig {
	base_url: Url,
	bearer_token: Option<String>,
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
		let parsed = Url::parse(base_url)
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
#[derive(Debug, Clone)]
pub struct ServerClient {
	config: ServerConfig,
	http: reqwest::Client,
}

impl ServerClient {
	/// Creates a new RPC client for `config`.
	///
	/// # Errors
	///
	/// Returns [`CliError::Server`] if the HTTP client cannot be initialised.
	pub fn new(config: ServerConfig) -> Result<Self> {
		let http = reqwest::Client::builder()
			.user_agent(concat!("plumb-cli/", env!("CARGO_PKG_VERSION")))
			.build()
			.map_err(|error| CliError::Server(error.to_string()))?;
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
		page.window()?;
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

		let response = request
			.send()
			.await
			.map_err(|error| CliError::Server(error.to_string()))?;
		let status = response.status();
		let text = response
			.text()
			.await
			.map_err(|error| CliError::Server(error.to_string()))?;

		if !status.is_success() {
			return Err(CliError::Server(format!(
				"HTTP {} from {operation}: {}",
				status.as_u16(),
				text.trim()
			)));
		}

		serde_json::from_str(&text).map_err(|error| {
			CliError::Server(format!("could not decode {operation} response: {error}"))
		})
	}
}
