//! `plumb mcp` serves the same operations to agents, with the same JSON.

use std::path::Path;

use plumb_core::model::Grade;
use plumb_core::model::Verdict;
use rmcp::ServiceExt;
use rmcp::model::CallToolRequestParams;
use rmcp::model::ReadResourceRequestParams;
use rmcp::transport::TokioChildProcess;
use serde_json::json;
use tokio::process::Command;

fn arguments(value: serde_json::Value) -> rmcp::model::JsonObject {
	let serde_json::Value::Object(map) = value else {
		panic!("tool arguments must be an object")
	};
	map
}

#[tokio::test]
async fn an_agent_can_test_its_own_theory() {
	let mut command = Command::new(env!("CARGO_BIN_EXE_plumb"));
	command
		.arg("--cases")
		.arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../cases"))
		.arg("mcp");
	let client = ().serve(TokioChildProcess::new(command).unwrap()).await.unwrap();

	let tools: Vec<String> = client
		.list_all_tools()
		.await
		.unwrap()
		.into_iter()
		.map(|t| t.name.to_string())
		.collect();
	for expected in [
		"list_cases",
		"open_case",
		"test_account",
		"compare_accounts",
		"blind_spots",
		"build_scene",
		"add_evidence",
		"render_reenactment",
	] {
		assert!(
			tools.iter().any(|t| t == expected),
			"missing tool {expected}: {tools:?}"
		);
	}

	// The same verdict the CLI prints.
	let result = client
		.call_tool(
			CallToolRequestParams::new("test_account").with_arguments(arguments(
				json!({ "caseId": "binnenrotte", "accountId": "viral" }),
			)),
		)
		.await
		.unwrap();
	let verdict: Verdict = serde_json::from_value(result.structured_content.unwrap()).unwrap();
	assert_eq!(verdict.grade, Grade::Breaks);

	// A theory the agent wrote: the suspect cycled from Beurs to Centraal.
	let theory = json!({
		"account": {
			"id": "cyclist",
			"caseId": "binnenrotte",
			"title": "The suspect cycled to Centraal",
			"accepts": ["blast", "beurs"],
			"hypotheses": [{
				"type": "presence",
				"subject": "suspect",
				"place": { "position": [4.469_313, 51.923_995], "uncertaintyM": 10 },
				"time": { "at": 1_773_493_740_000_i64, "uncertaintyS": 5 },
				"arrival": "bicycle"
			}]
		}
	});
	let result = client
		.call_tool(CallToolRequestParams::new("test_account").with_arguments(arguments(theory)))
		.await
		.unwrap();
	let verdict: Verdict = serde_json::from_value(result.structured_content.unwrap()).unwrap();
	assert_eq!(verdict.account_id, "cyclist");
	// 1.4 km in 3½ minutes needs 6.9 m/s: possible on a bike, but near the urban limit.
	assert_eq!(verdict.grade, Grade::Strained, "{}", verdict.headline);

	// Bad input comes back as a readable tool error, not a protocol failure.
	let result = client
		.call_tool(
			CallToolRequestParams::new("test_account")
				.with_arguments(arguments(json!({ "caseId": "binnenrotte" }))),
		)
		.await
		.unwrap();
	assert_eq!(result.is_error, Some(true));

	let resource = client
		.read_resource(ReadResourceRequestParams::new("plumb://cases/bobcat"))
		.await
		.unwrap();
	assert_eq!(resource.contents.len(), 1);

	client.cancel().await.unwrap();
}
