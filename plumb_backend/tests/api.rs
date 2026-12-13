//! The actual RPC and email-code routes on migrated, in-memory SQLite.

#![cfg(feature = "server")]

use http_body_util::BodyExt;
use leptoskit::auth::Auth;
use leptoskit::auth::Keys;
use leptoskit::auth::Mailbox;
use leptoskit::db::Connection;
use leptoskit::db::Db;
use leptoskit::db::DbError;
use leptoskit::db::MigrationError;
use leptoskit::db::Statement;
use leptoskit::db::Value as DbValue;
use leptoskit::server::axum::Router;
use leptoskit::server::axum::body::Body;
use leptoskit::server::axum::http::Request;
use leptoskit::server::axum::http::StatusCode;
use leptoskit::server::axum::http::header;
use leptoskit::server::tokio;
use leptoskit_rpc::FnError;
use leptoskit_rpc::Operation;
use plumb_backend::rpc::investigations::DeleteInvestigation;
use plumb_backend::rpc::investigations::EvaluateInvestigation;
use plumb_backend::rpc::investigations::ListInvestigations;
use plumb_backend::rpc::investigations::SaveInvestigation;
use plumb_db::Case;
use plumb_db::NewCase;
use plumb_db::ReleaseSource;
use plumb_db::User;
use plumb_engine::Verdict;
use plumb_engine::evaluate;
use plumb_shared::case::CaseDocument;
use plumb_shared::case::ClaimCheck;
use plumb_shared::investigation;
use plumb_shared::records::Answer;
use plumb_shared::records::CaseDetail;
use plumb_shared::records::CaseSummary;
use plumb_shared::records::Clip;
use plumb_shared::records::NearbyQuestion;
use plumb_shared::records::Page;
use plumb_shared::records::Question;
use plumb_shared::records::QuestionDetail;
use plumb_shared::records::SavedBreak;
use plumb_shared::records::VerdictCounts;
use serde::de::DeserializeOwned;
use serde_json::Value;
use serde_json::json;
use tower::ServiceExt;
use uuid::Uuid;

const FIXTURE: &str = include_str!("../../plumb_shared/tests/fixtures/harbour-sound.json");

struct Server {
	db: Db,
	router: Router,
	mailbox: Mailbox,
}

impl Server {
	async fn start() -> Self {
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
		let operations = plumb_backend::operations(db.clone()).identify(auth.clone());
		let router = plumb_backend::router(&operations)
			.merge(auth.router())
			.layer(auth.layer());
		Self {
			db,
			router,
			mailbox,
		}
	}

	async fn post(&self, path: &str, token: Option<&str>, body: Value) -> (StatusCode, String) {
		let mut request = Request::post(path).header(header::CONTENT_TYPE, "application/json");
		if let Some(token) = token {
			request = request.header(header::AUTHORIZATION, format!("Bearer {token}"));
		}

		let response = self
			.router
			.clone()
			.oneshot(request.body(Body::from(body.to_string())).unwrap())
			.await
			.unwrap();
		let status = response.status();
		let bytes = response.into_body().collect().await.unwrap().to_bytes();
		(status, String::from_utf8(bytes.to_vec()).unwrap())
	}

	async fn call<T: DeserializeOwned>(&self, name: &str, token: Option<&str>, body: Value) -> T {
		let (status, result) = self.post(&format!("/rpc/{name}"), token, body).await;
		assert_eq!(status, StatusCode::OK, "{name}: {result}");
		serde_json::from_str(&result).unwrap_or_else(|error| panic!("{name}: {error}: {result}"))
	}

	async fn run<O: Operation>(&self, token: Option<&str>, operation: O) -> O::Output {
		self.call(O::NAME, token, json!(operation)).await
	}

	async fn assert_rollback_guard(&self, migration: &str, constraint: &str) {
		let steps = plumb_db::MIGRATIONS
			.iter()
			.rev()
			.position(|entry| entry.name.ends_with(migration))
			.unwrap()
			+ 1;
		let error = self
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
				} if name == constraint
			),
			"{error:#?}"
		);
		self.db.migrate(plumb_db::MIGRATIONS).await.unwrap();
	}

	async fn rejected(
		&self,
		name: &str,
		token: Option<&str>,
		body: Value,
		expected: StatusCode,
	) -> String {
		let (status, result) = self.post(&format!("/rpc/{name}"), token, body).await;
		assert_eq!(status, expected, "{name}: {result}");
		result
	}

	async fn sign_in(&self, name: &str) -> String {
		let email = format!("{name}@example.test");
		let (status, body) = self
			.post("/auth/email/send", None, json!({"email": email}))
			.await;
		assert!(status.is_success(), "{status}: {body}");
		let mail = self.mailbox.latest_to(&email).unwrap();
		let code = mail.subject.rsplit(' ').next().unwrap();
		let (status, body) = self
			.post(
				"/auth/email/verify",
				None,
				json!({"email": email, "code": code, "transport": "bearer"}),
			)
			.await;
		assert_eq!(status, StatusCode::OK, "{body}");
		serde_json::from_str::<Value>(&body).unwrap()["tokens"]["access_token"]
			.as_str()
			.unwrap()
			.to_owned()
	}

	async fn publish_fixture(&self, document: CaseDocument) {
		let name = format!("editor-{}", document.slug);
		let token = self.sign_in(&name).await;
		let owner = User::query()
			.filter(|row| row.name.eq(name.as_str()))
			.one(&self.db)
			.await
			.unwrap();
		let input = json!({"slug": document.slug, "revision": document.revision().unwrap()});
		NewCase::from_document(document, Some(owner.id))
			.insert(&self.db.system("stage case fixture"))
			.await
			.unwrap();
		self.call::<()>("release_case", Some(&token), input).await;
	}

	async fn ask(&self, token: &str, text: &str, lat: f64, lon: f64) -> Question {
		self.call("ask_question", Some(token), ask_input(text, lat, lon))
			.await
	}
}

fn clip_input(collection: Option<&str>) -> Value {
	json!({
		"input": {
			"url": "https://example.test/harbour",
			"title": "Harbour log",
			"site": "Log",
			"author": "Reporter",
			"published_at": "2026-01-05T12:30:00Z",
			"quote": "We heard the signal",
			"note": "Check the delay",
			"origin": "extension",
			"collection": collection
		}
	})
}

fn ask_input(text: &str, lat: f64, lon: f64) -> Value {
	json!({"input": {"text": text, "place": {"label": "Subject place", "point": {"lat_deg": lat, "lon_deg": lon}}}})
}

fn answer_input(id: Uuid) -> Value {
	json!({"id": id, "content": {"kind": "measurement", "value": 4.0, "uncertainty": 0.1, "unit": "m", "method": "Tape measure"}})
}

fn break_input(slug: &str, distance: f64) -> Value {
	json!({"input": {"case_slug": slug, "claim_id": "sound-delay", "inputs": {"distance": distance}, "note": "Changed the distance"}})
}

#[tokio::test]
async fn every_write_requires_sign_in_and_reports_a_typed_error() {
	let server = Server::start().await;

	for (name, body) in [
		("save_clip", clip_input(None)),
		("update_clip", json!({"id": Uuid::nil(), "changes": {}})),
		("delete_clip", json!({"id": Uuid::nil()})),
		("save_break", break_input("harbour-sound", 3275.0)),
		("ask_question", ask_input("How deep is it?", 0.0, 0.0)),
		("answer_question", answer_input(Uuid::nil())),
		("list_clips", json!({})),
		("get_clip", json!({"id": Uuid::nil()})),
		("list_my_cases", json!({})),
		("list_investigations", json!({})),
		(
			"save_investigation",
			json!({"id": null, "case": investigation::examples()[0]}),
		),
		("delete_investigation", json!({"id": Uuid::nil()})),
	] {
		let wire = server
			.rejected(name, None, body, StatusCode::UNAUTHORIZED)
			.await;
		assert_eq!(
			FnError::from_wire(&wire).code(),
			Some("sign_in_required"),
			"{wire}"
		);
	}
}

#[tokio::test]
async fn investigations_are_private_to_their_owner() {
	let server = Server::start().await;
	let owner = server.sign_in("owner").await;
	let neighbour = server.sign_in("neighbour").await;
	let mut case = investigation::examples().remove(0);
	let saved = server
		.run(
			Some(&owner),
			SaveInvestigation {
				id: None,
				case: case.clone(),
			},
		)
		.await;
	assert_eq!(saved.case, case);
	let id = saved.id;
	case.title = "Edited observation".into();

	assert!(
		server
			.run(Some(&neighbour), ListInvestigations {})
			.await
			.is_empty()
	);
	for (name, body) in [
		("save_investigation", json!({"id": id, "case": case})),
		("delete_investigation", json!({"id": id})),
	] {
		let wire = server
			.rejected(name, Some(&neighbour), body, StatusCode::NOT_FOUND)
			.await;
		assert_eq!(
			FnError::from_wire(&wire).code(),
			Some("not_found"),
			"{wire}"
		);
	}
	assert_eq!(
		server.run(Some(&owner), ListInvestigations {}).await,
		[saved]
	);

	let updated = server
		.run(
			Some(&owner),
			SaveInvestigation {
				id: Some(id),
				case: case.clone(),
			},
		)
		.await;
	assert_eq!(updated.id, id);
	assert_eq!(updated.case, case);
	assert_eq!(
		server.run(Some(&owner), ListInvestigations {}).await,
		[updated]
	);
	assert!(server.run(Some(&owner), DeleteInvestigation { id }).await);
	assert!(
		server
			.run(Some(&owner), ListInvestigations {})
			.await
			.is_empty()
	);
	server
		.rejected(
			"save_investigation",
			Some(&owner),
			json!({"id": id, "case": case}),
			StatusCode::NOT_FOUND,
		)
		.await;
}

#[tokio::test]
async fn anonymous_evaluation_and_private_saves_use_the_same_model() {
	let server = Server::start().await;
	let owner = server.sign_in("observer").await;
	let mut case = investigation::examples().remove(0);
	let report = server
		.run(None, EvaluateInvestigation { case: case.clone() })
		.await;
	assert_eq!(report, investigation::evaluate(&case).unwrap());
	let saved = server
		.run(
			Some(&owner),
			SaveInvestigation {
				id: None,
				case: case.clone(),
			},
		)
		.await;

	case.scenarios.clear();
	let message = investigation::evaluate(&case).unwrap_err();
	for (name, token, body) in [
		("evaluate_investigation", None, json!({"case": case})),
		(
			"save_investigation",
			Some(owner.as_str()),
			json!({"id": null, "case": case}),
		),
		(
			"save_investigation",
			Some(owner.as_str()),
			json!({"id": saved.id, "case": case}),
		),
	] {
		let wire = server
			.rejected(name, token, body, StatusCode::BAD_REQUEST)
			.await;
		assert_eq!(FnError::from_wire(&wire).message(), message, "{wire}");
	}
	assert_eq!(
		server.run(Some(&owner), ListInvestigations {}).await,
		[saved]
	);
}

#[tokio::test]
async fn clips_are_paginated_and_private_to_their_owner() {
	let server = Server::start().await;
	let owner = server.sign_in("owner").await;
	let neighbour = server.sign_in("neighbour").await;
	let first: Clip = server
		.call("save_clip", Some(&owner), clip_input(Some("Harbour")))
		.await;
	let second: Clip = server
		.call("save_clip", Some(&owner), clip_input(None))
		.await;
	assert_ne!(first.id, second.id);
	assert_eq!(first.content.quote.as_deref(), Some("We heard the signal"));
	assert!(first.case_slug.is_none());

	let page: Page<Clip> = server
		.call(
			"list_clips",
			Some(&owner),
			json!({"page": {"offset": 0, "limit": 1}}),
		)
		.await;
	assert_eq!(page.items, std::slice::from_ref(&second));
	assert_eq!(page.next_offset, Some(1));
	let page: Page<Clip> = server
		.call(
			"list_clips",
			Some(&owner),
			json!({"page": {"offset": page.next_offset, "limit": 1}}),
		)
		.await;
	assert_eq!(page.items, std::slice::from_ref(&first));
	assert_eq!(page.next_offset, None);

	let named: Page<Clip> = server
		.call(
			"list_clips",
			Some(&owner),
			json!({"collection": {"kind": "named", "name": "Harbour"}}),
		)
		.await;
	assert_eq!(named.items, std::slice::from_ref(&first));
	let unfiled: Page<Clip> = server
		.call(
			"list_clips",
			Some(&owner),
			json!({"collection": {"kind": "unfiled"}}),
		)
		.await;
	assert_eq!(unfiled.items, [second]);

	let clips: Page<Clip> = server.call("list_clips", Some(&neighbour), json!({})).await;
	assert!(clips.items.is_empty());
	for (name, input) in [
		("get_clip", json!({"id": first.id})),
		(
			"update_clip",
			json!({"id": first.id, "changes": {"note": {"kind": "clear"}}}),
		),
		("delete_clip", json!({"id": first.id})),
	] {
		let wire = server
			.rejected(name, Some(&neighbour), input, StatusCode::NOT_FOUND)
			.await;
		assert_eq!(
			FnError::from_wire(&wire).code(),
			Some("not_found"),
			"{wire}"
		);
	}
	let owned: Clip = server
		.call("get_clip", Some(&owner), json!({"id": first.id}))
		.await;
	assert_eq!(owned, first);
	let updated: Clip = server.call("update_clip", Some(&owner), json!({
		"id": first.id, "changes": {"note": {"kind": "set", "value": "Updated"}, "collection": {"kind": "clear"}}
	})).await;
	assert_eq!(updated.content.note.as_deref(), Some("Updated"));
	assert_eq!(updated.content.collection, None);
	let cleared: Clip = server.call("update_clip", Some(&owner), json!({
		"id": first.id, "changes": {"note": {"kind": "clear"}, "collection": {"kind": "set", "value": "Field"}}
	})).await;
	assert_eq!(cleared.content.note, None);
	assert_eq!(cleared.content.collection.as_deref(), Some("Field"));
	server
		.call::<()>("delete_clip", Some(&owner), json!({"id": first.id}))
		.await;
	server
		.rejected(
			"get_clip",
			Some(&owner),
			json!({"id": first.id}),
			StatusCode::NOT_FOUND,
		)
		.await;
}

#[tokio::test]
async fn cases_respect_visibility_and_verdicts_match_the_engine() {
	let server = Server::start().await;
	let owner = server.sign_in("owner").await;
	let neighbour = server.sign_in("neighbour").await;
	let document = CaseDocument::from_json(FIXTURE).unwrap();
	server.publish_fixture(document.clone()).await;

	let user = User::query()
		.filter(|row| row.name.eq("owner"))
		.one(&server.db)
		.await
		.unwrap();
	let mut private = document.clone();
	private.slug = "private-case".into();
	NewCase::from_document(private, Some(user.id))
		.insert(&server.db.system("test fixture"))
		.await
		.unwrap();

	let public: Page<CaseSummary> = server.call("list_public_cases", None, json!({})).await;
	assert_eq!(public.items.len(), 1);
	assert_eq!(public.items[0].slug, document.slug);
	let detail: CaseDetail = server
		.call("get_case", None, json!({"slug": document.slug}))
		.await;
	assert_eq!(detail.document, document);
	assert!(detail.public);

	let mut counts = VerdictCounts::default();
	for claim in document.claims {
		match claim.check {
			ClaimCheck::Physics(check) => {
				let finding = evaluate(check.instrument, &check.inputs).unwrap();
				assert_eq!(detail.findings[&claim.id], finding);
				counts.add(finding.verdict);
			}
			ClaimCheck::Evidence(_) => {
				assert!(!detail.findings.contains_key(&claim.id));
				counts.add(Verdict::CantTell);
			}
		}
	}
	assert_eq!(public.items[0].verdicts, counts);

	for token in [None, Some(neighbour.as_str())] {
		server
			.rejected(
				"get_case",
				token,
				json!({"slug": "private-case"}),
				StatusCode::NOT_FOUND,
			)
			.await;
	}
	let own: CaseDetail = server
		.call("get_case", Some(&owner), json!({"slug": "private-case"}))
		.await;
	assert!(!own.public);
	let mine: Page<CaseSummary> = server.call("list_my_cases", Some(&owner), json!({})).await;
	assert_eq!(mine.items[0].slug, "private-case");
	let their_cases: Page<CaseSummary> = server
		.call("list_my_cases", Some(&neighbour), json!({}))
		.await;
	assert!(their_cases.items.is_empty());
}

#[tokio::test]
async fn saves_only_verified_breaks_and_rescues() {
	let server = Server::start().await;
	let token = server.sign_in("observer").await;
	let document = CaseDocument::from_json(FIXTURE).unwrap();
	let mut broken = document.clone();
	broken.slug = "broken-baseline".into();
	let ClaimCheck::Physics(check) = &mut broken.claims[0].check else {
		panic!("expected physics")
	};
	check.inputs.set("distance", 8000.0);
	server.publish_fixture(document).await;
	server.publish_fixture(broken).await;
	let before: u64 = server
		.call(
			"count_breaks",
			None,
			json!({"case_slug": "harbour-sound", "claim_id": "sound-delay"}),
		)
		.await;
	assert_eq!(before, 0);

	for (distance, field) in [(3000.0, "inputs:"), (-1.0, "inputs.distance:")] {
		let error = server
			.rejected(
				"save_break",
				Some(&token),
				break_input("harbour-sound", distance),
				StatusCode::BAD_REQUEST,
			)
			.await;
		assert!(error.contains(field), "{error}");
	}

	let inside: SavedBreak = server
		.call(
			"save_break",
			Some(&token),
			break_input("harbour-sound", 3275.0),
		)
		.await;
	assert!(inside.within_plausible);
	assert_eq!(inside.inputs.get("distance"), Some(3275.0));
	assert_eq!(inside.inputs.get("delay"), Some(8.7));
	let outside: SavedBreak = server
		.call(
			"save_break",
			Some(&token),
			break_input("harbour-sound", 8000.0),
		)
		.await;
	assert!(!outside.within_plausible);
	let rescued: SavedBreak = server
		.call(
			"save_break",
			Some(&token),
			break_input("broken-baseline", 3000.0),
		)
		.await;
	assert!(rescued.within_plausible);
	assert_eq!(rescued.inputs.get("distance"), Some(3000.0));

	let count: u64 = server
		.call(
			"count_breaks",
			None,
			json!({"case_slug": "harbour-sound", "claim_id": "sound-delay"}),
		)
		.await;
	assert_eq!(count, 2);
	let page: Page<SavedBreak> = server
		.call(
			"list_breaks",
			None,
			json!({
				"case_slug": "harbour-sound", "claim_id": "sound-delay", "page": {"offset": 0, "limit": 1}
			}),
		)
		.await;
	assert_eq!(page.items, [outside]);
	assert_eq!(page.next_offset, Some(1));
}

#[tokio::test]
async fn questions_and_answers_are_public_and_names_are_opt_in() {
	let server = Server::start().await;
	let token = server.sign_in("observer").await;
	let document = CaseDocument::from_json(FIXTURE).unwrap();
	server.publish_fixture(document).await;

	let mut input = ask_input("How high is the quay?", 0.0, 0.0);
	input["input"]["case_slug"] = json!("harbour-sound");
	let question: Question = server.call("ask_question", Some(&token), input).await;
	assert_eq!(question.content.case_slug.as_deref(), Some("harbour-sound"));
	let measured: Answer = server
		.call("answer_question", Some(&token), answer_input(question.id))
		.await;
	assert_eq!(measured.author_name, None);
	let linked: Answer = server.call("answer_question", Some(&token), json!({
		"id": question.id, "content": {"kind": "document", "url": "https://example.test/plan", "note": "Plan shows the elevation"},
		"show_author": true
	})).await;
	assert_eq!(linked.author_name.as_deref(), Some("observer"));

	let detail: QuestionDetail = server
		.call(
			"get_question",
			None,
			json!({
				"id": question.id, "page": {"offset": 0, "limit": 1}
			}),
		)
		.await;
	assert_eq!(detail.question, question);
	assert_eq!(detail.answers.items, [linked]);
	assert_eq!(detail.answers.next_offset, Some(1));
	let detail: QuestionDetail = server
		.call(
			"get_question",
			None,
			json!({
				"id": question.id, "page": {"offset": 1, "limit": 1}
			}),
		)
		.await;
	assert_eq!(detail.answers.items, [measured]);
	assert_eq!(detail.answers.next_offset, None);

	let results: Page<NearbyQuestion> = server
		.call(
			"nearby_questions",
			None,
			json!({
				"point": {"lat_deg": 0.0, "lon_deg": 0.0}, "radius_m": 100.0
			}),
		)
		.await;
	assert_eq!(results.items[0].question, question);
	assert_eq!(results.items[0].answer_count, 2);
	assert_eq!(results.items[0].distance_m, 0.0);
}

#[tokio::test]
async fn nearby_search_orders_and_pages_across_the_antimeridian_and_pole() {
	let server = Server::start().await;
	let token = server.sign_in("observer").await;
	let near = server
		.ask(&token, "First across the antimeridian?", 0.0, -179.999)
		.await;
	let far = server
		.ask(&token, "Second across the antimeridian?", 0.0, -179.998)
		.await;
	server
		.ask(&token, "Outside the search?", 0.0, -179.99)
		.await;
	let mut search = json!({
		"point": {"lat_deg": 0.0, "lon_deg": 179.999}, "radius_m": 350.0, "page": {"offset": 0, "limit": 1}
	});
	let page: Page<NearbyQuestion> = server.call("nearby_questions", None, search.clone()).await;
	assert_eq!(page.items.len(), 1);
	assert_eq!(page.items[0].question.id, near.id);
	// For a geodesic along the equator, distance is the angle times the WGS 84 semi-major axis.
	check_distance(&page.items[0], 6_378_137.0 * 0.002_f64.to_radians());
	assert_eq!(page.next_offset, Some(1));
	search["page"]["offset"] = json!(1);
	let page: Page<NearbyQuestion> = server.call("nearby_questions", None, search).await;
	assert_eq!(page.items.len(), 1);
	assert_eq!(page.items[0].question.id, far.id);
	check_distance(&page.items[0], 6_378_137.0 * 0.003_f64.to_radians());
	assert_eq!(page.next_offset, None);

	let closer = server.ask(&token, "Up the meridian?", 89.99925, 0.0).await;
	let opposite = server
		.ask(&token, "On the other side of the pole?", 89.999, 180.0)
		.await;
	server
		.ask(&token, "Well past the pole?", 89.99, 180.0)
		.await;
	let page: Page<NearbyQuestion> = server
		.call(
			"nearby_questions",
			None,
			json!({
				"point": {"lat_deg": 89.999, "lon_deg": 0.0}, "radius_m": 250.0
			}),
		)
		.await;
	assert_eq!(
		page.items
			.iter()
			.map(|item| item.question.id)
			.collect::<Vec<_>>(),
		[closer.id, opposite.id]
	);
	// Over this short polar arc, the WGS 84 polar radius of curvature gives the distance to a millimetre.
	let polar_radius = 6_378_137.0 / (1.0 - 1.0 / 298.257_223_563);
	check_distance(&page.items[0], polar_radius * 0.00025_f64.to_radians());
	check_distance(&page.items[1], polar_radius * 0.002_f64.to_radians());
}

fn check_distance(result: &NearbyQuestion, expected: f64) {
	assert!(
		(result.distance_m - expected).abs() < 0.001,
		"{} != {expected}",
		result.distance_m
	);
}

#[tokio::test]
async fn rejected_inputs_name_the_invalid_fields() {
	let server = Server::start().await;
	let token = server.sign_in("observer").await;
	let mut bad_clip = clip_input(None);
	bad_clip["input"]["url"] = json!("ftp://example.test/file");
	let mut bad_answer = answer_input(Uuid::nil());
	bad_answer["content"]["uncertainty"] = json!(-0.1);
	for (operation, input, field) in [
		("save_clip", bad_clip, "url"),
		(
			"ask_question",
			ask_input("How high is it?", 91.0, 0.0),
			"place.point.lat_deg",
		),
		("answer_question", bad_answer, "content.uncertainty"),
		(
			"nearby_questions",
			json!({"point": {"lat_deg": 0.0, "lon_deg": 0.0}, "radius_m": 200_001.0}),
			"radius_m",
		),
		(
			"list_public_cases",
			json!({"page": {"offset": 0, "limit": 51}}),
			"page.limit",
		),
	] {
		let wire = server
			.rejected(operation, Some(&token), input, StatusCode::BAD_REQUEST)
			.await;
		assert_eq!(
			FnError::from_wire(&wire).message().split(':').next(),
			Some(field),
			"{wire}"
		);
	}
}

#[tokio::test]
async fn the_merged_bundle_updates_a_legacy_row_and_is_idempotent() {
	let server = Server::start().await;
	let document = plumb_shared::case::bundled_cases().unwrap().pop().unwrap();
	let mut legacy = document.clone();
	legacy.version = 1;
	legacy.walkthrough = None;
	// Existing rows predate the release receipt and use the v1 wire format.
	let mut wire = serde_json::to_value(&legacy).unwrap();
	for row in wire["evidence"].as_array_mut().unwrap() {
		row.as_object_mut().unwrap().remove("id");
	}
	let legacy = CaseDocument::from_json(&wire.to_string()).unwrap();
	let original = NewCase::from_document(legacy, None)
		.insert(&server.db.system("stage legacy bundle"))
		.await
		.unwrap();

	plumb_backend::publish_bundled_cases(&server.db)
		.await
		.unwrap();
	let row = Case::query()
		.filter(|row| row.slug.eq(document.slug.as_str()))
		.one(&server.db)
		.await
		.unwrap();
	assert_eq!(row.id, original.id);
	assert_eq!(row.document.0, document);
	assert!(row.public);
	let receipt = row.last_release().unwrap();
	assert_eq!(receipt.source, ReleaseSource::BundledBuild);
	assert_eq!(receipt.revision, document.revision().unwrap());

	plumb_backend::publish_bundled_cases(&server.db)
		.await
		.unwrap();
	let again = Case::query()
		.filter(|row| row.slug.eq(document.slug.as_str()))
		.one(&server.db)
		.await
		.unwrap();
	assert_eq!(again.last_release(), Some(receipt));
	assert_eq!(again.updated_at, row.updated_at);
}

#[tokio::test]
async fn a_case_requires_owner_release_for_each_revision() {
	let server = Server::start().await;
	let owner = server.sign_in("editor").await;
	let neighbour = server.sign_in("neighbour").await;
	let account = User::query()
		.filter(|row| row.name.eq("editor"))
		.one(&server.db)
		.await
		.unwrap()
		.id;
	let document = CaseDocument::from_json(FIXTURE).unwrap();
	let slug = document.slug.clone();
	let revision = document.revision().unwrap();
	let release = json!({"slug": slug, "revision": revision});
	let db = server.db.system("case release invariant test");

	let mut incorrectly_public = NewCase::from_document(document.clone(), Some(account));
	incorrectly_public.public = true;
	let error = incorrectly_public.insert(&db).await.unwrap_err();
	assert!(
		error.to_string().contains("release the current revision"),
		"{error}"
	);

	let mut row = NewCase::from_document(document.clone(), Some(account))
		.insert(&db)
		.await
		.unwrap();
	server
		.rejected(
			"release_case",
			None,
			release.clone(),
			StatusCode::UNAUTHORIZED,
		)
		.await;
	server
		.rejected(
			"release_case",
			Some(&neighbour),
			release.clone(),
			StatusCode::NOT_FOUND,
		)
		.await;
	server
		.rejected(
			"get_case",
			None,
			json!({"slug": slug}),
			StatusCode::NOT_FOUND,
		)
		.await;
	let draft: CaseDetail = server
		.call("get_case", Some(&owner), json!({"slug": slug}))
		.await;
	assert!(!draft.public);

	row.public = true;
	let error = row.save(&db).await.unwrap_err();
	assert!(
		error.to_string().contains("release the current revision"),
		"{error}"
	);
	server
		.call::<()>("release_case", Some(&owner), release.clone())
		.await;
	let public: CaseDetail = server.call("get_case", None, json!({"slug": slug})).await;
	assert!(public.public);

	let mut row = Case::query()
		.filter(|row| row.slug.eq(slug.as_str()))
		.one(&db)
		.await
		.unwrap();
	let receipt = row.last_release().unwrap().clone();
	assert_eq!(receipt.source, ReleaseSource::Owner(account));
	assert_eq!(receipt.revision, revision);

	row.document.0.summary = "The owner changed the case after releasing it.".into();
	row.save(&db).await.unwrap();
	let mut row = Case::query()
		.filter(|row| row.slug.eq(slug.as_str()))
		.one(&db)
		.await
		.unwrap();
	assert!(!row.public);
	assert_eq!(row.last_release(), Some(&receipt));
	server
		.rejected(
			"get_case",
			None,
			json!({"slug": slug}),
			StatusCode::NOT_FOUND,
		)
		.await;
	server
		.rejected("release_case", Some(&owner), release, StatusCode::CONFLICT)
		.await;

	row.document.0 = document;
	row.save(&db).await.unwrap();
	server
		.rejected(
			"get_case",
			None,
			json!({"slug": slug}),
			StatusCode::NOT_FOUND,
		)
		.await;
	server
		.call::<()>(
			"release_case",
			Some(&owner),
			json!({"slug": slug, "revision": revision}),
		)
		.await;
	let rereleased: CaseDetail = server.call("get_case", None, json!({"slug": slug})).await;
	assert!(rereleased.public);

	for (token, expected) in [
		(None, StatusCode::UNAUTHORIZED),
		(Some(neighbour.as_str()), StatusCode::NOT_FOUND),
	] {
		server
			.rejected("withdraw_case", token, json!({"slug": slug}), expected)
			.await;
	}
	server
		.call::<()>("withdraw_case", Some(&owner), json!({"slug": slug}))
		.await;
	server
		.rejected(
			"get_case",
			None,
			json!({"slug": slug}),
			StatusCode::NOT_FOUND,
		)
		.await;
	let withdrawn: CaseDetail = server
		.call("get_case", Some(&owner), json!({"slug": slug}))
		.await;
	assert!(!withdrawn.public);
	server
		.call::<()>(
			"release_case",
			Some(&owner),
			json!({"slug": slug, "revision": revision}),
		)
		.await;
	let published: CaseDetail = server.call("get_case", None, json!({"slug": slug})).await;
	assert!(published.public);
}

#[tokio::test]
async fn bundle_import_withdraws_removed_cases() {
	let server = Server::start().await;
	plumb_backend::publish_bundled_cases(&server.db)
		.await
		.unwrap();
	let db = server
		.db
		.system("stage a public case from an obsolete bundle");
	let document = CaseDocument::from_json(FIXTURE).unwrap();
	let revision = document.revision().unwrap();
	let mut owned = document.clone();
	owned.slug = "owned-harbour".into();
	server.publish_fixture(owned).await;
	NewCase::from_document(document, None)
		.insert(&db)
		.await
		.unwrap();
	db.execute(Statement::new(
		"UPDATE cases SET public = 1, release = json_set((SELECT release FROM cases WHERE slug = 'starship-flight-15'), '$.revision', ?1) WHERE slug = 'harbour-sound'",
		vec![DbValue::Text(revision)],
	)).await.unwrap();
	let previously_public: CaseDetail = server
		.call("get_case", None, json!({"slug": "harbour-sound"}))
		.await;
	assert!(previously_public.public);
	plumb_backend::publish_bundled_cases(&server.db)
		.await
		.unwrap();
	server
		.rejected(
			"get_case",
			None,
			json!({"slug": "harbour-sound"}),
			StatusCode::NOT_FOUND,
		)
		.await;
	let retained = Case::query()
		.filter(|row| row.slug.eq("harbour-sound"))
		.one(&db)
		.await
		.unwrap();
	assert!(retained.last_release().is_some());
	let owned: CaseDetail = server
		.call("get_case", None, json!({"slug": "owned-harbour"}))
		.await;
	assert!(owned.public);
}

#[tokio::test]
async fn health_is_available_over_get() {
	let response = Server::start()
		.await
		.router
		.oneshot(Request::get("/api/health").body(Body::empty()).unwrap())
		.await
		.unwrap();
	assert_eq!(response.status(), StatusCode::OK);
	let body = response.into_body().collect().await.unwrap().to_bytes();
	assert_eq!(
		serde_json::from_slice::<Value>(&body).unwrap(),
		json!({"ready": true})
	);
}

#[tokio::test]
async fn rollback_preserves_saved_investigations() {
	let server = Server::start().await;
	let owner = server.sign_in("owner").await;
	let saved = server
		.run(
			Some(&owner),
			SaveInvestigation {
				id: None,
				case: investigation::examples().remove(0),
			},
		)
		.await;
	server
		.assert_rollback_guard("_investigations", "preserve_saved_investigations")
		.await;
	assert_eq!(
		server.run(Some(&owner), ListInvestigations {}).await,
		[saved]
	);
}

#[tokio::test]
async fn release_schema_rollback_preserves_version_two_cases() {
	let server = Server::start().await;
	plumb_backend::publish_bundled_cases(&server.db)
		.await
		.unwrap();
	server
		.assert_rollback_guard("_case_releases", "restore_a_pre_upgrade_backup")
		.await;
	let case: CaseDetail = server
		.call("get_case", None, json!({"slug": "starship-flight-15"}))
		.await;
	assert_eq!(case.document.version, 2);
}

#[tokio::test]
async fn case_writes_use_the_explainer_renderer() {
	let server = Server::start().await;
	let mut document = CaseDocument::from_json(FIXTURE).unwrap();
	document.explainers[0].body = r#"<Progress value="full" />"#.into();
	let error = NewCase::from_document(document, None)
		.insert(&server.db.system("validate explainer fixture"))
		.await
		.unwrap_err();
	assert!(error.to_string().contains("explainers[0].body"), "{error}");
}

#[tokio::test]
async fn a_stored_case_from_a_newer_reader_gets_an_upgrade_error() {
	let server = Server::start().await;
	plumb_backend::publish_bundled_cases(&server.db)
		.await
		.unwrap();
	server
		.publish_fixture(CaseDocument::from_json(FIXTURE).unwrap())
		.await;
	server
		.db
		.system("simulate a newer stored case format")
		.execute(Statement::new(
			"UPDATE cases SET document = ?1 WHERE slug = ?2",
			vec![
				DbValue::Text(r#"{"version": 3, "future_section": {}}"#.to_owned()),
				DbValue::Text("starship-flight-15".to_owned()),
			],
		))
		.await
		.unwrap();

	let token = server.sign_in("newer-reader-test").await;
	let mut question = ask_input("How high was the stage?", 0.0, 0.0);
	question["input"]["case_slug"] = json!("starship-flight-15");
	for (operation, token, input) in [
		("get_case", None, json!({"slug": "starship-flight-15"})),
		("ask_question", Some(token.as_str()), question),
	] {
		let result = server
			.rejected(operation, token, input, StatusCode::CONFLICT)
			.await;
		assert_eq!(
			FnError::from_wire(&result).code(),
			Some("case_needs_newer_reader"),
			"{operation}"
		);
	}
	let compatible: Page<CaseSummary> = server.call("list_public_cases", None, json!({})).await;
	let public: Value = server
		.call("list_public_cases_with_count", None, json!({}))
		.await;
	assert_eq!(
		public["items"],
		serde_json::to_value(compatible.items).unwrap()
	);
	assert_eq!(public["items"].as_array().unwrap().len(), 1);
	assert_eq!(public["items"][0]["slug"], "harbour-sound");
	assert_eq!(public["skipped_newer"], 1);
	let first: Value = server
		.call(
			"list_public_cases_with_count",
			None,
			json!({"page": {"offset": 0, "limit": 1}}),
		)
		.await;
	assert_eq!(first["next_offset"], 1);
	let last: Value = server
		.call(
			"list_public_cases_with_count",
			None,
			json!({"page": {"offset": 1, "limit": 1}}),
		)
		.await;
	assert_eq!(last["next_offset"], Value::Null);
	assert_eq!(
		first["skipped_newer"].as_u64().unwrap() + last["skipped_newer"].as_u64().unwrap(),
		1
	);
}
