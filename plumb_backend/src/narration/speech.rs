use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use plumb_shared::narration::narration_clip_hash;
use reqwest::Client;
use reqwest::header::ACCEPT;
use reqwest::header::CONTENT_TYPE;
use reqwest::header::HeaderValue;
use serde::Serialize;

pub(super) const MODEL: &str = "eleven_multilingual_v2";
pub(super) const OUTPUT_FORMAT: &str = "mp3_44100_128";
const API: &str = "https://api.elevenlabs.io/v1/text-to-speech";
pub(super) const RESPONSE_LIMIT: usize = 2 * 1024 * 1024;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Clone, Copy)]
pub(super) enum StockVoice {
	Elara,
	Eldrin,
	Talia,
}

impl StockVoice {
	pub(super) fn parse(name: &str) -> Option<Self> {
		match name {
			"elara" => Some(Self::Elara),
			"eldrin" => Some(Self::Eldrin),
			"talia" => Some(Self::Talia),
			_ => None,
		}
	}

	pub(super) fn id(self) -> &'static str {
		match self {
			Self::Elara => "WQP7cQUF5aAS6Axh5yaa",
			Self::Eldrin => "6WwXjDDEMyNmFG95zycZ",
			Self::Talia => "OZ0L6eISlOejga3XjDFt",
		}
	}
}

#[derive(Serialize)]
struct VoiceSettings {
	stability: f32,
	similarity_boost: f32,
	style: f32,
	use_speaker_boost: bool,
	speed: f32,
}

#[derive(Serialize)]
struct SpeechBody<'a> {
	text: &'a str,
	model_id: &'static str,
	voice_settings: VoiceSettings,
	apply_text_normalization: &'static str,
}

pub(super) struct SpeechRequest {
	pub(super) hash: String,
	pub(super) voice: StockVoice,
	pub(super) body: Vec<u8>,
}

impl SpeechRequest {
	pub(super) fn new(text: &str, voice: StockVoice) -> Result<Self, serde_json::Error> {
		let body = serde_json::to_vec(&SpeechBody {
			text,
			model_id: MODEL,
			voice_settings: VoiceSettings {
				stability: 0.5,
				similarity_boost: 0.75,
				style: 0.0,
				use_speaker_boost: true,
				speed: 1.0,
			},
			apply_text_normalization: "auto",
		})?;

		Ok(Self {
			hash: narration_clip_hash(voice.id(), OUTPUT_FORMAT, &body),
			voice,
			body,
		})
	}
}

#[derive(Debug, thiserror::Error)]
pub(super) enum SpeechError {
	#[error("the narration provider timed out")]
	Timeout,
	#[error("the narration provider rejected the request")]
	Rejected,
	#[error("the narration provider declined the request before synthesis")]
	Declined,
	#[error("the narration provider returned too much audio (2 MiB limit)")]
	TooLarge,
	#[error("the narration provider did not return MP3 audio")]
	InvalidAudio,
	#[error("could not receive audio from the narration provider")]
	Unavailable,
}

pub(super) type SpeechFuture<'a> =
	Pin<Box<dyn Future<Output = Result<Vec<u8>, SpeechError>> + Send + 'a>>;

pub(super) trait SpeechProvider: Send + Sync {
	fn synthesize<'a>(&'a self, request: &'a SpeechRequest) -> SpeechFuture<'a>;
}

pub(super) struct ElevenLabs {
	client: Client,
	key: HeaderValue,
	endpoint: String,
}

impl ElevenLabs {
	pub(super) fn new(key: &str) -> Option<Self> {
		Self::connect(key, API.to_owned(), REQUEST_TIMEOUT, true)
	}

	fn connect(key: &str, endpoint: String, timeout: Duration, https_only: bool) -> Option<Self> {
		let mut key = HeaderValue::from_str(key.trim()).ok()?;
		key.set_sensitive(true);
		let client = Client::builder()
			.user_agent("speech-client/1.0")
			.no_proxy()
			.https_only(https_only)
			.redirect(reqwest::redirect::Policy::none())
			.retry(reqwest::retry::never())
			.timeout(timeout)
			.build()
			.ok()?;
		Some(Self {
			client,
			key,
			endpoint,
		})
	}

	async fn audio(&self, request: &SpeechRequest) -> Result<Vec<u8>, SpeechError> {
		// Consulted 2026-11-25:
		// https://elevenlabs.io/docs/api-reference/text-to-speech/convert/
		// https://api.elevenlabs.io/openapi.json
		// https://elevenlabs.io/docs/eleven-api/resources/errors
		// https://elevenlabs.io/docs/help-center/product/voices/my-voices/what-are-default-voices
		// https://elevenlabs.io/docs/overview/capabilities/text-to-speech
		// https://elevenlabs.io/docs/eleven-api/guides/how-to/text-to-speech/streaming
		// The synchronous endpoint returns MP3. Only Enterprise can disable provider logging.
		let mut response = self
			.client
			.post(format!("{}/{}", self.endpoint, request.voice.id()))
			.query(&[("output_format", OUTPUT_FORMAT)])
			.header("xi-api-key", self.key.clone())
			.header(CONTENT_TYPE, "application/json")
			.header(ACCEPT, "audio/mpeg")
			.body(request.body.clone())
			.send()
			.await
			.map_err(transport_error)?;

		if matches!(
			response.status().as_u16(),
			400 | 401 | 402 | 403 | 404 | 422 | 429
		) {
			return Err(SpeechError::Declined);
		}

		if !response.status().is_success() {
			return Err(SpeechError::Rejected);
		}

		if response
			.content_length()
			.is_some_and(|size| size > RESPONSE_LIMIT as u64)
		{
			return Err(SpeechError::TooLarge);
		}

		let mime = response
			.headers()
			.get(CONTENT_TYPE)
			.and_then(|value| value.to_str().ok());

		if !mime.is_some_and(|value| {
			value
				.split(';')
				.next()
				.is_some_and(|media| media.trim().eq_ignore_ascii_case("audio/mpeg"))
		}) {
			return Err(SpeechError::InvalidAudio);
		}

		let mut audio = Vec::new();

		while let Some(chunk) = response.chunk().await.map_err(transport_error)? {
			if audio.len() + chunk.len() > RESPONSE_LIMIT {
				return Err(SpeechError::TooLarge);
			}

			audio.extend_from_slice(&chunk);
		}

		let key = self.key.as_bytes();
		let looks_like_mp3 = audio.starts_with(b"ID3")
			|| matches!(audio.as_slice(), [0xff, next, ..] if next & 0xe0 == 0xe0);

		if !looks_like_mp3 || (!key.is_empty() && audio.windows(key.len()).any(|part| part == key))
		{
			return Err(SpeechError::InvalidAudio);
		}

		Ok(audio)
	}
}

impl SpeechProvider for ElevenLabs {
	fn synthesize<'a>(&'a self, request: &'a SpeechRequest) -> SpeechFuture<'a> {
		Box::pin(self.audio(request))
	}
}

fn transport_error(error: reqwest::Error) -> SpeechError {
	if error.is_timeout() {
		SpeechError::Timeout
	} else {
		SpeechError::Unavailable
	}
}

#[cfg(test)]
mod tests {
	use std::sync::Arc;
	use std::sync::atomic::AtomicUsize;
	use std::sync::atomic::Ordering::SeqCst;

	use http_body_util::BodyExt;
	use leptoskit::server::axum::Json;
	use leptoskit::server::axum::Router;
	use leptoskit::server::axum::extract::OriginalUri;
	use leptoskit::server::axum::http::HeaderMap;
	use leptoskit::server::axum::http::StatusCode;
	use leptoskit::server::axum::http::header;
	use leptoskit::server::axum::response::IntoResponse;
	use leptoskit::server::axum::routing::post;
	use leptoskit::server::tokio;
	use serde_json::Value;
	use serde_json::json;
	use tokio::io::AsyncReadExt;
	use tokio::io::AsyncWriteExt;
	use tokio::net::TcpListener;
	use tokio::task::JoinHandle;

	use super::*;
	use crate::narration::HttpError;

	const KEY: &str = "fixture-elevenlabs-key-must-never-leak";
	const AUDIO: &[u8] = b"ID3\x04\0\0\0\0\0\0";

	async fn listen(router: Router) -> (String, JoinHandle<()>) {
		let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
		let address = listener.local_addr().unwrap();
		let server = tokio::spawn(async move {
			leptoskit::server::axum::serve(listener, router)
				.await
				.unwrap();
		});
		(format!("http://{address}"), server)
	}

	async fn rendered_error(error: SpeechError) -> (StatusCode, String) {
		assert!(!format!("{error:?}: {error}").contains(KEY));
		let response = HttpError::from(error).into_response();
		let status = response.status();
		let body = response.into_body().collect().await.unwrap().to_bytes();
		let body = String::from_utf8(body.to_vec()).unwrap();
		assert!(!body.contains(KEY));
		(status, body)
	}

	#[tokio::test]
	async fn speech_request_is_exact_and_redirects_carry_neither_text_nor_key() {
		let hits = Arc::new(AtomicUsize::new(0));
		let destination_hits = hits.clone();
		let (destination, target_task) = listen(Router::new().fallback(move || {
			async move {
				destination_hits.fetch_add(1, SeqCst);
				StatusCode::OK
			}
		}))
		.await;
		let redirect = destination.replace("127.0.0.1", "localhost");
		let probe = Client::builder().no_proxy().build().unwrap();
		assert!(
			probe
				.get(&redirect)
				.send()
				.await
				.unwrap()
				.status()
				.is_success()
		);
		assert_eq!(hits.swap(0, SeqCst), 1);

		let (endpoint, source_task) = listen(Router::new().route(
			"/{voice}",
			post(
				move |OriginalUri(uri): OriginalUri,
				      headers: HeaderMap,
				      Json(body): Json<Value>| {
					let redirect = redirect.clone();
					async move {
						assert_eq!(uri.path(), format!("/{}", StockVoice::Elara.id()));
						assert_eq!(uri.query(), Some("output_format=mp3_44100_128"));
						assert!(
							headers
								.get("xi-api-key")
								.is_some_and(|header| header.as_bytes() == KEY.as_bytes())
						);
						assert_eq!(headers[header::ACCEPT], "audio/mpeg");
						assert_eq!(headers[header::USER_AGENT], "speech-client/1.0");
						assert_eq!(
							body,
							json!({
								"text": "Only the utterance.",
								"model_id": "eleven_multilingual_v2",
								"voice_settings": {
									"stability": 0.5, "similarity_boost": 0.75, "style": 0.0,
									"use_speaker_boost": true, "speed": 1.0
								},
								"apply_text_normalization": "auto"
							})
						);
						(
							StatusCode::TEMPORARY_REDIRECT,
							[(header::LOCATION, redirect)],
							KEY,
						)
					}
				},
			),
		))
		.await;
		let client = ElevenLabs::connect(KEY, endpoint, Duration::from_secs(3), false).unwrap();
		let request = SpeechRequest::new("Only the utterance.", StockVoice::Elara).unwrap();
		let error = client.synthesize(&request).await.unwrap_err();
		assert!(matches!(error, SpeechError::Rejected));
		assert_eq!(rendered_error(error).await.0, StatusCode::BAD_GATEWAY);
		assert_eq!(hits.load(SeqCst), 0);
		target_task.abort();
		source_task.abort();
	}

	#[tokio::test]
	async fn speech_client_caps_responses_and_sanitizes_upstream_errors() {
		let (endpoint, server) = listen(Router::new().route(
			"/{voice}",
			post(|Json(body): Json<Value>| {
				async move {
					let (status, bytes) = match body["text"].as_str().unwrap() {
						"slow" => {
							tokio::time::sleep(Duration::from_secs(1)).await;
							(StatusCode::OK, AUDIO.to_vec())
						}
						"large" => (StatusCode::OK, vec![0; RESPONSE_LIMIT + 1]),
						"echo" => (StatusCode::OK, [b"ID3".as_slice(), KEY.as_bytes()].concat()),
						"ok" => (StatusCode::OK, AUDIO.to_vec()),
						_ => (StatusCode::UNAUTHORIZED, KEY.as_bytes().to_vec()),
					};
					(status, [(header::CONTENT_TYPE, "audio/mpeg")], bytes)
				}
			}),
		))
		.await;
		let client =
			ElevenLabs::connect(KEY, endpoint.clone(), Duration::from_secs(3), false).unwrap();
		let short = ElevenLabs::connect(KEY, endpoint, Duration::from_millis(50), false).unwrap();
		let speech = |text| SpeechRequest::new(text, StockVoice::Elara).unwrap();

		assert_eq!(client.synthesize(&speech("ok")).await.unwrap(), AUDIO);

		for (client, text, status, code) in [
			(
				&client,
				"large",
				StatusCode::BAD_GATEWAY,
				"narration_audio_limit",
			),
			(
				&client,
				"echo",
				StatusCode::BAD_GATEWAY,
				"narration_invalid_audio",
			),
			(
				&client,
				"forbidden",
				StatusCode::BAD_GATEWAY,
				"narration_provider_failed",
			),
			(
				&short,
				"slow",
				StatusCode::GATEWAY_TIMEOUT,
				"narration_provider_timeout",
			),
		] {
			let error = client.synthesize(&speech(text)).await.unwrap_err();
			let (actual, body) = rendered_error(error).await;
			assert_eq!(actual, status);
			assert!(body.contains(code));
		}

		server.abort();
	}

	#[tokio::test]
	async fn chunked_audio_cannot_bypass_the_response_limit() {
		let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
		let address = listener.local_addr().unwrap();
		let server = tokio::spawn(async move {
			let (mut socket, _) = listener.accept().await.unwrap();
			let mut request = [0; 4096];
			assert!(socket.read(&mut request).await.unwrap() > 0);
			let length = RESPONSE_LIMIT + 1;
			let head = format!(
				"HTTP/1.1 200 OK\r\nContent-Type: audio/mpeg\r\nTransfer-Encoding: chunked\r\n\r\n{length:x}\r\n"
			);
			socket.write_all(head.as_bytes()).await.unwrap();
			socket.write_all(&vec![0; length]).await.unwrap();
			let _ = socket.write_all(b"\r\n0\r\n\r\n").await;
		});
		let client = ElevenLabs::connect(
			KEY,
			format!("http://{address}"),
			Duration::from_secs(3),
			false,
		)
		.unwrap();
		let request = SpeechRequest::new("large", StockVoice::Elara).unwrap();
		assert!(matches!(
			client.synthesize(&request).await,
			Err(SpeechError::TooLarge)
		));
		server.await.unwrap();
	}

	#[tokio::test]
	async fn mp3_media_type_is_case_insensitive() {
		let (endpoint, server) = listen(Router::new().route(
			"/{voice}",
			post(|| {
				async {
					(
						[(header::CONTENT_TYPE, "Audio/MPEG ; charset=binary")],
						AUDIO.to_vec(),
					)
				}
			}),
		))
		.await;
		let client = ElevenLabs::connect(KEY, endpoint, Duration::from_secs(3), false).unwrap();
		let request = SpeechRequest::new("audio", StockVoice::Elara).unwrap();
		assert_eq!(client.synthesize(&request).await.unwrap(), AUDIO);
		server.abort();
	}

	#[test]
	fn production_constructor_trims_credentials() {
		let client = ElevenLabs::new(&format!(" {KEY}\n")).expect("trimmed key");
		assert!(client.key.as_bytes() == KEY.as_bytes());
	}

	#[tokio::test]
	async fn production_constructor_pins_the_transport() {
		const PROBE: &str = "PLUMB_TTS_TRANSPORT_TEST";
		if std::env::var_os(PROBE).is_none() {
			let status = std::process::Command::new(std::env::current_exe().unwrap())
				.args([
					"--exact",
					"narration::speech::tests::production_constructor_pins_the_transport",
				])
				.env_clear()
				.env(PROBE, "1")
				.env("HTTPS_PROXY", "http://127.0.0.1:1")
				.status()
				.unwrap();
			assert!(status.success());
			return;
		}

		let client = ElevenLabs::new(KEY).unwrap();
		assert_eq!(
			client.endpoint,
			"https://api.elevenlabs.io/v1/text-to-speech"
		);
		let config = format!("{:?}", client.client);
		assert!(!config.contains("proxies:"));
		assert!(config.contains("redirect_policy: \"Policy(None)\""));
		let error = client
			.client
			.get("http://127.0.0.1:1")
			.send()
			.await
			.unwrap_err();
		assert!(error.is_builder());
	}
}
