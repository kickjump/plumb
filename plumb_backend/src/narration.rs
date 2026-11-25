//! Owner-requested synthesis and authorized playback.

mod speech;
#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use leptoskit::auth::Account;
use leptoskit::auth::SignedIn;
use leptoskit::db::Db;
use leptoskit::db::DbError;
use leptoskit::db::Id;
use leptoskit::db::Read;
use leptoskit::server::axum::Extension;
use leptoskit::server::axum::Json;
use leptoskit::server::axum::Router;
use leptoskit::server::axum::extract::DefaultBodyLimit;
use leptoskit::server::axum::extract::Path;
use leptoskit::server::axum::http::HeaderValue;
use leptoskit::server::axum::http::StatusCode;
use leptoskit::server::axum::http::header;
use leptoskit::server::axum::response::IntoResponse;
use leptoskit::server::axum::response::Response;
use leptoskit::server::axum::routing::get;
use leptoskit::server::axum::routing::post;
use leptoskit::server::tokio;
use leptoskit_rpc as rpc;
use plumb_db::Case;
use plumb_db::NarrationBudgets;
use plumb_db::NarrationClipSpec;
use plumb_db::NarrationReservation;
use plumb_db::NarrationStoreError;
use plumb_db::ReadCase;
use plumb_db::WalkthroughAudio;
use plumb_shared::case::CaseDocument;
use plumb_shared::case::PlaybackStep;
use plumb_shared::narration::NarrateWalkthrough;
use plumb_shared::narration::NarrationQuote;
use plumb_shared::narration::WalkthroughAudioManifest;
use plumb_shared::narration::narration_text_hash;
use plumb_shared::validation;
use serde::Serialize;

use self::speech::ElevenLabs;
use self::speech::MODEL;
use self::speech::OUTPUT_FORMAT;
use self::speech::SpeechError;
use self::speech::SpeechProvider;
use self::speech::SpeechRequest;
use self::speech::StockVoice;
use crate::rpc::cases::case_read_error;

const DISCLOSURE: &str =
	"This walkthrough’s narration text will be sent to ElevenLabs to be turned into audio.";
// At most 33 playback stops at 15 seconds each, with time left for the database.
// Keep the whole operation shorter than the store's 10-minute crash-recovery lease.
const JOB_TIMEOUT: Duration = Duration::from_secs(540);

#[derive(Clone, Copy)]
struct Limits {
	walkthrough: usize,
	daily: NarrationBudgets,
}

impl Default for Limits {
	fn default() -> Self {
		Self {
			walkthrough: 10_000,
			daily: NarrationBudgets {
				account: 20_000,
				server: 100_000,
			},
		}
	}
}

#[derive(Clone)]
pub(crate) struct Narrator {
	synthesis: Result<Synthesis, SetupError>,
	limits: Limits,
}

#[derive(Clone)]
struct Synthesis {
	provider: Arc<dyn SpeechProvider>,
	voice: StockVoice,
}

#[derive(Clone, Copy, Debug, thiserror::Error)]
enum SetupError {
	#[error("walkthrough narration is not set up on this server")]
	Disabled,
	#[error("walkthrough narration is misconfigured on this server")]
	Invalid,
}

impl Narrator {
	pub(crate) fn from_env() -> Self {
		Self::from_settings(
			std::env::var("ELEVENLABS_API_KEY").ok().as_deref(),
			std::env::var("PLUMB_NARRATION_VOICE").ok().as_deref(),
		)
	}

	fn from_settings(key: Option<&str>, voice: Option<&str>) -> Self {
		let selected_voice = voice.map_or(Some(StockVoice::Elara), StockVoice::parse);
		let synthesis = match (key.filter(|key| !key.trim().is_empty()), selected_voice) {
			(None, _) => Err(SetupError::Disabled),
			(_, None) => Err(SetupError::Invalid),
			(Some(key), Some(voice)) => {
				ElevenLabs::new(key)
					.map(|client| {
						Synthesis {
							provider: Arc::new(client),
							voice,
						}
					})
					.ok_or(SetupError::Invalid)
			}
		};

		Self {
			synthesis,
			limits: Limits::default(),
		}
	}
}

pub(crate) fn routes<S>(narrator: Narrator) -> Router<S>
where
	S: Clone + Send + Sync + 'static,
{
	Router::new()
		.route(
			"/walkthrough/narrate",
			post(narrate)
				.route_layer(DefaultBodyLimit::max(2048))
				.route_layer(Extension(narrator)),
		)
		.route("/walkthrough-audio/{slug}/{file}", get(serve_audio))
}

struct Utterance {
	text_hash: String,
	characters: usize,
	request: SpeechRequest,
}

impl Utterance {
	fn spec(&self) -> NarrationClipSpec<'_> {
		NarrationClipSpec {
			hash: &self.request.hash,
			characters: self.characters as i64,
			voice_id: self.request.voice.id(),
			model: MODEL,
			output_format: OUTPUT_FORMAT,
		}
	}
}

async fn narrate(
	owner: SignedIn,
	Extension(db): Extension<Db>,
	Extension(narrator): Extension<Narrator>,
	Json(input): Json<NarrateWalkthrough>,
) -> Result<impl IntoResponse, HttpError> {
	validation::slug("slug", &input.slug).map_err(crate::rpc::invalid)?;
	let row = Case::query()
		.filter(|case| case.slug.eq(input.slug.as_str()) & case.owner_id.eq(Some(owner.account)))
		.shape::<ReadCase>()
		.first(&db)
		.await?
		.ok_or_else(|| crate::rpc::not_found("case"))?;
	let document = row.document.map_err(case_read_error)?;
	let synthesis = narrator
		.synthesis
		.map_err(|error| refuse("narration_unavailable", 503, error.to_string()))?;
	let (confirmation, utterances) =
		prepare_walkthrough(&document, synthesis.voice, narrator.limits.walkthrough)?;

	let (characters_to_send, characters_already_stored) = if input.dry_run {
		quote_counts(&db, &utterances).await?
	} else {
		if input.confirmation.as_deref() != Some(&confirmation) {
			return Err(refuse(
				"narration_confirmation_required",
				409,
				"preview the current walkthrough narration before confirming it",
			)
			.into());
		}

		// Finish and release the reservation even if the browser disconnects.
		tokio::spawn(record(
			db,
			owner.account,
			row.id,
			synthesis.provider,
			utterances,
			narrator.limits.daily,
		))
		.await
		.map_err(|_| rpc::Error::server("the narration job stopped"))??
	};

	let quote = NarrationQuote {
		characters_to_send,
		characters_already_stored,
		disclosure: DISCLOSURE.to_owned(),
		confirmation,
	};
	Ok(([(header::CACHE_CONTROL, "no-store")], Json(quote)))
}

fn prepare_walkthrough(
	document: &CaseDocument,
	voice: StockVoice,
	limit: usize,
) -> rpc::Result<(String, Vec<Utterance>)> {
	let texts = playback_texts(document)?;

	if texts.is_empty() {
		return Err(refuse(
			"no_walkthrough",
			400,
			"this case has no walkthrough",
		));
	}

	let characters: usize = texts.iter().map(|text| text.chars().count()).sum();

	if characters > limit {
		return Err(refuse(
			"walkthrough_character_limit",
			400,
			format!("the walkthrough exceeds the {limit} character limit"),
		));
	}

	// Multilingual v2 interprets SSML breaks. The walkthrough format uses literal text.
	if texts.iter().any(|text| {
		text.as_bytes()
			.windows(b"<break".len())
			.any(|part| part.eq_ignore_ascii_case(b"<break"))
	}) {
		return Err(refuse(
			"narration_markup",
			400,
			"use plain narration text without SSML break tags",
		));
	}

	let mut confirmation = document.revision().map_err(crate::rpc::invalid)?;
	let mut seen = BTreeSet::new();
	let mut utterances = Vec::new();

	for text in texts {
		let text_hash = narration_text_hash(&text);

		if seen.insert(text_hash.clone()) {
			let request = prepare_speech(&text, voice)?;
			confirmation.push_str(&request.hash);
			utterances.push(Utterance {
				characters: text.chars().count(),
				request,
				text_hash,
			});
		}
	}

	Ok((narration_text_hash(&confirmation), utterances))
}

async fn quote_counts(db: &Db, utterances: &[Utterance]) -> rpc::Result<(usize, usize)> {
	let hashes = utterances
		.iter()
		.map(|clip| clip.request.hash.as_str())
		.collect::<Vec<_>>();
	let stored = plumb_db::stored_narration_hashes(db, &hashes).await?;
	let mut missing_characters = 0;
	let mut stored_characters = 0;

	for utterance in utterances {
		if stored.contains(&utterance.request.hash) {
			stored_characters += utterance.characters;
		} else {
			missing_characters += utterance.characters;
		}
	}

	Ok((missing_characters, stored_characters))
}

async fn record(
	db: Db,
	owner: Id<Account>,
	case: Id<Case>,
	provider: Arc<dyn SpeechProvider>,
	utterances: Vec<Utterance>,
	budgets: NarrationBudgets,
) -> Result<(usize, usize), HttpError> {
	let specs = utterances.iter().map(Utterance::spec).collect::<Vec<_>>();
	let job = plumb_db::reserve_narration(&db, owner, &specs, budgets).await?;
	let outcome = tokio::time::timeout(
		JOB_TIMEOUT,
		record_clips(&db, case, &*provider, utterances, &job, budgets),
	)
	.await;
	let finished = job.finish(&db).await;
	let counts = outcome
		.map_err(|_| refuse("narration_job_timeout", 504, "the narration job timed out"))??;
	finished?;
	Ok(counts)
}

async fn record_clips(
	db: &Db,
	case: Id<Case>,
	provider: &dyn SpeechProvider,
	utterances: Vec<Utterance>,
	job: &NarrationReservation,
	budgets: NarrationBudgets,
) -> Result<(usize, usize), HttpError> {
	let mut sent = 0;
	let mut cached = 0;

	for (utterance, clip) in utterances.into_iter().zip(&job.clips) {
		if clip.generate {
			job.begin_clip(db, clip.id, utterance.characters as i64, budgets)
				.await?;
			let audio = match provider.synthesize(&utterance.request).await {
				Ok(audio) => audio,
				Err(SpeechError::Declined) => {
					job.decline_clip(db, clip.id).await?;
					return Err(SpeechError::Declined.into());
				}
				Err(error) => return Err(error.into()),
			};
			job.complete_clip(db, clip.id, audio).await?;
			sent += utterance.characters;
		} else {
			cached += utterance.characters;
		}

		plumb_db::attach_narration(db, case, utterance.text_hash, clip.id).await?;
	}

	Ok((sent, cached))
}

fn prepare_speech(text: &str, voice: StockVoice) -> rpc::Result<SpeechRequest> {
	SpeechRequest::new(text, voice)
		.map_err(|_| rpc::Error::server("could not prepare walkthrough narration"))
}

fn playback_texts(document: &CaseDocument) -> rpc::Result<Vec<String>> {
	let playback = document
		.walkthrough_playback()
		.map_err(crate::rpc::invalid)?;

	Ok(playback.map_or_else(Vec::new, |playback| {
		playback
			.steps
			.iter()
			.map(PlaybackStep::narration_text)
			.collect()
	}))
}

pub(crate) async fn manifest(
	db: &impl Read,
	case: Id<Case>,
	document: &CaseDocument,
) -> rpc::Result<WalkthroughAudioManifest> {
	let texts = playback_texts(document)?;
	let hashes = texts
		.iter()
		.map(|text| narration_text_hash(text))
		.collect::<Vec<_>>();
	let matching = plumb_db::case_narration_hashes(
		db,
		case,
		&hashes.iter().map(String::as_str).collect::<Vec<_>>(),
	)
	.await?;

	Ok(WalkthroughAudioManifest {
		revision: document.revision().map_err(crate::rpc::invalid)?,
		clips: hashes
			.iter()
			.map(|hash| matching.get(hash).cloned())
			.collect(),
	})
}

async fn serve_audio(
	Extension(db): Extension<Db>,
	Path((slug, file)): Path<(String, String)>,
) -> Result<impl IntoResponse, HttpError> {
	let Some(hash) = file.strip_suffix(".mp3").filter(|hash| {
		hash.len() == 64
			&& hash
				.bytes()
				.all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
	}) else {
		return Err(crate::rpc::not_found("walkthrough clip").into());
	};
	let tx = db.begin().await?;
	let (case, public, document) = crate::rpc::cases::find(&tx, &slug).await?;
	let current = manifest(&tx, case, &document).await?;

	if !current.clips.iter().flatten().any(|clip| clip == hash) {
		return Err(crate::rpc::not_found("walkthrough clip").into());
	}

	let bytes = WalkthroughAudio::query()
		.filter(|clip| clip.hash.eq(hash))
		.first(&tx)
		.await?
		.and_then(|clip| clip.audio)
		.ok_or_else(|| crate::rpc::not_found("walkthrough clip"))?;
	tx.commit().await?;

	// Keep shared caches out of the authorization path. Browsers may reuse
	// audio downloaded while the case was released. Draft responses never cache.
	let cache = if public {
		"private, max-age=31536000, immutable"
	} else {
		"private, no-store"
	};
	Ok((
		[
			(header::CONTENT_TYPE, "audio/mpeg"),
			(header::CACHE_CONTROL, cache),
			(header::VARY, "Cookie, Authorization"),
			(header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
		],
		bytes,
	))
}

struct HttpError(rpc::Error);

impl From<rpc::Error> for HttpError {
	fn from(error: rpc::Error) -> Self {
		Self(error)
	}
}

impl From<DbError> for HttpError {
	fn from(error: DbError) -> Self {
		Self(error.into())
	}
}

impl From<NarrationStoreError> for HttpError {
	fn from(error: NarrationStoreError) -> Self {
		let (code, status) = match error {
			NarrationStoreError::AccountBusy => ("narration_account_busy", 409),
			NarrationStoreError::ClipBusy => ("narration_clip_busy", 409),
			NarrationStoreError::ClipAttempted => ("narration_clip_already_attempted", 409),
			NarrationStoreError::AccountBudget(_) => ("narration_account_budget", 429),
			NarrationStoreError::ServerBudget(_) => ("narration_server_budget", 429),
			NarrationStoreError::Expired => ("narration_job_expired", 409),
			NarrationStoreError::Database(error) => return error.into(),
		};
		Self(refuse(code, status, error.to_string()))
	}
}

impl From<SpeechError> for HttpError {
	fn from(error: SpeechError) -> Self {
		let (code, status) = match error {
			SpeechError::Timeout => ("narration_provider_timeout", 504),
			SpeechError::TooLarge => ("narration_audio_limit", 502),
			SpeechError::InvalidAudio => ("narration_invalid_audio", 502),
			SpeechError::Rejected | SpeechError::Declined | SpeechError::Unavailable => {
				("narration_provider_failed", 502)
			}
		};
		Self(refuse(code, status, error.to_string()))
	}
}

#[derive(Serialize)]
struct ErrorBody<'a> {
	error: &'a str,
	message: &'a str,
}

impl IntoResponse for HttpError {
	fn into_response(self) -> Response {
		let status =
			StatusCode::from_u16(self.0.status()).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
		let body = Json(ErrorBody {
			error: self.0.code().unwrap_or("narration_error"),
			message: self.0.message(),
		});
		let mut response = (status, body).into_response();
		response
			.headers_mut()
			.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
		response
	}
}

fn refuse(code: &str, status: u16, message: impl Into<String>) -> rpc::Error {
	rpc::Error::Refused {
		code: code.to_owned(),
		message: message.into(),
		status,
	}
}
