//! Checks that Plumb's prompt, instructions, tool descriptions, and resource descriptions
//! never use words Plumb forbids.

use plumb_cli::mcp::PlumbMcpServer;
use plumb_cli::mcp::SERVER_INSTRUCTIONS;
use plumb_cli::prompt::INVESTIGATE_ARG_SUBJECT_DESCRIPTION;
use plumb_cli::prompt::INVESTIGATE_PROMPT_DESCRIPTION;
use plumb_cli::prompt::render_investigate_prompt;
use plumb_cli::server::ServerConfig;
use plumb_cli::voice::find_forbidden_terms;

fn assert_clean(label: &str, text: &str) {
	let hits = find_forbidden_terms(text);
	assert_eq!(
		hits,
		Vec::<&str>::new(),
		"{label} contains forbidden Plumb voice term(s): {hits:?}\ntext:\n{text}"
	);
}

#[test]
fn prompt_and_server_instructions_never_use_forbidden_words() {
	assert_clean("SERVER_INSTRUCTIONS", SERVER_INSTRUCTIONS);
	assert_clean(
		"INVESTIGATE_PROMPT_DESCRIPTION",
		INVESTIGATE_PROMPT_DESCRIPTION,
	);
	assert_clean(
		"INVESTIGATE_ARG_SUBJECT_DESCRIPTION",
		INVESTIGATE_ARG_SUBJECT_DESCRIPTION,
	);

	let rendered = render_investigate_prompt("https://example.test/harbour-report");
	assert_clean("investigate prompt body", &rendered);

	for prompt in PlumbMcpServer::advertised_prompts() {
		assert_clean(&format!("prompt.{}.name", prompt.name), &prompt.name);
		if let Some(title) = &prompt.title {
			assert_clean(&format!("prompt.{}.title", prompt.name), title);
		}
		if let Some(description) = &prompt.description {
			assert_clean(&format!("prompt.{}.description", prompt.name), description);
		}
		if let Some(arguments) = &prompt.arguments {
			for arg in arguments {
				if let Some(description) = &arg.description {
					assert_clean(
						&format!("prompt.{}.arg.{}.description", prompt.name, arg.name),
						description,
					);
				}
			}
		}
	}
}

#[test]
fn every_tool_and_resource_description_never_uses_forbidden_words() {
	let config = ServerConfig::new("https://plumb.example", None).expect("valid url");
	let server = PlumbMcpServer::new(Some(config)).expect("server init");

	let tools = server.registered_tools();
	assert_ne!(tools.len(), 0);

	for tool in &tools {
		assert_clean(&format!("tool.{}.name", tool.name), &tool.name);
		if let Some(title) = &tool.title {
			assert_clean(&format!("tool.{}.title", tool.name), title);
		}
		let description = tool
			.description
			.as_deref()
			.expect("every tool must have a description");
		assert_clean(&format!("tool.{}.description", tool.name), description);

		if let Some(properties) = tool
			.input_schema
			.get("properties")
			.and_then(serde_json::Value::as_object)
		{
			for (prop_name, prop_schema) in properties {
				if let Some(prop_desc) = prop_schema
					.get("description")
					.and_then(serde_json::Value::as_str)
				{
					assert_clean(
						&format!("tool.{}.input.{prop_name}.description", tool.name),
						prop_desc,
					);
				}
			}
		}
	}

	for resource in PlumbMcpServer::advertised_resources().expect("resources") {
		assert_clean(&format!("resource.{}.name", resource.name), &resource.name);
		if let Some(title) = &resource.title {
			assert_clean(&format!("resource.{}.title", resource.name), title);
		}
		if let Some(description) = &resource.description {
			assert_clean(
				&format!("resource.{}.description", resource.name),
				description,
			);
		}
	}

	for template in PlumbMcpServer::advertised_resource_templates() {
		assert_clean(&format!("template.{}.name", template.name), &template.name);
		if let Some(title) = &template.title {
			assert_clean(&format!("template.{}.title", template.name), title);
		}
		if let Some(description) = &template.description {
			assert_clean(
				&format!("template.{}.description", template.name),
				description,
			);
		}
	}
}
