//! Agent HTTP and MCP contracts through the application router.

#![cfg(feature = "server")]

use std::net::SocketAddr;
use std::time::Duration;

use http_body_util::BodyExt;
use leptoskit::auth::Auth;
use leptoskit::auth::Keys;
use leptoskit::auth::Mailbox;
use leptoskit::db::Db;
use leptoskit::server::axum::Router;
use leptoskit::server::axum::body::Body;
use leptoskit::server::axum::extract::ConnectInfo;
use leptoskit::server::axum::http::Request;
use leptoskit::server::axum::http::StatusCode;
use leptoskit::server::axum::http::header;
use leptoskit::server::axum::http::request::Builder;
use plumb_shared::case::CASE_JSON_LIMIT;
use plumb_shared::investigation::evaluate;
use plumb_shared::investigation::examples;
use serde_json::Value;
use serde_json::json;
use tower::ServiceExt;

const READ: &str = "read_investigation";
const PROPOSE: &str = "propose_investigation";
const EVALUATE: &str = "evaluate_investigation";

async fn app() -> Router {
	let db = Db::connect("sqlite::memory:").await.unwrap();
	plumb_backend::router(&plumb_backend::operations(db))
}

fn mcp() -> Builder {
	Request::post("/mcp")
		.header(header::ACCEPT, "application/json, text/event-stream")
		.header("mcp-protocol-version", "2025-11-25")
}

fn authorized(request: Builder, token: &str) -> Builder {
	request.header(header::AUTHORIZATION, format!("Bearer {token}"))
}

async fn send(
	app: &Router,
	request: Builder,
	body: impl Into<Body>,
	expected: StatusCode,
) -> Value {
	let request = request
		.header(header::CONTENT_TYPE, "application/json")
		.body(body.into())
		.unwrap();
	let response = app.clone().oneshot(request).await.unwrap();
	assert_eq!(response.status(), expected);
	assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
	if expected == StatusCode::UNAUTHORIZED {
		assert_eq!(response.headers()[header::WWW_AUTHENTICATE], "Bearer");
	}
	if expected == StatusCode::TOO_MANY_REQUESTS {
		assert!(response.headers().contains_key(header::RETRY_AFTER));
	}
	let (parts, body) = response.into_parts();
	let bytes = body.collect().await.unwrap().to_bytes();
	if bytes.is_empty() {
		return Value::Null;
	}
	assert_eq!(parts.headers[header::CONTENT_TYPE], "application/json");
	serde_json::from_slice(&bytes).unwrap()
}

async fn pair(app: &Router, case: &Value) -> String {
	let response = send(
		app,
		Request::post("/agent/pair"),
		json!({"case":case}).to_string(),
		StatusCode::OK,
	)
	.await;
	let token = response["token"].as_str().unwrap();
	assert!(token.len() == 64 && token.bytes().all(|b| b.is_ascii_hexdigit()));
	assert_eq!(response["expires_in"], 1800);
	token.to_owned()
}

async fn pending(app: &Router, token: &str) -> Value {
	send(
		app,
		authorized(Request::get("/agent/proposal"), token),
		"",
		StatusCode::OK,
	)
	.await["proposal"]
		.take()
}

fn call(name: &str, arguments: Value) -> Value {
	json!({"jsonrpc":"2.0", "id":"call", "method":"tools/call", "params":{"name":name,"arguments":arguments}})
}

async fn tool(app: &Router, token: Option<&str>, name: &str, arguments: Value) -> Value {
	let request = token.map_or_else(mcp, |token| authorized(mcp(), token));
	let reply = send(
		app,
		request,
		call(name, arguments).to_string(),
		StatusCode::OK,
	)
	.await;
	assert_eq!(reply["jsonrpc"], "2.0");
	assert_eq!(reply["id"], "call");
	let result = &reply["result"];
	assert_eq!(result["isError"], false);
	assert_eq!(result["content"][0]["type"], "text");
	let text = result["content"][0]["text"].as_str().unwrap();
	assert_eq!(
		serde_json::from_str::<Value>(text).unwrap(),
		result["structuredContent"]
	);
	result["structuredContent"].clone()
}

#[tokio::test]
async fn anonymous_handshake_schemas_and_evaluation() {
	let app = app().await;
	let init = json!({
		"jsonrpc":"2.0", "id":1, "method":"initialize",
		"params":{"protocolVersion":"2025-06-18", "clientInfo":{"name":"test","version":"1"}, "capabilities":{}}
	});
	let reply = send(
		&app,
		Request::post("/mcp"),
		init.to_string(),
		StatusCode::OK,
	)
	.await;
	assert_eq!(reply["id"], 1);
	assert_eq!(reply["result"]["protocolVersion"], "2025-06-18");
	assert_eq!(reply["result"]["capabilities"], json!({"tools":{}}));

	let notification = json!({"jsonrpc":"2.0","method":"notifications/initialized"});
	assert_eq!(
		send(&app, mcp(), notification.to_string(), StatusCode::ACCEPTED).await,
		Value::Null
	);
	let ping = json!({"jsonrpc":"2.0","id":0,"method":"ping"});
	assert_eq!(
		send(&app, mcp(), ping.to_string(), StatusCode::OK).await["result"],
		json!({})
	);
	let list = json!({"jsonrpc":"2.0","id":2,"method":"tools/list"});
	let reply = send(&app, mcp(), list.to_string(), StatusCode::OK).await;
	let tools = reply["result"]["tools"].as_array().unwrap();
	assert_eq!(tools.len(), 3);
	for name in [EVALUATE, READ, PROPOSE] {
		let schema = &tools.iter().find(|t| t["name"] == name).unwrap()["inputSchema"];
		assert_eq!(schema["type"], "object");
		assert_eq!(schema["additionalProperties"], false);
		if name == READ {
			assert_eq!(schema["properties"], json!({}));
			continue;
		}
		assert_eq!(schema["required"], json!(["case"]));
		let fields = &schema["properties"]["case"]["properties"];
		assert_eq!(fields["origin"]["properties"]["lat"]["type"], "number");
		assert_eq!(
			fields["scenarios"]["items"]["properties"]["low"]["type"],
			"number"
		);
		let stances = &fields["evidence"]["items"]["properties"]["stances"]["items"];
		assert_eq!(
			stances["enum"],
			json!(["supports", "challenges", "neutral"])
		);
	}
	for case in examples() {
		let report = tool(&app, None, EVALUATE, json!({"case":case})).await;
		assert_eq!(report, json!(evaluate(&case).unwrap()));
	}
	send(
		&app,
		Request::get("/mcp"),
		"",
		StatusCode::METHOD_NOT_ALLOWED,
	)
	.await;
}

#[tokio::test]
async fn grants_isolate_snapshots_and_revisions_through_the_sign_in_layer() {
	let db = Db::connect("sqlite::memory:").await.unwrap();
	db.migrate_startup(plumb_db::MIGRATIONS, plumb_db::MIGRATION_SCHEMA)
		.await
		.unwrap();
	let auth = Auth::builder(&db, Keys::single("test", [9; 32]))
		.on_sign_up::<plumb_db::User>()
		.mailer(Mailbox::new())
		.origin("https://plumb.example")
		.build()
		.unwrap();
	let operations = plumb_backend::operations(db).identify(auth.clone());
	let app = plumb_backend::router(&operations).layer(auth.layer());
	let cases = examples();
	let first = json!(cases[0]);
	let other = json!(cases[1]);
	let a = pair(&app, &first).await;
	let b = pair(&app, &other).await;
	assert!(a != b);
	let request = authorized(mcp(), &a).header(header::ORIGIN, "https://plumb.example");
	let reply = send(
		&app,
		request,
		call(READ, json!({})).to_string(),
		StatusCode::OK,
	)
	.await;
	assert_eq!(reply["result"]["structuredContent"]["case"], first);
	let request = authorized(mcp(), &a).header(header::ORIGIN, "https://wrong.example");
	send(
		&app,
		request,
		call(READ, json!({})).to_string(),
		StatusCode::FORBIDDEN,
	)
	.await;
	assert_eq!(pending(&app, &a).await, Value::Null);
	let mut revised = first.clone();
	revised["tolerance"] = json!(3.0);
	let result = tool(&app, Some(&a), PROPOSE, json!({"case":revised})).await;
	assert_eq!(result, json!({"proposed":true,"applied":false}));
	assert_eq!(pending(&app, &b).await, Value::Null);
	assert_eq!(tool(&app, Some(&a), READ, json!({})).await["case"], first);
	assert_eq!(tool(&app, Some(&b), READ, json!({})).await["case"], other);

	let mut invalid = first.clone();
	invalid["scenarios"][0]["low"] = json!(-1);
	let body = json!({"case":invalid});
	send(
		&app,
		Request::post("/agent/pair"),
		body.to_string(),
		StatusCode::UNPROCESSABLE_ENTITY,
	)
	.await;
	let response = send(
		&app,
		authorized(mcp(), &a),
		call(PROPOSE, body).to_string(),
		StatusCode::OK,
	)
	.await;
	assert_eq!(response["result"]["isError"], true);
	let mut notification = call(PROPOSE, json!({"case":first}));
	notification.as_object_mut().unwrap().remove("id");
	send(
		&app,
		authorized(mcp(), &a),
		notification.to_string(),
		StatusCode::ACCEPTED,
	)
	.await;
	assert_eq!(pending(&app, &a).await, revised);

	send(
		&app,
		authorized(Request::delete("/agent/pair"), &a),
		"",
		StatusCode::NO_CONTENT,
	)
	.await;
	send(
		&app,
		authorized(mcp(), &a),
		call(READ, json!({})).to_string(),
		StatusCode::UNAUTHORIZED,
	)
	.await;
	send(
		&app,
		authorized(Request::get("/agent/proposal"), &a),
		"",
		StatusCode::UNAUTHORIZED,
	)
	.await;
	assert_eq!(pending(&app, &b).await, Value::Null);
}

#[tokio::test]
async fn a_grant_expires_even_when_recently_read() {
	let app = app().await;
	tokio::time::pause();
	let case = json!(examples()[0]);
	let token = pair(&app, &case).await;
	tokio::time::advance(Duration::from_secs(1799)).await;
	assert_eq!(
		tool(&app, Some(&token), READ, json!({})).await["case"],
		case
	);
	tokio::time::advance(Duration::from_secs(1)).await;
	send(
		&app,
		authorized(mcp(), &token),
		call(PROPOSE, json!({"case":case})).to_string(),
		StatusCode::UNAUTHORIZED,
	)
	.await;
	send(
		&app,
		authorized(Request::get("/agent/proposal"), &token),
		"",
		StatusCode::UNAUTHORIZED,
	)
	.await;
	send(
		&app,
		authorized(Request::delete("/agent/pair"), &token),
		"",
		StatusCode::UNAUTHORIZED,
	)
	.await;
}

#[tokio::test]
async fn missing_malformed_unknown_and_ambiguous_bearers_are_rejected() {
	let app = app().await;
	let case = json!(examples()[0]);
	let token = pair(&app, &case).await;
	for bearer in [None, Some("short"), Some("a".repeat(64).as_str())] {
		let auth = |request| {
			match bearer {
				Some(value) => authorized(request, value),
				None => request,
			}
		};
		for body in [call(READ, json!({})), call(PROPOSE, json!({"case":case}))] {
			let reply = send(
				&app,
				auth(mcp()),
				body.to_string(),
				StatusCode::UNAUTHORIZED,
			)
			.await;
			assert_eq!(reply["id"], "call");
			assert!(reply["error"].is_object());
		}
		send(
			&app,
			auth(Request::delete("/agent/pair")),
			"",
			StatusCode::UNAUTHORIZED,
		)
		.await;
		send(
			&app,
			auth(Request::get("/agent/proposal")),
			"",
			StatusCode::UNAUTHORIZED,
		)
		.await;
	}
	let duplicate = authorized(authorized(mcp(), &token), &token);
	send(
		&app,
		duplicate,
		call(READ, json!({})).to_string(),
		StatusCode::UNAUTHORIZED,
	)
	.await;
	assert_eq!(pending(&app, &token).await, Value::Null);
}

#[tokio::test]
async fn transport_rejects_cross_site_access_query_credentials_and_oversized_bodies() {
	let app = app().await;
	let case = json!(examples()[0]);
	let pair_body = json!({"case":case}).to_string();
	let pair_request = Request::post("/agent/pair")
		.header(header::HOST, "localhost:3000")
		.header(header::ORIGIN, "http://localhost:3000")
		.header("sec-fetch-site", "same-origin");
	let result = send(&app, pair_request, pair_body.clone(), StatusCode::OK).await;
	let token = result["token"].as_str().unwrap();
	for request in [
		Request::post("/agent/pair"),
		Request::get("/agent/proposal"),
		Request::delete("/agent/pair"),
		mcp(),
		Request::get("/mcp"),
	] {
		let request = authorized(request, token)
			.header(header::HOST, "remote.example")
			.header(header::ORIGIN, "https://remote.example");
		send(&app, request, pair_body.clone(), StatusCode::FORBIDDEN).await;
	}
	send(
		&app,
		mcp().header("sec-fetch-site", "cross-site"),
		"",
		StatusCode::FORBIDDEN,
	)
	.await;
	send(
		&app,
		mcp()
			.header(header::HOST, "localhost:3000")
			.header(header::ORIGIN, "http://localhost:4000"),
		"",
		StatusCode::FORBIDDEN,
	)
	.await;
	send(
		&app,
		Request::get("/agent/proposal?token=invalid"),
		"",
		StatusCode::BAD_REQUEST,
	)
	.await;
	send(
		&app,
		Request::post("/agent/pair"),
		" ".repeat(273 * 1024),
		StatusCode::PAYLOAD_TOO_LARGE,
	)
	.await;
	send(
		&app,
		mcp(),
		" ".repeat(273 * 1024),
		StatusCode::PAYLOAD_TOO_LARGE,
	)
	.await;
	assert_eq!(pending(&app, token).await, Value::Null);
}

#[tokio::test]
async fn a_full_cli_document_fits_inside_both_envelopes() {
	let app = app().await;
	// A single escaped control character occupies six wire bytes. This
	// reaches the compact JSON limit while respecting each note's byte limit.
	let mut case = examples().remove(0);
	let mut evidence = case.evidence.remove(0);
	evidence.note.clear();
	case.evidence = vec![evidence; 32];
	let remaining = CASE_JSON_LIMIT - serde_json::to_vec(&case).unwrap().len();
	for source in &mut case.evidence {
		source.note = "\u{1}".repeat(remaining / (32 * 6));
	}
	case.evidence[0]
		.note
		.push_str(&"x".repeat(remaining % (32 * 6)));
	assert_eq!(serde_json::to_vec(&case).unwrap().len(), CASE_JSON_LIMIT);
	let token = pair(&app, &json!(case)).await;
	let args = json!({"case":case});
	tool(&app, None, EVALUATE, args.clone()).await;
	tool(&app, Some(&token), PROPOSE, args).await;
	case.evidence[0].note.push('x');
	let args = json!({"case":case});
	send(
		&app,
		Request::post("/agent/pair"),
		args.to_string(),
		StatusCode::PAYLOAD_TOO_LARGE,
	)
	.await;
	send(
		&app,
		authorized(mcp(), &token),
		call(PROPOSE, args).to_string(),
		StatusCode::PAYLOAD_TOO_LARGE,
	)
	.await;
}

#[tokio::test]
async fn malformed_requests_and_unknown_tools_fail_without_echoing_inputs() {
	let app = app().await;
	let response = send(&app, mcp(), "{", StatusCode::BAD_REQUEST).await;
	assert_eq!(response["error"]["code"], -32700);
	for bad in [
		json!([]),
		json!({"method":"ping"}),
		json!({"jsonrpc":"2.0","id":null,"method":"ping"}),
	] {
		let response = send(&app, mcp(), bad.to_string(), StatusCode::BAD_REQUEST).await;
		assert_eq!(response["error"]["code"], -32600);
	}
	let response = send(
		&app,
		mcp(),
		json!({"jsonrpc":"2.0","id":90,"method":"unexpected"}).to_string(),
		StatusCode::OK,
	)
	.await;
	assert_eq!(response["error"]["code"], -32601);
	let response = send(
		&app,
		mcp(),
		call("private", json!({})).to_string(),
		StatusCode::OK,
	)
	.await;
	assert_eq!(response["error"]["code"], -32602);
	let response = send(
		&app,
		mcp(),
		call(EVALUATE, json!({"case":"do not echo"})).to_string(),
		StatusCode::BAD_REQUEST,
	)
	.await;
	assert_eq!(response["error"]["code"], -32602);
	assert!(!response.to_string().contains("do not echo"));
}

#[tokio::test]
async fn per_request_discovery_and_headers_agree_with_the_message_body() {
	let app = app().await;
	let meta = json!({"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}});
	let request = |method: &str| {
		Request::post("/mcp")
			.header("mcp-protocol-version", "2026-07-28")
			.header("mcp-method", method)
	};
	let body = json!({"jsonrpc":"2.0","method":"server/discover","params":{"_meta":meta},"id":4});
	let response = send(
		&app,
		request("server/discover"),
		body.to_string(),
		StatusCode::OK,
	)
	.await;
	assert_eq!(response["result"]["supportedVersions"][0], "2026-07-28");
	assert_eq!(response["result"]["resultType"], "complete");
	assert_eq!(response["result"]["cacheScope"], "private");
	assert_eq!(response["result"]["ttlMs"], 0);
	assert_eq!(
		response["result"]["_meta"]["io.modelcontextprotocol/serverInfo"]["name"],
		"plumb"
	);
	let mut body = call(EVALUATE, json!({"case":examples()[0]}));
	body["params"]["_meta"] = meta;
	let mismatch = request("tools/call").header("mcp-name", PROPOSE);
	let response = send(&app, mismatch, body.to_string(), StatusCode::BAD_REQUEST).await;
	assert_eq!(response["error"]["code"], -32020);
	let matching = request("tools/call").header("mcp-name", EVALUATE);
	let response = send(&app, matching, body.to_string(), StatusCode::OK).await;
	assert_eq!(response["result"]["isError"], false);
	let unsupported = Request::post("/mcp").header("mcp-protocol-version", "unknown");
	let response = send(&app, unsupported, body.to_string(), StatusCode::BAD_REQUEST).await;
	assert_eq!(response["error"]["code"], -32022);
}

fn from_peer(request: Builder, address: u8) -> Builder {
	request.extension(ConnectInfo(SocketAddr::from(([192, 0, 2, address], 4321))))
}

#[tokio::test]
async fn capacity_does_not_evict_an_unexpired_grant() {
	let app = app().await;
	let case = json!(examples()[0]);
	let token = pair(&app, &case).await;
	let body = json!({"case":case}).to_string();
	for i in 1..256 {
		let request = from_peer(Request::post("/agent/pair"), (i % 3 + 1) as u8);
		send(&app, request, body.clone(), StatusCode::OK).await;
	}
	send(
		&app,
		Request::post("/agent/pair"),
		body,
		StatusCode::SERVICE_UNAVAILABLE,
	)
	.await;
	assert_eq!(
		tool(&app, Some(&token), READ, json!({})).await["case"],
		case
	);
	send(
		&app,
		authorized(Request::delete("/agent/pair"), &token),
		"",
		StatusCode::NO_CONTENT,
	)
	.await;
	pair(&app, &case).await;
}

#[tokio::test]
async fn calls_and_pairing_share_the_address_limit() {
	let app = app().await;
	for _ in 0..120 {
		send(
			&app,
			from_peer(mcp(), 10),
			r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#,
			StatusCode::OK,
		)
		.await;
	}
	send(
		&app,
		from_peer(Request::post("/agent/pair"), 10),
		"",
		StatusCode::TOO_MANY_REQUESTS,
	)
	.await;
}
