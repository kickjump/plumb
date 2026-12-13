//! Protocol-level MCP tests spawning the `plumb mcp` binary over stdio and talking to it
//! through the official `rmcp` client SDK.

use std::path::PathBuf;
use std::process::Command as StdCommand;
use std::time::Duration;

use plumb_cli::mcp::RESOURCE_BUNDLED_CASES_URI;
use plumb_cli::mcp::RESOURCE_CASE_SCHEMA_URI;
use plumb_cli::mcp::RESOURCE_INSTRUMENTS_URI;
use plumb_cli::prompt::INVESTIGATE_ARG_SUBJECT;
use plumb_cli::prompt::INVESTIGATE_PROMPT_NAME;
use plumb_engine::Verdict;
use plumb_engine::catalogue;
use plumb_engine::describe;
use plumb_shared::case::CaseDocument;
use plumb_shared::case::ClaimCheck;
use plumb_shared::investigation;
use plumb_shared::investigation::Investigation;
use plumb_shared::records::CaseDetail;
use plumb_shared::records::CaseSummary;
use plumb_shared::records::Page;
use plumb_shared::records::VerdictCounts;
use rmcp::ClientLifecycleMode;
use rmcp::ClientServiceExt as _;
use rmcp::RoleClient;
use rmcp::ServiceExt;
use rmcp::model::CallToolRequest;
use rmcp::model::CallToolRequestParams;
use rmcp::model::ContentBlock;
use rmcp::model::GetPromptRequestParams;
use rmcp::model::ProtocolVersion;
use rmcp::model::ReadResourceRequestParams;
use rmcp::model::ResourceContents;
use rmcp::model::ServerResult;
use rmcp::service::PeerRequestOptions;
use rmcp::service::RunningService;
use rmcp::transport::TokioChildProcess;
use serde_json::json;
use tokio::io::AsyncBufReadExt as _;
use tokio::io::AsyncReadExt as _;
use tokio::io::AsyncWriteExt as _;
use tokio::io::BufReader;
use tokio::net::TcpListener;
use tokio::process::Command as TokioCommand;

fn fixture_path() -> PathBuf {
	PathBuf::from(env!("CARGO_MANIFEST_DIR"))
		.join("../../plumb_shared/tests/fixtures/harbour-sound.json")
}

fn json_object(value: &serde_json::Value) -> rmcp::model::JsonObject {
	value.as_object().cloned().expect("expected JSON object")
}

fn spawn_plumb_mcp(server_url: Option<&str>, token: Option<&str>) -> TokioCommand {
	let mut cmd = TokioCommand::new(env!("CARGO_BIN_EXE_plumb"));
	cmd.env_remove("PLUMB_SERVER_URL");
	cmd.env_remove("PLUMB_SERVER_TOKEN");
	if let Some(url) = server_url {
		cmd.args(["--server", url]);
	}
	if let Some(secret) = token {
		cmd.env("PLUMB_SERVER_TOKEN", secret);
	}
	cmd.arg("mcp");
	cmd
}

async fn assert_eval_and_validation_tools(client: &RunningService<RoleClient, ()>) {
	let inputs = describe(plumb_engine::InstrumentId::SoundArrival)
		.inputs
		.into_iter()
		.map(|input| (input.key.clone(), json!(input.default_value())))
		.collect::<rmcp::model::JsonObject>();
	let eval_res = client
		.call_tool(
			CallToolRequestParams::new("evaluate_instrument").with_arguments(json_object(&json!(
				{
					"instrument": "sound.arrival",
				"inputs": inputs,
				}
			))),
		)
		.await
		.unwrap();
	assert_eq!(eval_res.is_error, Some(false));
	assert_ne!(eval_res.content.len(), 0);
	let structured = eval_res
		.structured_content
		.clone()
		.expect("structuredContent on evaluate_instrument");
	let finding: plumb_cli::ops::EvaluateOutput =
		serde_json::from_value(structured.clone()).unwrap();
	assert_eq!(finding.finding.verdict, Verdict::Holds);
	assert!(!finding.example);
	assert_eq!(finding.finding.defaulted, [] as [String; 0]);

	let cli_out = StdCommand::new(env!("CARGO_BIN_EXE_plumb"))
		.args([
			"check",
			"evaluate",
			"sound.arrival",
			"--inputs-json",
			&serde_json::to_string(&inputs).unwrap(),
			"--json",
		])
		.output()
		.unwrap();
	assert!(cli_out.status.success());
	let cli_json: serde_json::Value = serde_json::from_slice(&cli_out.stdout).unwrap();
	assert_eq!(structured, cli_json);

	let fixture = std::fs::read_to_string(fixture_path()).unwrap();
	let valid_res = client
		.call_tool(
			CallToolRequestParams::new("validate_case")
				.with_arguments(json_object(&json!({ "json": fixture }))),
		)
		.await
		.unwrap();
	assert_eq!(valid_res.is_error, Some(false));
	assert_eq!(
		valid_res.structured_content.as_ref().unwrap()["valid"],
		json!(true)
	);

	let bad_doc = std::fs::read_to_string(fixture_path())
		.unwrap()
		.replace("https://example.test/field-notes", "file:///local.html");
	let invalid_res = client
		.call_tool(
			CallToolRequestParams::new("validate_case")
				.with_arguments(json_object(&json!({ "json": bad_doc }))),
		)
		.await
		.unwrap();
	assert_eq!(invalid_res.is_error, Some(false));
	let invalid_struct = invalid_res.structured_content.as_ref().unwrap();
	assert_eq!(invalid_struct["valid"], json!(false));
	assert_eq!(invalid_struct["error"]["field"], json!("sources[0].url"));

	let rob_res = client
		.call_tool(
			CallToolRequestParams::new("estimate_robustness").with_arguments(json_object(&json!(
				{
					"instrument": "sound.arrival",
					"inputs": inputs,
					"ranges": { "air_temperature": { "low": 280, "likely": 285, "high": 290 } },
					"samples": 40,
					"seed": 11
				}
			))),
		)
		.await
		.unwrap();
	assert_eq!(rob_res.is_error, Some(false));
	let rob_struct = rob_res.structured_content.as_ref().unwrap();
	assert!(
		rob_struct["meaning"]
			.as_str()
			.unwrap()
			.contains("not the probability that the event happened")
	);
}

async fn assert_bad_tool_inputs(client: &RunningService<RoleClient, ()>) {
	let out_of_range = client
		.call_tool(
			CallToolRequestParams::new("evaluate_instrument").with_arguments(json_object(&json!(
				{
					"instrument": "sound.arrival",
				"example": true,
					"inputs": { "distance": -10.0 }
				}
			))),
		)
		.await
		.unwrap();
	assert_eq!(out_of_range.is_error, Some(true));

	let unknown_inst = client
		.call_tool(
			CallToolRequestParams::new("evaluate_instrument").with_arguments(json_object(&json!(
				{
					"instrument": "sound.impossible",
					"inputs": {}
				}
			))),
		)
		.await
		.unwrap();
	assert_eq!(unknown_inst.is_error, Some(true));

	let missing_source = client
		.call_tool(
			CallToolRequestParams::new("validate_case").with_arguments(json_object(&json!({}))),
		)
		.await
		.unwrap();
	assert_eq!(missing_source.is_error, Some(true));
	assert_strict_tool_inputs(client).await;

	let example = client
		.call_tool(
			CallToolRequestParams::new("evaluate_instrument").with_arguments(json_object(
				&json!({"instrument": "sound.arrival", "example": true}),
			)),
		)
		.await
		.unwrap();
	assert_eq!(example.is_error, Some(false));
	assert!(
		example.content[0]
			.as_text()
			.unwrap()
			.text
			.starts_with("Instrument example only.")
	);
}

async fn assert_strict_tool_inputs(client: &RunningService<RoleClient, ()>) {
	let mut invalid = investigation::examples().remove(0);
	invalid.scenarios.clear();
	let mut oversized = invalid.clone();
	oversized.question = "x".repeat(plumb_shared::case::CASE_JSON_LIMIT);
	for (tool, args, expected) in [
		(
			"investigation_examples",
			json!({ "path": "example.json" }),
			"unknown field `path`",
		),
		(
			"evaluate_investigation",
			json!({ "case": { "observed": "later" } }),
			"case.observed",
		),
		(
			"evaluate_investigation",
			json!({ "case": invalid }),
			"scenarios",
		),
		(
			"evaluate_investigation",
			json!({ "case": oversized }),
			"case: investigation JSON exceeds 256 KiB",
		),
		(
			"evaluate_instrument",
			json!({ "instrument": "sound.arrival", "input": {} }),
			"unknown field `input`",
		),
		(
			"evaluate_instrument",
			json!({ "instrument": "sound.arrival" }),
			"missing SI inputs",
		),
		(
			"find_break_point",
			json!({ "instrument": "sound.arrival", "key": "delay", "plausible": { "low": "low", "likely": 8.7, "high": 9.0 } }),
			"plausible.low",
		),
		(
			"estimate_robustness",
			json!({ "instrument": "sound.arrival", "samples": 2001, "example": true }),
			"samples: expected 1 to 2000",
		),
		(
			"estimate_robustness",
			json!({ "instrument": "sound.arrival", "upstream": { "instrument": "sound.arrival", "input": {} } }),
			"unknown field `input`",
		),
		(
			"create_case_skeleton",
			json!({ "title": "Two lines\nof title" }),
			"title: expected a single line",
		),
		(
			"validate_case",
			json!({ "path": fixture_path() }),
			"unknown field `path`",
		),
		(
			"evaluate_case",
			json!({ "path": fixture_path() }),
			"unknown field `path`",
		),
		(
			"validate_case",
			json!({ "json": " ".repeat(256 * 1024 + 1) }),
			"json: case JSON exceeds 256 KiB",
		),
	] {
		let result = client
			.call_tool(CallToolRequestParams::new(tool).with_arguments(json_object(&args)))
			.await
			.unwrap();
		assert_eq!(result.is_error, Some(true), "{tool}: {result:?}");
		assert!(result.structured_content.is_none());
		assert!(
			result.content[0].as_text().unwrap().text.contains(expected),
			"{tool}: {result:?}"
		);
	}
}

async fn assert_resources_and_prompt(client: &RunningService<RoleClient, ()>) {
	let resources = client.list_resources(None).await.unwrap();
	let uris: Vec<&str> = resources.resources.iter().map(|r| r.uri.as_str()).collect();
	assert!(uris.contains(&RESOURCE_INSTRUMENTS_URI));
	assert!(uris.contains(&RESOURCE_CASE_SCHEMA_URI));
	assert!(uris.contains(&RESOURCE_BUNDLED_CASES_URI));

	let inst_res = client
		.read_resource(ReadResourceRequestParams::new(RESOURCE_INSTRUMENTS_URI))
		.await
		.unwrap();
	assert_eq!(inst_res.contents.len(), 1);
	let ResourceContents::TextResourceContents { text, .. } = &inst_res.contents[0] else {
		panic!("expected text resource contents");
	};
	let specs: Vec<plumb_engine::InstrumentSpec> = serde_json::from_str(text).unwrap();
	assert_eq!(specs.len(), catalogue().len());

	let schema_res = client
		.read_resource(ReadResourceRequestParams::new(RESOURCE_CASE_SCHEMA_URI))
		.await
		.unwrap();
	assert_eq!(schema_res.contents.len(), 1);

	let missing_res = client
		.read_resource(ReadResourceRequestParams::new("plumb://cases/no-such-case"))
		.await;
	assert!(missing_res.is_err());

	let prompts = client.list_prompts(None).await.unwrap();
	assert!(
		prompts
			.prompts
			.iter()
			.any(|p| p.name == INVESTIGATE_PROMPT_NAME)
	);

	let prompt_res = client
		.get_prompt(
			GetPromptRequestParams::new(INVESTIGATE_PROMPT_NAME).with_arguments(json_object(
				&json!({
					INVESTIGATE_ARG_SUBJECT: "Did the ferry signal cross 3 km of harbour water in 8.7 seconds?"
				}),
			)),
		)
		.await
		.unwrap();
	assert_eq!(prompt_res.messages.len(), 1);
	let ContentBlock::Text(prompt_text) = &prompt_res.messages[0].content else {
		panic!("expected text prompt message");
	};
	assert!(prompt_text.text.contains("8.7 seconds"));
	assert!(prompt_text.text.contains("validate_case"));
	for rule in [
		"Quote a source only from the page itself",
		"[Read directly]",
		"NOT OPENED",
		"SECOND-HAND",
		"X reports that Y said",
		"as your reasoning",
		"Keep motive and who benefited out of the matrix",
		"what would change your mind",
		"two claim shapes",
		"as evidence questions",
	] {
		assert!(prompt_text.text.contains(rule), "{rule}");
	}

	let bad_prompt = client
		.get_prompt(GetPromptRequestParams::new(INVESTIGATE_PROMPT_NAME))
		.await;
	assert!(bad_prompt.is_err());
}

#[tokio::test]
async fn mcp_protocol_offline_tools_resources_prompt_and_bad_inputs() {
	let transport = TokioChildProcess::new(spawn_plumb_mcp(None, None)).unwrap();
	let client = ().serve(transport).await.unwrap();

	let peer = client.peer_info().expect("peer info after handshake");
	assert_eq!(
		peer.server_info.as_ref().map(|info| info.name.as_str()),
		Some("plumb")
	);
	assert!(peer.capabilities.tools.is_some());
	assert!(peer.capabilities.resources.is_some());
	assert!(peer.capabilities.prompts.is_some());

	let tools = client.list_tools(None).await.unwrap();
	let tool_names: Vec<&str> = tools.tools.iter().map(|t| t.name.as_ref()).collect();
	for expected in [
		"list_instruments",
		"describe_instrument",
		"evaluate_instrument",
		"find_break_point",
		"estimate_robustness",
		"validate_case",
		"evaluate_case",
		"investigation_examples",
		"evaluate_investigation",
		"list_bundled_cases",
		"get_case_schema",
		"create_case_skeleton",
	] {
		assert!(
			tool_names.contains(&expected),
			"missing tool {expected} in {tool_names:?}"
		);
	}
	assert!(!tool_names.contains(&"server_list_public_cases"));
	assert!(!tool_names.contains(&"server_get_case"));
	let tool = |name| tools.tools.iter().find(|tool| tool.name == name).unwrap();
	assert_eq!(
		tool("validate_case").input_schema["required"],
		json!(["json"])
	);
	assert_eq!(
		tool("evaluate_instrument").input_schema["additionalProperties"],
		false
	);
	let samples = &tool("estimate_robustness").input_schema["properties"]["samples"];
	assert_eq!(samples["minimum"], 1);
	assert_eq!(samples["maximum"], 2000);

	assert_eval_and_validation_tools(&client).await;
	assert_bad_tool_inputs(&client).await;
	assert_resources_and_prompt(&client).await;

	client.cancel().await.unwrap();
}

#[tokio::test]
async fn offline_investigation_examples_round_trip_to_shared_reports() {
	let transport = TokioChildProcess::new(spawn_plumb_mcp(None, None)).unwrap();
	let client = ().serve(transport).await.unwrap();
	let tools = client.list_tools(None).await.unwrap();
	let tool = |name| tools.tools.iter().find(|tool| tool.name == name).unwrap();
	let examples = tool("investigation_examples");
	assert_eq!(examples.input_schema["additionalProperties"], false);
	assert_eq!(
		examples.output_schema.as_ref().unwrap()["properties"]["examples"]["type"],
		"array"
	);
	let evaluate = tool("evaluate_investigation");
	assert_eq!(evaluate.input_schema["required"], json!(["case"]));
	assert_eq!(evaluate.input_schema["additionalProperties"], false);
	assert_eq!(
		evaluate.output_schema.as_ref().unwrap()["properties"]["findings"]["type"],
		"array"
	);

	let listed = client
		.call_tool(
			CallToolRequestParams::new("investigation_examples")
				.with_arguments(json_object(&json!({}))),
		)
		.await
		.unwrap();
	assert_eq!(listed.is_error, Some(false));
	let documents = listed.structured_content.unwrap();
	assert_eq!(documents, json!({ "examples": investigation::examples() }));
	let cases: Vec<Investigation> = serde_json::from_value(documents["examples"].clone()).unwrap();
	assert_ne!(cases.len(), 0);
	for case in cases {
		let result = client
			.call_tool(
				CallToolRequestParams::new("evaluate_investigation")
					.with_arguments(json_object(&json!({ "case": case }))),
			)
			.await
			.unwrap();
		assert_eq!(result.is_error, Some(false));
		let expected = investigation::evaluate(&case).unwrap();
		assert_eq!(result.structured_content.unwrap(), json!(expected));
	}
	client.cancel().await.unwrap();
}

fn rpc_payloads() -> (Page<CaseSummary>, CaseDetail) {
	let raw = std::fs::read_to_string(fixture_path()).unwrap();
	let document = CaseDocument::from_json(&raw).unwrap();
	let page = Page {
		items: vec![CaseSummary {
			slug: document.slug.clone(),
			title: document.title.clone(),
			summary: document.summary.clone(),
			place: document.place.clone(),
			time: document.time,
			illustrative: document.illustrative,
			public: true,
			verdicts: VerdictCounts {
				holds: 1,
				strained: 0,
				breaks: 0,
				cant_tell: 1,
			},
		}],
		next_offset: None,
	};
	let findings = document
		.claims
		.iter()
		.filter_map(|claim| {
			let ClaimCheck::Physics(check) = &claim.check else {
				return None;
			};
			Some((claim.id.clone(), check.finding().unwrap()))
		})
		.collect();
	let detail = CaseDetail {
		document,
		public: false,
		findings,
	};
	(page, detail)
}

#[tokio::test]
async fn mcp_exposes_server_tools_only_when_server_configured() {
	let (page, detail) = rpc_payloads();
	let page_json = serde_json::to_string(&page).unwrap();
	let detail_json = serde_json::to_string(&detail).unwrap();

	let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
	let addr = listener.local_addr().unwrap();
	let mock_task = tokio::spawn(async move {
		for (route, body) in [("list_public_cases", page_json), ("get_case", detail_json)] {
			let (mut stream, _) = listener.accept().await.unwrap();
			let headers = read_headers(&mut stream).await;
			assert!(headers.starts_with(&format!("POST /rpc/{route} ")));
			assert!(headers.contains("Bearer tok-1"));
			let response = format!(
				"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
				body.len()
			);
			stream.write_all(response.as_bytes()).await.unwrap();
		}
	});

	let url = format!("http://{addr}");
	let transport = TokioChildProcess::new(spawn_plumb_mcp(Some(&url), Some("tok-1"))).unwrap();
	let client = ().serve(transport).await.unwrap();

	let tools = client.list_tools(None).await.unwrap();
	let names: Vec<&str> = tools.tools.iter().map(|t| t.name.as_ref()).collect();
	assert!(names.contains(&"server_list_public_cases"));
	assert!(names.contains(&"server_get_case"));

	let listed = client
		.call_tool(
			CallToolRequestParams::new("server_list_public_cases")
				.with_arguments(json_object(&json!({ "limit": 5 }))),
		)
		.await
		.unwrap();
	assert_eq!(listed.is_error, Some(false));
	assert!(
		listed.content[0]
			.as_text()
			.unwrap()
			.text
			.contains("(illustrative)")
	);
	let returned: Page<CaseSummary> =
		serde_json::from_value(listed.structured_content.unwrap()).unwrap();
	assert_eq!(returned, page);

	let received = client
		.call_tool(
			CallToolRequestParams::new("server_get_case")
				.with_arguments(json_object(&json!({"slug": "harbour-sound"}))),
		)
		.await
		.unwrap();
	assert_eq!(received.is_error, Some(false));
	let text = &received.content[0].as_text().unwrap().text;
	assert!(text.contains("illustrative sample values"));
	assert!(text.contains("Visibility: private"));
	assert!(text.contains("Inputs used (SI):"));
	assert!(text.contains("Assumptions:"));
	let returned: CaseDetail =
		serde_json::from_value(received.structured_content.unwrap()).unwrap();
	assert_eq!(returned, detail);

	client.cancel().await.unwrap();
	mock_task.await.unwrap();
}

async fn read_headers(stream: &mut tokio::net::TcpStream) -> String {
	let mut reader = BufReader::new(stream);
	let mut headers = String::new();
	loop {
		let start = headers.len();
		let read = reader.read_line(&mut headers).await.unwrap();
		if read == 0 || &headers[start..] == "\r\n" {
			return headers;
		}
	}
}

#[tokio::test]
async fn cancelling_a_server_tool_drops_the_http_request() {
	let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
	let url = format!("http://{}", listener.local_addr().unwrap());
	let (connected, connected_rx) = tokio::sync::oneshot::channel();
	let mock = tokio::spawn(async move {
		let (mut stream, _) = listener.accept().await.unwrap();
		assert!(
			read_headers(&mut stream)
				.await
				.starts_with("POST /rpc/get_case ")
		);
		connected.send(()).unwrap();
		let mut remaining_request = Vec::new();
		stream.read_to_end(&mut remaining_request).await.unwrap();
	});
	let transport = TokioChildProcess::new(spawn_plumb_mcp(Some(&url), None)).unwrap();
	let client = ().serve(transport).await.unwrap();
	let request = CallToolRequest::new(
		CallToolRequestParams::new("server_get_case")
			.with_arguments(json_object(&json!({"slug": "case-one"}))),
	);
	let handle = client
		.peer()
		.send_request_with_option(request.into(), PeerRequestOptions::no_options())
		.await
		.unwrap();
	tokio::time::timeout(Duration::from_secs(4), connected_rx)
		.await
		.unwrap()
		.unwrap();
	handle
		.cancel(Some("cancelled by test client".into()))
		.await
		.unwrap();
	tokio::time::timeout(Duration::from_secs(4), mock)
		.await
		.unwrap()
		.unwrap();
	client.cancel().await.unwrap();
}

#[tokio::test]
async fn server_tools_share_a_two_request_limit() {
	let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
	let url = format!("http://{}", listener.local_addr().unwrap());
	let transport = TokioChildProcess::new(spawn_plumb_mcp(Some(&url), None)).unwrap();
	let client = ().serve(transport).await.unwrap();

	let calls = tokio::time::timeout(Duration::from_secs(4), async {
		let mut calls = Vec::new();
		for (tool, args) in [
			("server_list_public_cases", json!({})),
			("server_get_case", json!({"slug": "case-one"})),
		] {
			let request = CallToolRequest::new(
				CallToolRequestParams::new(tool).with_arguments(json_object(&args)),
			);
			let request = client
				.peer()
				.send_request_with_option(request.into(), PeerRequestOptions::no_options())
				.await
				.unwrap();
			let (mut connection, _) = listener.accept().await.unwrap();
			read_headers(&mut connection).await;
			calls.push((request, connection));
		}
		calls
	})
	.await
	.unwrap();
	let result = tokio::time::timeout(
		Duration::from_secs(4),
		client.call_tool(CallToolRequestParams::new("server_list_public_cases")),
	)
	.await
	.unwrap()
	.unwrap();
	assert_eq!(result.is_error, Some(true));
	assert!(
		result.content[0]
			.as_text()
			.unwrap()
			.text
			.contains("two requests already running")
	);

	for (request, _connection) in calls {
		request.cancel(None).await.unwrap();
	}
	client.cancel().await.unwrap();
}

#[tokio::test]
async fn mcp_supports_initialize_handshake_for_2025_11_25_clients() {
	let transport = TokioChildProcess::new(spawn_plumb_mcp(None, None)).unwrap();
	let client = ().serve_with_lifecycle(transport, ClientLifecycleMode::Initialize).await.unwrap();

	let peer = client.peer_info().expect("peer info after initialize");
	assert_eq!(peer.protocol_version, ProtocolVersion::V_2025_11_25);
	assert_eq!(
		peer.server_info.as_ref().map(|info| info.name.as_str()),
		Some("plumb")
	);

	let tools = client.list_tools(None).await.unwrap();
	assert_eq!(tools.tools.len(), 12);

	client.cancel().await.unwrap();
}

#[cfg(unix)]
struct Process {
	pid: u32,
	parent: u32,
	running: bool,
	used_cpu: bool,
}

#[cfg(unix)]
fn processes() -> Vec<Process> {
	let output = StdCommand::new("ps")
		.args(["-Ao", "pid=,ppid=,stat=,time="])
		.output()
		.unwrap();
	assert!(output.status.success());
	String::from_utf8(output.stdout)
		.unwrap()
		.lines()
		.map(|line| {
			let mut fields = line.split_whitespace();
			Process {
				pid: fields.next().unwrap().parse().unwrap(),
				parent: fields.next().unwrap().parse().unwrap(),
				running: !fields.next().unwrap().contains('Z'),
				used_cpu: fields
					.next()
					.unwrap()
					.bytes()
					.any(|byte| matches!(byte, b'1'..=b'9')),
			}
		})
		.collect()
}

fn slow_robustness_request() -> CallToolRequest {
	CallToolRequest::new(
		CallToolRequestParams::new("estimate_robustness").with_arguments(json_object(
			&json!({ "instrument": "launch.ascent", "example": true, "samples": 2000 }),
		)),
	)
}

#[tokio::test]
async fn fixed_input_robustness_reports_no_percentage() {
	let transport = TokioChildProcess::new(spawn_plumb_mcp(None, None)).unwrap();
	let client = ().serve(transport).await.unwrap();
	let inputs: rmcp::model::JsonObject = describe(plumb_engine::InstrumentId::SoundArrival)
		.inputs
		.into_iter()
		.map(|input| (input.key.clone(), json!(input.default_value())))
		.collect();
	for ranges in [
		json!({}),
		json!({"delay": {"low": 8.7, "likely": 8.7, "high": 8.7}}),
	] {
		let result = client
			.call_tool(
				CallToolRequestParams::new("estimate_robustness").with_arguments(json_object(
					&json!({
						"instrument": "sound.arrival", "inputs": inputs, "ranges": ranges, "samples": 10,
					}),
				)),
			)
			.await
			.unwrap();
		assert_eq!(result.is_error, Some(false));
		let text = &result.content[0].as_text().unwrap().text;
		assert!(!text.contains("Share holding"), "{text}");
		assert!(text.contains("No inputs varied"), "{text}");
		assert!(text.contains("says nothing about robustness"), "{text}");

		let value = result.structured_content.unwrap();
		assert_eq!(value["share_of_samples_holding"], serde_json::Value::Null);
		assert_eq!(
			value["share_of_samples_holding_comfortably"],
			serde_json::Value::Null
		);
		assert_eq!(value["samples"], 0);
		let summary = value["summary"].as_str().unwrap();
		assert!(!summary.contains('%'), "{summary}");
		assert!(summary.contains("No inputs varied"));
	}
	client.cancel().await.unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn mcp_workers_exit_when_the_server_is_killed() {
	let mut server = spawn_plumb_mcp(None, None)
		.stdin(std::process::Stdio::piped())
		.stdout(std::process::Stdio::piped())
		.kill_on_drop(true)
		.spawn()
		.unwrap();
	let parent = server.id().unwrap();
	let client =
		().serve((server.stdout.take().unwrap(), server.stdin.take().unwrap()))
			.await
			.unwrap();
	let _job = client
		.peer()
		.send_request_with_option(
			slow_robustness_request().into(),
			PeerRequestOptions::no_options(),
		)
		.await
		.unwrap();

	// Wait for CPU use so the old worker has consumed the job before the server dies.
	let worker = tokio::time::timeout(Duration::from_secs(8), async {
		loop {
			if let Some(worker) = processes()
				.into_iter()
				.find(|process| process.parent == parent && process.running && process.used_cpu)
			{
				break worker.pid;
			}
			tokio::time::sleep(Duration::from_millis(40)).await;
		}
	})
	.await
	.expect("worker should be running the job");

	server.kill().await.unwrap();
	let exited = tokio::time::timeout(Duration::from_secs(3), async {
		while processes()
			.into_iter()
			.any(|process| process.pid == worker && process.running)
		{
			tokio::time::sleep(Duration::from_millis(40)).await;
		}
	})
	.await;
	if exited.is_err() {
		// Regressions must not leave this test's worker consuming CPU.
		let _ = StdCommand::new("kill")
			.args(["-KILL", &worker.to_string()])
			.status();
	}
	client.cancel().await.unwrap();
	exited.expect("engine worker should exit when its server is killed");
}

#[tokio::test]
async fn worker_enforces_its_deadline_with_its_input_still_open() {
	let mut worker = TokioCommand::new(env!("CARGO_BIN_EXE_plumb"))
		.arg("engine-worker")
		.env_clear()
		.stdin(std::process::Stdio::piped())
		.stdout(std::process::Stdio::null())
		.kill_on_drop(true)
		.spawn()
		.unwrap();
	let mut input = worker.stdin.take().unwrap();
	let job = json!({"Robustness":{"instrument":"launch.ascent", "example":true, "samples":2000}});
	input
		.write_all(format!("plumb-engine/1 {}\n{job}\n", env!("CARGO_PKG_VERSION")).as_bytes())
		.await
		.unwrap();
	let status = tokio::time::timeout(Duration::from_secs(19), worker.wait())
		.await
		.expect("worker should enforce its own deadline")
		.unwrap();
	assert_eq!(status.code(), Some(124));
}

#[tokio::test]
async fn mcp_keeps_serving_while_engine_jobs_are_busy_and_releases_cancelled_jobs() {
	let transport = TokioChildProcess::new(spawn_plumb_mcp(None, None)).unwrap();
	#[cfg(unix)]
	let parent = transport.id().unwrap();
	let client = ().serve(transport).await.unwrap();
	let first = client
		.peer()
		.send_request_with_option(
			slow_robustness_request().into(),
			PeerRequestOptions::no_options(),
		)
		.await
		.unwrap();
	let second = client
		.peer()
		.send_request_with_option(
			slow_robustness_request().into(),
			PeerRequestOptions::no_options(),
		)
		.await
		.unwrap();

	let call_quickly = |name: &'static str, args| {
		tokio::time::timeout(
			Duration::from_secs(4),
			client.call_tool(CallToolRequestParams::new(name).with_arguments(args)),
		)
	};
	let listing = call_quickly("list_instruments", rmcp::model::JsonObject::new())
		.await
		.unwrap()
		.unwrap();
	assert_eq!(listing.is_error, Some(false));
	let evaluation = || json_object(&json!({ "instrument": "sound.arrival", "example": true }));
	let busy = call_quickly("evaluate_instrument", evaluation())
		.await
		.unwrap()
		.unwrap();
	assert_eq!(busy.is_error, Some(true));
	assert!(
		busy.content[0]
			.as_text()
			.unwrap()
			.text
			.contains("engine busy")
	);
	assert!(busy.structured_content.is_none());

	first
		.cancel(Some("cancelled by test client".into()))
		.await
		.unwrap();
	let resumed = tokio::time::timeout(Duration::from_secs(4), async {
		loop {
			let result = call_quickly("evaluate_instrument", evaluation())
				.await
				.unwrap()
				.unwrap();
			if result.is_error == Some(false) {
				break result;
			}
			assert!(
				result.content[0]
					.as_text()
					.unwrap()
					.text
					.contains("engine busy")
			);
			tokio::time::sleep(Duration::from_millis(25)).await;
		}
	})
	.await
	.unwrap();
	assert_eq!(resumed.structured_content.unwrap()["verdict"], "holds");
	#[cfg(unix)]
	assert_eq!(live_workers(parent), 1);

	let response = tokio::time::timeout(Duration::from_secs(18), second.await_response())
		.await
		.unwrap()
		.unwrap();
	let ServerResult::CallToolResult(timed_out) = response else {
		panic!("expected an engine timeout: {response:?}");
	};
	assert_eq!(timed_out.is_error, Some(true));
	assert!(timed_out.structured_content.is_none());
	assert!(
		timed_out.content[0]
			.as_text()
			.unwrap()
			.text
			.contains("timed out (15-second limit)")
	);
	#[cfg(unix)]
	assert_eq!(live_workers(parent), 0);
	client.cancel().await.unwrap();
}

#[cfg(unix)]
fn live_workers(parent: u32) -> usize {
	processes()
		.iter()
		.filter(|process| process.parent == parent && process.running)
		.count()
}
