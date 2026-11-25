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
		page.window().map_err(|mut error| {
			if let Some(field) = error.field.strip_prefix("page.") {
				error.field = field.to_owned();
			}
			error
		})?;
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

#[cfg(test)]
mod tests {
	use tokio::io::AsyncBufReadExt as _;
	use tokio::io::AsyncWriteExt as _;
	use tokio::io::BufReader;
	use tokio::net::TcpListener;
	use tokio::net::TcpStream;

	use super::*;

	const TOKEN: &str = "made-up-test-bearer";

	async fn mock_server() -> (TcpListener, String) {
		let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
		let url = format!("http://{}", listener.local_addr().unwrap());
		(listener, url)
	}

	async fn request_headers(stream: &mut TcpStream) -> String {
		let mut reader = BufReader::new(stream);
		let mut headers = String::new();
		loop {
			let start = headers.len();
			let count = reader.read_line(&mut headers).await.unwrap();
			if count == 0 || &headers[start..] == "\r\n" {
				return headers;
			}
		}
	}

	#[test]
	fn token_requires_secure_transport_and_debug_redacts_it() {
		assert!(ServerConfig::new("http://example.test", Some(TOKEN.into())).is_err());
		assert!(ServerConfig::new("http://localhost", Some(TOKEN.into())).is_err());
		for url in ["https://example.test", "http://127.0.0.1", "http://[::1]"] {
			let config = ServerConfig::new(url, Some(TOKEN.into())).unwrap();
			assert!(!format!("{config:?}").contains(TOKEN));
			let client = ServerClient::new(config).unwrap();
			assert!(!format!("{client:?}").contains(TOKEN));
		}
	}

	#[tokio::test]
	async fn a_stalled_request_times_out() {
		let (listener, url) = mock_server().await;
		let config = ServerConfig::new(&url, None).unwrap();
		let client = ServerClient::with_timeout(config, Duration::from_millis(250)).unwrap();
		let mock = tokio::spawn(async move {
			let (mut connection, _) = listener.accept().await.unwrap();
			request_headers(&mut connection).await;
			std::future::pending::<()>().await;
		});
		let error = client.get_case("case-one").await.unwrap_err().to_string();
		mock.abort();
		assert!(mock.await.unwrap_err().is_cancelled());
		assert_eq!(error, "server request failed: request timed out");
	}

	#[tokio::test]
	async fn redirect_is_not_followed_and_query_is_not_sent() {
		let (listener, url) = mock_server().await;
		let redirect_target = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
		redirect_target.set_nonblocking(true).unwrap();
		let redirect = format!("http://{}/target", redirect_target.local_addr().unwrap());
		let mock = tokio::spawn(async move {
			let (mut stream, _) = listener.accept().await.unwrap();
			let headers = request_headers(&mut stream).await;
			let response = format!(
				"HTTP/1.1 307 Temporary Redirect\r\nLocation: {redirect}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
			);
			stream.write_all(response.as_bytes()).await.unwrap();
			headers
		});
		let config = ServerConfig::new(
			&format!("{url}/app/?secret=only-local#fragment"),
			Some(TOKEN.into()),
		)
		.unwrap();
		let result = ServerClient::new(config)
			.unwrap()
			.get_case("case-one")
			.await;
		let headers = mock.await.unwrap();
		assert!(headers.starts_with("POST /app/rpc/get_case HTTP/1.1\r\n"));
		assert!(!headers.contains("only-local"));
		assert!(headers.contains(&format!("Bearer {TOKEN}")));
		assert!(result.unwrap_err().to_string().contains("HTTP 307"));
		assert_eq!(
			redirect_target.accept().unwrap_err().kind(),
			std::io::ErrorKind::WouldBlock
		);
	}

	#[tokio::test]
	async fn chunked_responses_are_bounded_without_a_content_length() {
		let (listener, url) = mock_server().await;
		let mock = tokio::spawn(async move {
			let (mut stream, _) = listener.accept().await.unwrap();
			request_headers(&mut stream).await;
			stream
				.write_all(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n")
				.await
				.unwrap();
			let chunk = format!("10000\r\n{}\r\n", " ".repeat(64 * 1024));
			for _ in 0..=MAX_RESPONSE_BYTES / (64 * 1024) {
				if stream.write_all(chunk.as_bytes()).await.is_err() {
					return;
				}
			}
			let _ = stream.write_all(b"0\r\n\r\n").await;
		});
		let config = ServerConfig::new(&url, None).unwrap();
		let error = ServerClient::new(config)
			.unwrap()
			.get_case("case-one")
			.await
			.unwrap_err();
		assert!(error.to_string().contains("response too large"));
		mock.await.unwrap();
	}

	#[tokio::test]
	async fn transport_errors_include_the_cause_without_the_url() {
		let (listener, url) = mock_server().await;
		drop(listener);
		let config = ServerConfig::new(&format!("{url}/?query=only-local"), None).unwrap();
		let error = ServerClient::new(config)
			.unwrap()
			.get_case("case-one")
			.await
			.unwrap_err()
			.to_string();
		assert!(
			error.to_ascii_lowercase().contains("connection refused"),
			"{error}"
		);
		assert!(!error.contains(&url));
		assert!(!error.contains("only-local"));
	}

	#[tokio::test]
	async fn rpc_messages_cannot_echo_the_token() {
		for (status, body) in [
			("500 Internal Server Error", TOKEN),
			(
				"200 OK",
				r#"{"items":[],"next_offset":null,"echo":"made-up-test-bear\u0065r"}"#,
			),
		] {
			let (listener, url) = mock_server().await;
			let mock = tokio::spawn(async move {
				let (mut stream, _) = listener.accept().await.unwrap();
				let headers = request_headers(&mut stream).await;
				assert!(headers.contains(&format!("Bearer {TOKEN}")));
				let reply = format!(
					"HTTP/1.1 {status}\r\nContent-Length: {}\r\n\r\n{body}",
					body.len()
				);
				stream.write_all(reply.as_bytes()).await.unwrap();
			});
			let config = ServerConfig::new(&url, Some(TOKEN.into())).unwrap();
			let error = ServerClient::new(config)
				.unwrap()
				.list_public_cases(PageRequest::default())
				.await
				.unwrap_err()
				.to_string();
			assert!(!error.contains(TOKEN));
			mock.await.unwrap();
		}
	}
}
