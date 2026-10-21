//! `plumb-core` for the browser. JSON in, JSON out: the same contract documents the CLI and the
//! MCP server exchange, so a verdict computed while dragging a pin is the published one.

use plumb_core::World;
use plumb_core::fire::FireRecord;
use plumb_core::model::Account;
use plumb_core::model::Case;
use plumb_core::streets::Router;
use plumb_core::streets::StreetGraph;
use wasm_bindgen::prelude::wasm_bindgen;

/// Physical inputs, as the text of the files the case references.
fn world(case: &Case, streets: Option<String>, incident: Option<String>) -> Result<World, String> {
	let streets = match streets {
		Some(text) => {
			Some(Router::new(
				StreetGraph::from_json(&text).map_err(|e| e.to_string())?,
				&case.world.crowds,
			))
		}
		None => None,
	};
	let fire = match incident {
		Some(text) => Some(FireRecord::from_json(&text).map_err(|e| e.to_string())?),
		None => None,
	};
	Ok(World { streets, fire })
}

fn parse<T: serde::de::DeserializeOwned>(what: &str, json: &str) -> Result<T, String> {
	serde_json::from_str(json).map_err(|e| format!("{what} is not valid contract JSON: {e}"))
}

/// Tests an account. Returns the `Verdict` as JSON.
///
/// # Errors
///
/// When an input is malformed or the account does not fit the case.
#[wasm_bindgen]
pub fn test_account(
	case: &str,
	account: &str,
	streets: Option<String>,
	incident: Option<String>,
) -> Result<String, String> {
	let case: Case = parse("case", case)?;
	let account: Account = parse("account", account)?;
	let world = world(&case, streets, incident)?;
	let evaluation = plumb_core::evaluate(&case, &account, &world).map_err(|e| e.to_string())?;
	serde_json::to_string(&evaluation.verdict).map_err(|e| e.to_string())
}

/// Ranks accounts (a JSON array). Returns the `Comparison` as JSON.
///
/// # Errors
///
/// When an input is malformed or an account does not fit the case.
#[wasm_bindgen]
pub fn compare_accounts(
	case: &str,
	accounts: &str,
	streets: Option<String>,
	incident: Option<String>,
) -> Result<String, String> {
	let case: Case = parse("case", case)?;
	let accounts: Vec<Account> = parse("accounts", accounts)?;
	let world = world(&case, streets, incident)?;
	let comparison = plumb_core::compare(&case, &accounts, &world).map_err(|e| e.to_string())?;
	serde_json::to_string(&comparison).map_err(|e| e.to_string())
}

/// The engine version stamped into every verdict.
#[wasm_bindgen]
pub fn engine_version() -> String {
	plumb_core::ENGINE_VERSION.to_owned()
}
