use std::collections::BTreeSet;
use std::sync::Mutex;

use http_body_util::BodyExt;
use leptoskit::auth::Auth;
use leptoskit::auth::Keys;
use leptoskit::auth::Mailbox;
use leptoskit::db::Connection;
use leptoskit::db::Json as DbJson;
use leptoskit::db::MigrationError;
use leptoskit::db::Statement;
use leptoskit::server::axum::body::Body;
use leptoskit::server::axum::http::Method;
use leptoskit::server::axum::http::Request;
use leptoskit::server::axum::response::Response;
use plumb_db::NewCase;
use plumb_db::User;
use plumb_shared::case::PlaybackStep;
use plumb_shared::narration::SpokenUnitKind;
use plumb_shared::narration::walkthrough_audio_path;
use serde_json::Value;
use serde_json::json;
use tokio::sync::Notify;
use tower::ServiceExt;

use super::speech::SpeechFuture;
use super::*;

const STARSHIP: &str = include_str!("../../../cases/starship-flight-15.json");
const MP3: &[u8] = b"ID3\x04\0\0\0\0\0\0";
const SLUG: &str = "starship-flight-15";
const NARRATE: &str = "/walkthrough/narrate";

#[derive(Default)]
struct RecordedSpeech {
	utterances: Mutex<Vec<String>>,
	pause: Option<(Notify, Notify)>,
	fail_at: Option<usize>,
}

impl RecordedSpeech {
	fn narrator(self: &Arc<Self>, limits: Limits) -> Narrator {
		Narrator {
			synthesis: Ok(Synthesis {
				provider: self.clone(),
				voice: StockVoice::Elara,
			}),
			limits,
		}
	}

	fn texts(&self) -> Vec<String> {
		self.utterances.lock().unwrap().clone()
	}
}

impl SpeechProvider for RecordedSpeech {
	fn synthesize<'a>(&'a self, request: &'a SpeechRequest) -> SpeechFuture<'a> {
		Box::pin(async move {
			let payload: Value = serde_json::from_slice(&request.body).unwrap();
			let index = {
				let mut utterances = self.utterances.lock().unwrap();
				utterances.push(payload["text"].as_str().unwrap().to_owned());
				utterances.len()
			};

			if index == 1
				&& let Some((entered, resume)) = &self.pause
			{
				entered.notify_one();
				resume.notified().await;
			}

			if self.fail_at == Some(index) {
				return Err(SpeechError::Timeout);
			}

			Ok(MP3.to_vec())
		})
	}
}

#[derive(Clone)]
struct Harness {
	db: Db,
	router: Router,
	mailbox: Mailbox,
}

impl Harness {
	async fn new(narrator: Narrator) -> Self {
		let db = Db::connect("sqlite::memory:").await.unwrap();
		Self::with_db(narrator, db).await
	}

	async fn with_db(narrator: Narrator, db: Db) -> Self {
		db.migrate_startup(plumb_db::MIGRATIONS, plumb_db::MIGRATION_SCHEMA)
			.await
			.unwrap();
		let mailbox = Mailbox::new();
		let auth = Auth::builder(&db, Keys::single("test", [9; 32]))
			.on_sign_up::<User>()
			.mailer(mailbox.clone())
			.origin("https://plumb.example")
			.build()
			.unwrap();
		let rates = AppRates::default();
		let router = leptoskit::rpc::server::Server::new(db.clone())
			.rate_limit(rates.rpc())
			.identify(auth.clone())
			.router()
			.merge(routes(narrator, rates))
			.merge(auth.router())
			.layer(auth.layer());
		Self {
			db,
			router,
			mailbox,
		}
	}

	async fn http(&self, method: Method, path: &str, token: Option<&str>, body: Body) -> Response {
		let mut request = Request::builder()
			.method(method)
			.uri(path)
			.header(header::CONTENT_TYPE, "application/json");

		if let Some(token) = token {
			request = request.header(header::AUTHORIZATION, format!("Bearer {token}"));
		}

		self.router
			.clone()
			.oneshot(request.body(body).unwrap())
			.await
			.unwrap()
	}

	async fn post(&self, path: &str, token: Option<&str>, body: Value, status: u16) -> Value {
		let response = self
			.http(Method::POST, path, token, Body::from(body.to_string()))
			.await;
		let actual = response.status();
		let bytes = response.into_body().collect().await.unwrap().to_bytes();
		assert_eq!(
			actual.as_u16(),
			status,
			"{path}: {}",
			String::from_utf8_lossy(&bytes)
		);

		if bytes.is_empty() {
			Value::Null
		} else if actual.is_success() || !path.starts_with("/rpc/") {
			serde_json::from_slice(&bytes).unwrap()
		} else {
			Value::String(String::from_utf8(bytes.to_vec()).unwrap())
		}
	}

	async fn sign_in(&self, name: &str) -> (String, Id<Account>) {
		let email = format!("{name}@example.test");
		self.post("/auth/email/send", None, json!({"email": email}), 204)
			.await;
		let message = self.mailbox.latest_to(&email).unwrap();
		let code = message.subject.rsplit(' ').next().unwrap();
		let result = self
			.post(
				"/auth/email/verify",
				None,
				json!({"email": email, "code": code, "transport": "bearer"}),
				200,
			)
			.await;
		let token = result["tokens"]["access_token"]
			.as_str()
			.unwrap()
			.to_owned();
		let account = User::query()
			.filter(|row| row.name.eq(name))
			.one(&self.db)
			.await
			.unwrap()
			.id;
		(token, account)
	}

	async fn insert_case(&self, owner: Id<Account>, document: CaseDocument) -> Case {
		NewCase::from_document(document, Some(owner))
			.insert(&self.db.system("stage walkthrough fixture"))
			.await
			.unwrap()
	}

	async fn quote(&self, slug: &str, token: &str) -> NarrationQuote {
		let json = self
			.post(
				NARRATE,
				Some(token),
				json!({"slug": slug, "dry_run": true}),
				200,
			)
			.await;
		serde_json::from_value(json).unwrap()
	}

	async fn confirm(&self, slug: &str, token: &str, quote: &NarrationQuote, status: u16) -> Value {
		self.post(
			NARRATE,
			Some(token),
			json!({"slug": slug, "dry_run": false, "confirmation": quote.confirmation}),
			status,
		)
		.await
	}

	async fn manifest(&self, slug: &str, token: Option<&str>) -> WalkthroughAudioManifest {
		let json = self
			.post("/rpc/walkthrough_audio", token, json!({"slug": slug}), 200)
			.await;
		serde_json::from_value(json).unwrap()
	}

	async fn clips(&self, slug: &str, token: Option<&str>) -> Vec<Option<String>> {
		self.manifest(slug, token)
			.await
			.clips
			.into_iter()
			.map(|clip| clip.hash)
			.collect()
	}
}

#[tokio::test]
async fn starship_voiceover_follows_playback_and_reuses_unchanged_audio() {
	let speech = Arc::new(RecordedSpeech::default());
	let server = Harness::new(speech.narrator(Limits::default())).await;
	let (owner_key, owner) = server.sign_in("owner").await;
	let (reader_key, _) = server.sign_in("reader").await;
	let mut document_json: Value = serde_json::from_str(STARSHIP).unwrap();
	// Move a hypothesis with contrary evidence out of the authored stops so
	// the Starship matrix produces a separate closing stop as well.
	for step in document_json["walkthrough"]["steps"]
		.as_array_mut()
		.unwrap()
	{
		if let Some(ids) = step.get_mut("hypothesis_ids").and_then(Value::as_array_mut) {
			ids.retain(|id| id != "guidance-fault");
		}
	}
	let document = CaseDocument::from_json(&document_json.to_string()).unwrap();
	let texts = playback_texts(&document).unwrap();
	let authored = document_json["walkthrough"]["steps"]
		.as_array()
		.unwrap()
		.len();
	// Eight authored stops, three contrary-evidence inserts, and one closing balance.
	assert_eq!(authored, 8);
	assert_eq!(texts.len(), authored + 4);
	assert!(
		texts
			.last()
			.unwrap()
			.contains("I did a disservice to our booster GNC guys")
	);
	assert!(texts[3].contains("aborted itself for a GNC issue"));
	let mut row = server.insert_case(owner, document).await;
	assert_private_case(&server, &reader_key).await;
	assert_eq!(
		server.clips(SLUG, Some(&owner_key)).await,
		vec![None; texts.len()]
	);

	let quote = server.quote(SLUG, &owner_key).await;
	assert!(quote.disclosure.contains("sent to ElevenLabs"));
	assert_eq!(quote.characters_already_stored, 0);
	assert_eq!(
		quote.characters_to_send,
		texts.iter().map(|text| text.chars().count()).sum::<usize>()
	);
	assert!(speech.texts().is_empty());
	assert_eq!(
		server.confirm(SLUG, &owner_key, &quote, 200).await["characters_to_send"],
		quote.characters_to_send
	);
	assert_eq!(speech.texts(), texts);

	let original = server.clips(SLUG, Some(&owner_key)).await;
	assert_eq!(original.len(), texts.len());
	assert!(original.iter().all(Option::is_some));
	let old_clip = walkthrough_audio_path(SLUG, original[0].as_ref().unwrap());
	assert_private_clip(&server, &old_clip, &owner_key, &reader_key).await;

	let replay = server.quote(SLUG, &owner_key).await;
	assert_eq!(replay.characters_to_send, 0);
	assert_eq!(replay.characters_already_stored, quote.characters_to_send);
	assert_eq!(
		server.confirm(SLUG, &owner_key, &replay, 200).await["characters_to_send"],
		0
	);
	assert_eq!(speech.texts().len(), texts.len());

	document_json["walkthrough"]["steps"][0]["narration"][0]["text"] =
		json!("The first sentence now uses different words.");
	row.document = DbJson(CaseDocument::from_json(&document_json.to_string()).unwrap());
	row.save(&server.db.system("update the test case"))
		.await
		.unwrap();
	assert_eq!(
		server.confirm(SLUG, &owner_key, &quote, 409).await["error"],
		"narration_confirmation_required"
	);
	let edited = server.clips(SLUG, Some(&owner_key)).await;
	assert_eq!(edited[0], None);
	assert_eq!(edited[1..], original[1..]);
	assert_eq!(
		server
			.http(Method::GET, &old_clip, Some(&owner_key), Body::empty())
			.await
			.status(),
		404
	);

	let updated_quote = server.quote(SLUG, &owner_key).await;
	let updated_text = &playback_texts(&row.document.0).unwrap()[0];
	assert_eq!(
		updated_quote.characters_to_send,
		updated_text.chars().count()
	);
	server.confirm(SLUG, &owner_key, &updated_quote, 200).await;
	let recorded = speech.texts();
	assert_eq!(recorded.len(), texts.len() + 1);
	assert_eq!(recorded.last(), Some(updated_text));
	let updated = server.clips(SLUG, Some(&owner_key)).await;
	assert_eq!(updated[1..], original[1..]);
	assert_ne!(updated[0], original[0]);
	assert_public_clip(&server, &owner_key, &reader_key, &row.document.0, &updated).await;
}

#[tokio::test]
async fn manifest_lists_one_clip_per_shown_step() {
	let speech = Arc::new(RecordedSpeech::default());
	let server = Harness::new(speech.narrator(Limits::default())).await;
	let (token, owner) = server.sign_in("manifest").await;
	let document = CaseDocument::from_json(STARSHIP).unwrap();
	let expected = {
		let playback = document.walkthrough_playback().unwrap().unwrap();
		let mut shown = Vec::new();
		for (step_index, step) in playback.steps.iter().enumerate() {
			match step {
				PlaybackStep::Authored { step, balance } => {
					if !step.narration.is_empty() {
						shown.push((step_index, SpokenUnitKind::Authored));
					}
					if !balance.is_empty() {
						shown.push((step_index, SpokenUnitKind::Insert));
					}
				}
				PlaybackStep::ClosingBalance(balance) if !balance.is_empty() => {
					shown.push((step_index, SpokenUnitKind::Closing));
				}
				PlaybackStep::ClosingBalance(_) => {}
			}
		}
		shown
	};
	server.insert_case(owner, document).await;

	let manifest = server.manifest(SLUG, Some(&token)).await;
	let listed = manifest
		.clips
		.iter()
		.map(|clip| (clip.step_index, clip.kind))
		.collect::<Vec<_>>();
	assert_eq!(listed, expected);
	// The unmodified Starship case has eight authored stops and three inserts.
	assert_eq!(manifest.clips.len(), 11);
	assert!(manifest.clips.iter().all(|clip| clip.hash.is_none()));
	for (position, clip) in manifest.clips.iter().enumerate() {
		if clip.kind == SpokenUnitKind::Insert {
			assert!(position > 0);
			assert_eq!(manifest.clips[position - 1].step_index, clip.step_index);
			assert_eq!(manifest.clips[position - 1].kind, SpokenUnitKind::Authored);
		}
	}

	let quote = server.quote(SLUG, &token).await;
	server.confirm(SLUG, &token, &quote, 200).await;
	let manifest = server.manifest(SLUG, Some(&token)).await;
	assert_eq!(manifest.clips.len(), 11);
	assert!(manifest.clips.iter().all(|clip| clip.hash.is_some()));
}

async fn assert_private_case(server: &Harness, reader_key: &str) {
	server
		.post(NARRATE, None, json!({"slug": SLUG, "dry_run": true}), 401)
		.await;
	server
		.post(
			NARRATE,
			Some(reader_key),
			json!({"slug": SLUG, "dry_run": true}),
			404,
		)
		.await;
	server
		.post("/rpc/walkthrough_audio", None, json!({"slug": SLUG}), 404)
		.await;
}

async fn assert_private_clip(server: &Harness, clip: &str, owner_key: &str, reader_key: &str) {
	let denied = server.http(Method::GET, clip, None, Body::empty()).await;
	assert_eq!(denied.status(), 404);
	assert_eq!(
		server
			.http(Method::GET, clip, Some(reader_key), Body::empty())
			.await
			.status(),
		404
	);
	let private = server
		.http(Method::GET, clip, Some(owner_key), Body::empty())
		.await;
	assert_eq!(private.status(), 200);
	assert_eq!(
		private.headers()[header::CACHE_CONTROL],
		"private, no-store"
	);
}

async fn assert_public_clip(
	server: &Harness,
	owner_key: &str,
	reader_key: &str,
	document: &CaseDocument,
	updated: &[Option<String>],
) {
	server
		.post(
			"/rpc/release_case",
			Some(owner_key),
			json!({"slug": SLUG, "revision": document.revision().unwrap()}),
			200,
		)
		.await;
	assert_eq!(server.clips(SLUG, None).await, updated);
	let current_clip = walkthrough_audio_path(SLUG, updated[0].as_ref().unwrap());
	let released = server
		.http(Method::GET, &current_clip, None, Body::empty())
		.await;
	assert_eq!(released.status(), 200);
	assert_eq!(released.headers()[header::CONTENT_TYPE], "audio/mpeg");
	assert_eq!(
		released.headers()[header::CACHE_CONTROL],
		"private, max-age=31536000, immutable"
	);
	assert_eq!(
		released
			.into_body()
			.collect()
			.await
			.unwrap()
			.to_bytes()
			.as_ref(),
		MP3
	);
	server
		.post(
			NARRATE,
			Some(reader_key),
			json!({"slug": SLUG, "dry_run": true}),
			404,
		)
		.await;
	server
		.post(
			"/rpc/withdraw_case",
			Some(owner_key),
			json!({"slug": SLUG}),
			200,
		)
		.await;
	assert_eq!(
		server
			.http(Method::GET, &current_clip, None, Body::empty())
			.await
			.status(),
		404
	);
	assert_eq!(
		server
			.http(Method::GET, &current_clip, Some(reader_key), Body::empty())
			.await
			.status(),
		404
	);
}

#[tokio::test]
async fn narrator_closes_without_a_key_and_refuses_walkthrough_and_daily_limits() {
	let disabled = Harness::new(Narrator::from_settings(None, None)).await;
	let (token, owner) = disabled.sign_in("disabled").await;
	disabled
		.insert_case(owner, CaseDocument::from_json(STARSHIP).unwrap())
		.await;
	let result = disabled
		.post(
			NARRATE,
			Some(&token),
			json!({"slug": SLUG, "dry_run": true}),
			503,
		)
		.await;
	assert_eq!(result["error"], "narration_unavailable");
	assert!(result["message"].as_str().unwrap().contains("not set up"));
	assert!(
		disabled
			.clips(SLUG, Some(&token))
			.await
			.iter()
			.all(Option::is_none)
	);

	let speech = Arc::new(RecordedSpeech::default());
	let capped = Harness::new(speech.narrator(Limits {
		walkthrough: 1,
		..Limits::default()
	}))
	.await;
	let (token, owner) = capped.sign_in("capped").await;
	capped
		.insert_case(owner, CaseDocument::from_json(STARSHIP).unwrap())
		.await;
	let result = capped
		.post(
			NARRATE,
			Some(&token),
			json!({"slug": SLUG, "dry_run": true}),
			400,
		)
		.await;
	assert_eq!(result["error"], "walkthrough_character_limit");
	assert!(speech.texts().is_empty());

	let document = CaseDocument::from_json(STARSHIP).unwrap();
	let maximum = playback_texts(&document)
		.unwrap()
		.iter()
		.map(|text| text.chars().count() as i64)
		.sum();
	let limits = Limits {
		daily: NarrationBudgets {
			account: maximum,
			server: maximum,
			..Limits::default().daily
		},
		..Limits::default()
	};
	let server = Harness::new(speech.narrator(limits)).await;
	let (token, owner) = server.sign_in("budget").await;
	let (other_token, other) = server.sign_in("other").await;
	server.insert_case(owner, document).await;
	let quote = server.quote(SLUG, &token).await;
	server.confirm(SLUG, &token, &quote, 200).await;
	let calls = speech.texts().len();

	for (slug, token, account, expected) in [
		("edited-case", &token, owner, "narration_account_budget"),
		("other-case", &other_token, other, "narration_server_budget"),
	] {
		let mut changed: Value = serde_json::from_str(STARSHIP).unwrap();
		changed["slug"] = json!(slug);
		changed["walkthrough"]["steps"][0]["narration"][0]["text"] =
			json!("This sentence needs an additional clip.");
		server
			.insert_case(
				account,
				CaseDocument::from_json(&changed.to_string()).unwrap(),
			)
			.await;
		let quote = server.quote(slug, token).await;
		assert!(quote.characters_to_send > 0);
		assert_eq!(
			server.confirm(slug, token, &quote, 429).await["error"],
			expected
		);
	}

	assert_eq!(speech.texts().len(), calls);
}

#[tokio::test]
async fn one_account_cannot_run_two_jobs_and_matching_text_does_not_block_other_accounts() {
	let speech = Arc::new(RecordedSpeech {
		pause: Some((Notify::new(), Notify::new())),
		..RecordedSpeech::default()
	});
	let (entered, resume) = speech.pause.as_ref().unwrap();
	let server = Harness::new(speech.narrator(Limits::default())).await;
	let (token, owner) = server.sign_in("first").await;
	let (other_token, other) = server.sign_in("second").await;
	let mut document = CaseDocument::from_json(STARSHIP).unwrap();
	server.insert_case(owner, document.clone()).await;
	document.slug = "same-words".to_owned();
	server.insert_case(other, document).await;
	let quote = server.quote(SLUG, &token).await;
	let job = {
		let (server, token, quote) = (server.clone(), token.clone(), quote.clone());
		tokio::spawn(async move { server.confirm(SLUG, &token, &quote, 200).await })
	};
	tokio::time::timeout(Duration::from_secs(5), entered.notified())
		.await
		.unwrap();
	let busy_quote = server.quote(SLUG, &token).await;
	assert_eq!(
		server.confirm(SLUG, &token, &busy_quote, 409).await["error"],
		"narration_account_busy"
	);
	let other_quote = server.quote("same-words", &other_token).await;
	assert_eq!(
		server
			.confirm("same-words", &other_token, &other_quote, 200)
			.await["characters_to_send"],
		quote.characters_to_send,
	);
	resume.notify_one();
	job.await.unwrap();
	assert_eq!(
		server.clips(SLUG, Some(&token)).await,
		server.clips("same-words", Some(&other_token)).await
	);
}

#[tokio::test]
async fn failed_provider_attempt_is_skipped_then_can_be_retried() {
	let speech = Arc::new(RecordedSpeech {
		fail_at: Some(2),
		..RecordedSpeech::default()
	});
	let server = Harness::new(speech.narrator(Limits::default())).await;
	let (token, owner) = server.sign_in("retry").await;
	server
		.insert_case(owner, CaseDocument::from_json(STARSHIP).unwrap())
		.await;
	let quote = server.quote(SLUG, &token).await;
	assert_eq!(
		server.confirm(SLUG, &token, &quote, 504).await["error"],
		"narration_provider_timeout"
	);
	let clips = server.clips(SLUG, Some(&token)).await;
	assert!(clips[0].is_some());
	assert!(clips[1..].iter().all(Option::is_none));
	assert_eq!(
		server.confirm(SLUG, &token, &quote, 409).await["error"],
		"narration_confirmation_required"
	);
	assert_eq!(speech.texts().len(), 2);

	let deferred = server.quote(SLUG, &token).await;
	assert_eq!(deferred.deferred.len(), 1);
	assert_eq!(deferred.deferred[0].stop, 1);
	server.confirm(SLUG, &token, &deferred, 200).await;
	assert!(server.clips(SLUG, Some(&token)).await[1].is_none());
	server
		.db
		.system("advance the retry clock")
		.execute(Statement {
			sql:
				"UPDATE walkthrough_audio SET retry_at = unixepoch() - 1 WHERE retry_at IS NOT NULL"
					.to_owned(),
			args: Vec::new(),
		})
		.await
		.unwrap();
	let retry = server.quote(SLUG, &token).await;
	assert!(retry.deferred.is_empty());
	assert!(retry.characters_to_send > 0);
	server.confirm(SLUG, &token, &retry, 200).await;
	assert!(
		server
			.clips(SLUG, Some(&token))
			.await
			.iter()
			.all(Option::is_some)
	);
}

#[tokio::test]
async fn confirmation_must_be_issued_by_a_preview() {
	let speech = Arc::new(RecordedSpeech::default());
	let server = Harness::new(speech.narrator(Limits::default())).await;
	let (token, owner) = server.sign_in("forge").await;
	let document = CaseDocument::from_json(STARSHIP).unwrap();
	// A fixed input calculates the former client-derivable confirmation.
	let mut seed = document.revision().unwrap();
	let mut seen = BTreeSet::new();
	for text in playback_texts(&document).unwrap() {
		if seen.insert(text.clone()) {
			seed.push_str(&prepare_speech(&text, StockVoice::Elara).unwrap().hash);
		}
	}
	server.insert_case(owner, document).await;
	server
		.post(
			NARRATE,
			Some(&token),
			json!({
				"slug": SLUG, "dry_run": false, "confirmation": narration_text_hash(&seed)
			}),
			409,
		)
		.await;
	assert!(speech.texts().is_empty());
}

#[tokio::test]
async fn confirmation_cannot_be_replayed_or_used_after_expiry() {
	let speech = Arc::new(RecordedSpeech::default());
	let server = Harness::new(speech.narrator(Limits::default())).await;
	let (token, owner) = server.sign_in("expiry").await;
	server
		.insert_case(owner, CaseDocument::from_json(STARSHIP).unwrap())
		.await;
	let expired = server.quote(SLUG, &token).await;
	let db = server.db.system("simulate confirmation expiry");
	db.execute(Statement {
		sql: "UPDATE walkthrough_narration_confirmations SET expires_at = unixepoch() - 1"
			.to_owned(),
		args: Vec::new(),
	})
	.await
	.unwrap();
	server.confirm(SLUG, &token, &expired, 409).await;
	let quote = server.quote(SLUG, &token).await;
	server.confirm(SLUG, &token, &quote, 200).await;
	server.confirm(SLUG, &token, &quote, 409).await;
}

#[tokio::test]
async fn private_narration_has_no_effect_on_another_owners_quote() {
	let speech = Arc::new(RecordedSpeech::default());
	let server = Harness::new(speech.narrator(Limits::default())).await;
	let (first, owner) = server.sign_in("isolated-first").await;
	let (second, other) = server.sign_in("isolated-second").await;
	let mut document = CaseDocument::from_json(STARSHIP).unwrap();
	server.insert_case(owner, document.clone()).await;
	document.slug = "same-words".to_owned();
	server.insert_case(other, document).await;
	let quote = server.quote(SLUG, &first).await;
	server.confirm(SLUG, &first, &quote, 200).await;
	let other_quote = server.quote("same-words", &second).await;
	assert_eq!(other_quote.characters_to_send, quote.characters_to_send);
	assert_eq!(other_quote.characters_already_stored, 0);
	let first_clip = server.clips(SLUG, Some(&first)).await[0].clone().unwrap();
	let guessed = walkthrough_audio_path("same-words", &first_clip);
	assert_eq!(
		server
			.http(Method::GET, &guessed, Some(&second), Body::empty())
			.await
			.status(),
		404
	);
}

#[tokio::test]
async fn narration_disclosure_names_the_generated_text_and_provider_terms() {
	let server =
		Harness::new(Arc::new(RecordedSpeech::default()).narrator(Limits::default())).await;
	let (token, owner) = server.sign_in("disclosure").await;
	server
		.insert_case(owner, CaseDocument::from_json(STARSHIP).unwrap())
		.await;
	let quote = server.quote(SLUG, &token).await;
	assert!(quote.disclosure.contains("contrary-evidence"));
	assert!(
		quote
			.disclosure
			.contains("https://elevenlabs.io/terms-of-use")
	);
	assert!(
		!quote.disclosure.contains('\t')
			&& !quote.disclosure.contains("+\t")
			&& !quote.disclosure.contains("  "),
		"{}",
		quote.disclosure
	);
}

#[tokio::test]
async fn paid_recordings_guard_the_database_rollback() {
	let speech = Arc::new(RecordedSpeech::default());
	let server = Harness::new(speech.narrator(Limits::default())).await;
	let (token, owner) = server.sign_in("rollback").await;
	server
		.insert_case(owner, CaseDocument::from_json(STARSHIP).unwrap())
		.await;
	let quote = server.quote(SLUG, &token).await;
	server.confirm(SLUG, &token, &quote, 200).await;
	let steps = plumb_db::MIGRATIONS
		.iter()
		.rev()
		.position(|migration| migration.name.ends_with("_walkthrough_narration"))
		.unwrap()
		+ 1;
	let error = server
		.db
		.rollback(plumb_db::MIGRATIONS, steps)
		.await
		.unwrap_err();
	assert!(
		matches!(
			&error,
			MigrationError::Failed {
				source: DbError::Check { constraint: Some(name), .. },
				..
			} if name == "back_up_paid_walkthrough_audio"
		),
		"{error:#?}"
	);
	// Restore the newer auth tables before using the original session again.
	server.db.migrate(plumb_db::MIGRATIONS).await.unwrap();
	assert!(
		server
			.clips(SLUG, Some(&token))
			.await
			.iter()
			.all(Option::is_some)
	);
}

#[tokio::test]
async fn custom_audio_routes_limit_callers() {
	let server =
		Harness::new(Arc::new(RecordedSpeech::default()).narrator(Limits::default())).await;
	for _ in 0..90 {
		server
			.post(
				"/rpc/walkthrough_audio",
				None,
				json!({"slug": "missing"}),
				404,
			)
			.await;
	}
	let mut limited = false;
	for _ in 0..90 {
		let response = server
			.http(
				Method::GET,
				"/walkthrough-audio/missing/invalid.mp3",
				None,
				Body::empty(),
			)
			.await;
		if response.status() == 429 {
			assert!(response.headers().contains_key(header::RETRY_AFTER));
			limited = true;
			break;
		}
	}
	assert!(limited);
}

#[tokio::test]
async fn reverting_an_edit_does_not_reinstate_its_preview() {
	let speech = Arc::new(RecordedSpeech::default());
	let server = Harness::new(speech.narrator(Limits::default())).await;
	let (token, owner) = server.sign_in("reverted").await;
	let document = CaseDocument::from_json(STARSHIP).unwrap();
	let mut row = server.insert_case(owner, document.clone()).await;
	let quote = server.quote(SLUG, &token).await;
	let db = server.db.system("edit and revert a case");
	row.document.0.title.push_str(" edited");
	row.save(&db).await.unwrap();
	row.document = DbJson(document);
	row.save(&db).await.unwrap();
	server.confirm(SLUG, &token, &quote, 409).await;
	assert!(speech.texts().is_empty());
}

#[tokio::test]
async fn storage_budget_refuses_before_provider_contact() {
	let speech = Arc::new(RecordedSpeech::default());
	let mut limits = Limits::default();
	limits.daily.storage = limits.daily.max_clip_bytes - 1;
	let server = Harness::new(speech.narrator(limits)).await;
	let (token, owner) = server.sign_in("storage").await;
	server
		.insert_case(owner, CaseDocument::from_json(STARSHIP).unwrap())
		.await;
	let quote = server.quote(SLUG, &token).await;
	assert_eq!(
		server.confirm(SLUG, &token, &quote, 507).await["error"],
		"narration_storage_full"
	);
	assert!(speech.texts().is_empty());
}

#[tokio::test]
async fn case_edits_prune_only_obsolete_audio_after_the_grace_period() {
	let speech = Arc::new(RecordedSpeech::default());
	let server = Harness::new(speech.narrator(Limits::default())).await;
	let (token, owner) = server.sign_in("cleanup").await;
	let mut row = server
		.insert_case(owner, CaseDocument::from_json(STARSHIP).unwrap())
		.await;
	let quote = server.quote(SLUG, &token).await;
	server.confirm(SLUG, &token, &quote, 200).await;
	let old = server.clips(SLUG, Some(&token)).await[0].clone().unwrap();

	let mut changed: Value = serde_json::from_str(STARSHIP).unwrap();
	changed["walkthrough"]["steps"][0]["narration"][0]["text"] = json!("The words have changed.");
	row.document = DbJson(CaseDocument::from_json(&changed.to_string()).unwrap());
	let db = server.db.system("age an orphaned test clip");
	row.save(&db).await.unwrap();
	plumb_db::collect_narration(&db).await.unwrap();
	let object = || WalkthroughAudio::query().filter(|clip| clip.audio_hash.eq(old.as_str()));
	assert!(object().first(&db).await.unwrap().is_some());
	db.execute(Statement {
		sql: "UPDATE walkthrough_audio SET unreferenced_since = unixepoch() - 604801 WHERE unreferenced_since IS NOT NULL".to_owned(),
		args: Vec::new(),
	}).await.unwrap();
	plumb_db::collect_narration(&db).await.unwrap();
	assert!(object().first(&db).await.unwrap().is_none());
	assert!(
		server.clips(SLUG, Some(&token)).await[1..]
			.iter()
			.all(Option::is_some)
	);
}

#[tokio::test]
async fn a_clip_read_completes_while_another_connection_holds_the_write_lock() {
	let file = std::env::temp_dir().join(format!("plumb-audio-{}.sqlite3", Id::<Case>::new()));
	let url = format!("sqlite://{}", file.display());
	let db = Db::connect(&url).await.unwrap();
	let speech = Arc::new(RecordedSpeech::default());
	let server = Harness::with_db(speech.narrator(Limits::default()), db).await;
	let (token, owner) = server.sign_in("readlock").await;
	server
		.insert_case(owner, CaseDocument::from_json(STARSHIP).unwrap())
		.await;
	let quote = server.quote(SLUG, &token).await;
	server.confirm(SLUG, &token, &quote, 200).await;
	let clips = server.clips(SLUG, Some(&token)).await;
	let clip = walkthrough_audio_path(SLUG, clips[0].as_ref().unwrap());
	let writer = server.db.begin().await.unwrap();
	let read = tokio::time::timeout(
		Duration::from_secs(2),
		server.http(Method::GET, &clip, Some(&token), Body::empty()),
	)
	.await;
	writer.rollback().await.unwrap();
	drop(server);
	std::fs::remove_file(file).unwrap();
	assert_eq!(read.unwrap().status(), 200);
}

#[test]
fn rejects_voice_names_outside_the_stock_list() {
	assert!(matches!(
		Narrator::from_settings(Some("fixture-key"), Some("arbitrary-id")).synthesis,
		Err(SetupError::Invalid)
	));
}

#[tokio::test]
async fn ambiguous_attempts_are_visible_in_the_next_preview() {
	let speech = Arc::new(RecordedSpeech {
		fail_at: Some(2),
		..RecordedSpeech::default()
	});
	let server = Harness::new(speech.narrator(Limits::default())).await;
	let (owner_key, owner) = server.sign_in("deferred").await;
	let (other_key, other) = server.sign_in("unaffected").await;
	let mut document = CaseDocument::from_json(STARSHIP).unwrap();
	server.insert_case(owner, document.clone()).await;
	document.slug = "unaffected".into();
	server.insert_case(other, document).await;
	let quote = server.quote(SLUG, &owner_key).await;
	server.confirm(SLUG, &owner_key, &quote, 504).await;
	let next = server
		.post(
			NARRATE,
			Some(&owner_key),
			json!({"slug": SLUG, "dry_run": true}),
			200,
		)
		.await;
	assert_eq!(next["deferred"][0]["stop"], 1);
	assert!(next["deferred"][0]["retry_at"].as_i64().unwrap() > leptoskit::db::now().timestamp());
	let other_quote = server.quote("unaffected", &other_key).await;
	server
		.confirm("unaffected", &other_key, &other_quote, 200)
		.await;
}
