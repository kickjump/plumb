use std::sync::Mutex;

use http_body_util::BodyExt;
use leptoskit::auth::Auth;
use leptoskit::auth::Keys;
use leptoskit::auth::Mailbox;
use leptoskit::db::Json as DbJson;
use leptoskit::server::axum::body::Body;
use leptoskit::server::axum::http::Method;
use leptoskit::server::axum::http::Request;
use leptoskit::server::axum::response::Response;
use plumb_db::NewCase;
use plumb_db::User;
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
		let router = crate::operations(db.clone())
			.identify(auth.clone())
			.router()
			.merge(routes(narrator))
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

	async fn clips(&self, slug: &str, token: Option<&str>) -> Vec<Option<String>> {
		let json = self
			.post("/rpc/walkthrough_audio", token, json!({"slug": slug}), 200)
			.await;
		serde_json::from_value::<WalkthroughAudioManifest>(json)
			.unwrap()
			.clips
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
	assert_eq!(texts.len(), authored + 1);
	assert!(
		texts
			.last()
			.unwrap()
			.contains("I did a disservice to our booster GNC guys")
	);
	assert!(texts[2].contains("aborted itself for a GNC issue"));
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
	assert_private_clip(&server, &old_clip, &owner_key).await;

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

async fn assert_private_clip(server: &Harness, clip: &str, owner_key: &str) {
	let denied = server.http(Method::GET, clip, None, Body::empty()).await;
	assert_eq!(denied.status(), 404);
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
async fn concurrent_accounts_cannot_duplicate_a_clip_or_run_two_jobs() {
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
	assert_eq!(
		server.confirm(SLUG, &token, &quote, 409).await["error"],
		"narration_account_busy"
	);
	let other_quote = server.quote("same-words", &other_token).await;
	assert_eq!(
		server
			.confirm("same-words", &other_token, &other_quote, 409)
			.await["error"],
		"narration_clip_busy"
	);
	resume.notify_one();
	job.await.unwrap();
	assert_eq!(
		server
			.confirm("same-words", &other_token, &other_quote, 200)
			.await["characters_to_send"],
		0,
	);
	assert_eq!(
		server.clips(SLUG, Some(&token)).await,
		server.clips("same-words", Some(&other_token)).await
	);
}

#[tokio::test]
async fn failed_provider_attempt_cannot_be_billed_again() {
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
		"narration_clip_already_attempted"
	);
	assert_eq!(speech.texts().len(), 2);
}
