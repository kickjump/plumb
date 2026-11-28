//! Owner-requested synthesis and authorized playback.

mod speech;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::net::SocketAddr;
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
use leptoskit::server::axum::extract::ConnectInfo;
use leptoskit::server::axum::extract::DefaultBodyLimit;
use leptoskit::server::axum::extract::Path;
use leptoskit::server::axum::extract::Request;
use leptoskit::server::axum::extract::State;
use leptoskit::server::axum::http::HeaderValue;
use leptoskit::server::axum::http::StatusCode;
use leptoskit::server::axum::http::header;
use leptoskit::server::axum::middleware;
use leptoskit::server::axum::middleware::Next;
use leptoskit::server::axum::response::IntoResponse;
use leptoskit::server::axum::response::Response;
use leptoskit::server::axum::routing::get;
use leptoskit::server::axum::routing::post;
use leptoskit::server::tokio;
use leptoskit_rpc as rpc;
use plumb_db::Case;
use plumb_db::NarrationApproval;
use plumb_db::NarrationBudgets;
use plumb_db::NarrationClipSpec;
use plumb_db::NarrationRequest;
use plumb_db::NarrationReservation;
use plumb_db::NarrationStoreError;
use plumb_db::ReadCase;
use plumb_db::WalkthroughAudio;
use plumb_shared::case::CaseDocument;
use plumb_shared::narration::DeferredNarration;
use plumb_shared::narration::NarrateWalkthrough;
use plumb_shared::narration::NarrationQuote;
use plumb_shared::narration::SpokenUnit;
use plumb_shared::narration::WalkthroughAudioClip;
use plumb_shared::narration::WalkthroughAudioManifest;
use plumb_shared::narration::narration_audio_hash;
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
use crate::rates::AppRates;
use crate::rpc::cases::case_read_error;

const DISCLOSURE: &str = concat!(
	"The authored narration sentences and generated explanation titles and contrary-evidence text, ",
	"including text from private drafts, will be sent to ElevenLabs to turn into audio. Plumb stores the audio. ",
	"ElevenLabs documents that request logging is on by default and zero retention is Enterprise-only ",
	"(https://elevenlabs.io/docs/api-reference/text-to-speech/convert/). Its terms describe use of content ",
	"to improve the service and the training opt-out under Data use ",
	"(https://elevenlabs.io/terms-of-use and https://elevenlabs.io/terms-of-use-eu).",
);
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
				storage: 1024 * 1024 * 1024,
				max_clip_bytes: speech::RESPONSE_LIMIT as i64,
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

pub(crate) fn routes<S>(narrator: Narrator, rates: AppRates) -> Router<S>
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
		.route_layer(middleware::from_fn_with_state(rates, limit_narration))
}

async fn limit_narration(
	State(rates): State<AppRates>,
	Extension(db): Extension<Db>,
	request: Request,
	next: Next,
) -> Result<Response, HttpError> {
	let address = request
		.extensions()
		.get::<ConnectInfo<SocketAddr>>()
		.map(|peer| peer.0.ip());
	let signed_in = db.context().and_then(|context| context.get::<SignedIn>());
	rates.http(signed_in, address).await?;
	Ok(next.run(request).await)
}

pub(crate) fn start_cleanup(db: Db) {
	if let Ok(runtime) = tokio::runtime::Handle::try_current() {
		runtime.spawn(async move {
			let mut hourly = tokio::time::interval(Duration::from_secs(3600));
			hourly.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
			loop {
				hourly.tick().await;
				if plumb_db::collect_narration(&db).await.is_err() {
					eprintln!("walkthrough audio maintenance failed");
				}
			}
		});
	}
}

struct Utterance {
	text_hash: String,
	characters: usize,
	request: SpeechRequest,
	stops: Vec<usize>,
}

/// One spoken unit and the playback step that shows it.
struct PlaybackUnit {
	step_index: usize,
	unit: SpokenUnit,
}

impl Utterance {
	fn spec(&self) -> NarrationClipSpec<'_> {
		NarrationClipSpec {
			hash: &self.request.hash,
			text_hash: &self.text_hash,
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
	let (speech_digest, utterances) =
		prepare_walkthrough(&document, synthesis.voice, narrator.limits.walkthrough)?;
	let revision = document.revision().map_err(crate::rpc::invalid)?;
	let specs = utterances.iter().map(Utterance::spec).collect::<Vec<_>>();
	let request = NarrationRequest {
		owner: owner.account,
		case: row.id,
		revision: &revision,
		synthesis: &speech_digest,
		clips: &specs,
	};
	let approval = if input.dry_run {
		NarrationApproval::Preview
	} else {
		NarrationApproval::Confirm(
			input
				.confirmation
				.as_deref()
				.ok_or(NarrationStoreError::ConfirmationRequired)?,
		)
	};
	let prepared =
		plumb_db::prepare_narration(&db, &request, approval, narrator.limits.daily).await?;
	let mut deferred: Vec<_> = utterances
		.iter()
		.flat_map(|utterance| {
			let retry_at = prepared.deferred.get(&utterance.request.hash).copied();
			utterance.stops.iter().filter_map(move |&stop| {
				retry_at.map(|retry_at| DeferredNarration { stop, retry_at })
			})
		})
		.collect();
	deferred.sort_unstable_by_key(|item| item.stop);
	let (confirmation, confirmation_expires_at) = prepared.confirmation.unzip();

	if let Some(job) = prepared.reservation {
		// Finish and release the reservation even if the browser disconnects.
		tokio::spawn(record(
			db,
			(owner.account, row.id),
			synthesis.provider,
			utterances,
			narrator.limits.daily,
			job,
		))
		.await
		.map_err(|_| rpc::Error::server("the narration job stopped"))??;
	}

	let quote = NarrationQuote {
		characters_to_send: prepared.to_send as usize,
		characters_already_stored: prepared.stored as usize,
		disclosure: DISCLOSURE.to_owned(),
		confirmation,
		confirmation_expires_at,
		deferred,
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

	let mut digest = String::new();
	let mut seen = BTreeMap::<String, usize>::new();
	let mut utterances: Vec<Utterance> = Vec::new();

	for (stop, text) in texts.into_iter().enumerate() {
		let text_hash = narration_text_hash(&text);

		if let Some(&index) = seen.get(&text_hash) {
			utterances[index].stops.push(stop);
		} else {
			let request = prepare_speech(&text, voice)?;
			digest.push_str(&request.hash);
			seen.insert(text_hash.clone(), utterances.len());
			utterances.push(Utterance {
				characters: text.chars().count(),
				request,
				text_hash,
				stops: vec![stop],
			});
		}
	}

	Ok((narration_text_hash(&digest), utterances))
}

async fn record(
	db: Db,
	case: (Id<Account>, Id<Case>),
	provider: Arc<dyn SpeechProvider>,
	utterances: Vec<Utterance>,
	budgets: NarrationBudgets,
	job: NarrationReservation,
) -> Result<(), HttpError> {
	let outcome = tokio::time::timeout(
		JOB_TIMEOUT,
		record_clips(&db, case, &*provider, utterances, &job, budgets),
	)
	.await;
	let finished = job.finish(&db).await;
	outcome.map_err(|_| refuse("narration_job_timeout", 504, "the narration job timed out"))??;
	finished?;
	Ok(())
}

async fn record_clips(
	db: &Db,
	case: (Id<Account>, Id<Case>),
	provider: &dyn SpeechProvider,
	utterances: Vec<Utterance>,
	job: &NarrationReservation,
	budgets: NarrationBudgets,
) -> Result<(), HttpError> {
	for (utterance, &clip) in utterances.into_iter().zip(&job.clips_to_generate) {
		let Some(id) = clip else {
			continue;
		};
		job.begin_clip(db, id, utterance.characters as i64, budgets)
			.await?;
		let audio = match provider.synthesize(&utterance.request).await {
			Ok(audio) => audio,
			Err(SpeechError::Declined) => {
				job.decline_clip(db, id).await?;
				return Err(SpeechError::Declined.into());
			}
			Err(error) => return Err(error.into()),
		};
		if audio.len() as i64 > budgets.max_clip_bytes {
			return Err(SpeechError::TooLarge.into());
		}

		let audio_hash = narration_audio_hash(&utterance.request.hash, &audio);
		job.complete_clip(db, id, audio_hash, audio).await?;
		plumb_db::attach_narration(db, case.1, case.0, utterance.text_hash, id).await?;
	}

	Ok(())
}

fn prepare_speech(text: &str, voice: StockVoice) -> rpc::Result<SpeechRequest> {
	SpeechRequest::new(text, voice)
		.map_err(|_| rpc::Error::server("could not prepare walkthrough narration"))
}

fn playback_units(document: &CaseDocument) -> rpc::Result<Vec<PlaybackUnit>> {
	let playback = document
		.walkthrough_playback()
		.map_err(crate::rpc::invalid)?;

	Ok(playback.map_or_else(Vec::new, |playback| {
		playback
			.steps
			.iter()
			.enumerate()
			.flat_map(|(step_index, step)| {
				step.spoken_units()
					.into_iter()
					.map(move |unit| PlaybackUnit { step_index, unit })
			})
			.collect()
	}))
}

fn playback_texts(document: &CaseDocument) -> rpc::Result<Vec<String>> {
	Ok(playback_units(document)?
		.into_iter()
		.map(|item| item.unit.text)
		.collect())
}

pub(crate) async fn manifest(
	db: &impl Read,
	case: Id<Case>,
	document: &CaseDocument,
) -> rpc::Result<WalkthroughAudioManifest> {
	let units = playback_units(document)?;
	let hashes = units
		.iter()
		.map(|item| narration_text_hash(&item.unit.text))
		.collect::<Vec<_>>();
	let matching = plumb_db::case_narration_hashes(
		db,
		case,
		&hashes.iter().map(String::as_str).collect::<Vec<_>>(),
	)
	.await?;

	Ok(WalkthroughAudioManifest {
		revision: document.revision().map_err(crate::rpc::invalid)?,
		clips: units
			.into_iter()
			.zip(hashes)
			.map(|(item, hash)| {
				WalkthroughAudioClip {
					step_index: item.step_index,
					kind: item.unit.kind,
					hash: matching.get(&hash).cloned(),
				}
			})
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
	let (case, _, document) = crate::rpc::cases::find(&db, &slug).await?;
	let current = manifest(&db, case, &document).await?;

	if !current
		.clips
		.iter()
		.filter_map(|clip| clip.hash.as_ref())
		.any(|clip| clip == hash)
	{
		return Err(crate::rpc::not_found("walkthrough clip").into());
	}

	let bytes = WalkthroughAudio::query()
		.filter(|clip| clip.audio_hash.eq(hash))
		.first(&db)
		.await?
		.and_then(|clip| clip.audio)
		.ok_or_else(|| crate::rpc::not_found("walkthrough clip"))?;
	// Reauthorize after loading the bytes, so a concurrent edit or withdrawal
	// cannot make an old authorization serve draft audio or a stale clip.
	let (latest_case, public, latest) = crate::rpc::cases::find(&db, &slug).await?;
	if case != latest_case || latest.revision().map_err(crate::rpc::invalid)? != current.revision {
		return Err(crate::rpc::not_found("walkthrough clip").into());
	}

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
			NarrationStoreError::ConfirmationRequired => ("narration_confirmation_required", 409),
			NarrationStoreError::StorageFull(_) => ("narration_storage_full", 507),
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
		let retry_after = self.0.retry_after();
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
		if let Some(wait) = retry_after {
			let seconds = wait
				.as_secs()
				.saturating_add(u64::from(wait.subsec_nanos() > 0));
			response
				.headers_mut()
				.insert(header::RETRY_AFTER, HeaderValue::from(seconds));
		}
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
