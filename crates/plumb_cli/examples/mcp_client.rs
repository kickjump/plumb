//! Example MCP client session against `plumb mcp` using the official `rmcp` SDK client.
//!
//! Run with:
//! `cargo run --locked -p plumb_cli --example mcp_client -- <path-to-plumb-bin> <path-to-case.json>`

use std::path::PathBuf;

use rmcp::ClientLifecycleMode;
use rmcp::ClientServiceExt as _;
use rmcp::model::CallToolRequestParams;
use rmcp::model::ContentBlock;
use rmcp::model::GetPromptRequestParams;
use rmcp::transport::TokioChildProcess;
use serde_json::json;
use tokio::process::Command;

fn json_object(value: &serde_json::Value) -> rmcp::model::JsonObject {
	value.as_object().cloned().unwrap_or_default()
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
	let mut args = std::env::args().skip(1);
	let bin = args
		.next()
		.ok_or("usage: mcp_client <path-to-plumb-bin> <path-to-case.json>")?;
	let fixture = args
		.next()
		.map(PathBuf::from)
		.ok_or("usage: mcp_client <path-to-plumb-bin> <path-to-case.json>")?;

	let mut cmd = Command::new(&bin);
	cmd.env_remove("PLUMB_SERVER_URL");
	cmd.env_remove("PLUMB_SERVER_TOKEN");
	cmd.arg("mcp");

	let transport = TokioChildProcess::new(cmd)?;
	let client = ().serve_with_lifecycle(transport, ClientLifecycleMode::Initialize).await?;

	println!("=== 1. initialize ===");
	if let Some(peer) = client.peer_info() {
		println!("protocolVersion: {}", peer.protocol_version);
		if let Some(info) = &peer.server_info {
			println!("serverInfo: {} {}", info.name, info.version);
		}
		println!(
			"capabilities: tools={} resources={} prompts={}",
			peer.capabilities.tools.is_some(),
			peer.capabilities.resources.is_some(),
			peer.capabilities.prompts.is_some(),
		);
	}

	println!("\n=== 2. tools/list ===");
	let tools = client.list_tools(None).await?;
	for tool in &tools.tools {
		println!(
			"- {}: {}",
			tool.name,
			tool.description.as_deref().unwrap_or("")
		);
	}

	println!("\n=== 3. tools/call evaluate_instrument ===");
	let eval = client
		.call_tool(
			CallToolRequestParams::new("evaluate_instrument").with_arguments(json_object(&json!({
				"instrument": "sound.arrival",
				"inputs": {
					"distance": 3000.0,
					"delay": 8.7,
					"air_temperature": 288.15
				}
			}))),
		)
		.await?;
	if let Some(ContentBlock::Text(block)) = eval.content.first() {
		println!("{}", block.text);
	}

	println!("\n=== 4. tools/call validate_case ===");
	let validated = client
		.call_tool(
			CallToolRequestParams::new("validate_case").with_arguments(json_object(&json!({
				"path": fixture.to_string_lossy()
			}))),
		)
		.await?;
	if let Some(ContentBlock::Text(block)) = validated.content.first() {
		println!("{}", block.text);
	}
	if let Some(structured) = &validated.structured_content {
		println!("structuredContent: {}", serde_json::to_string(structured)?);
	}

	println!("\n=== 5. prompts/get investigate ===");
	let prompt = client
		.get_prompt(
			GetPromptRequestParams::new("investigate").with_arguments(json_object(&json!({
				"subject": "Could the ferry signal cross 3 km of harbour water in 8.7 seconds?"
			}))),
		)
		.await?;
	if let Some(message) = prompt.messages.first()
		&& let ContentBlock::Text(block) = &message.content
	{
		println!("{}", block.text);
	}

	client.cancel().await?;
	Ok(())
}
