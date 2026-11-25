//! Async client for the engine compiled into the host.

use std::cell::OnceCell;

use leptoskit_bridge::Error;
use leptoskit_bridge::MethodId;
use leptoskit_bridge::guest::Client;
use plumb_engine::BreakPoint;
use plumb_engine::BreakPointRequest;
use plumb_engine::Finding;
use plumb_engine::Inputs;
use plumb_engine::InstrumentId;
use plumb_engine::Verdict;
use serde::Serialize;
use serde::de::DeserializeOwned;

use super::EVALUATE;
use super::NAME;
use super::SAMPLE_BATCH;
use super::SCAN;
use super::SEARCH;

thread_local! {
	static ENGINE: OnceCell<Result<Client, Error>> = const { OnceCell::new() };
}

/// Returns the engine's finding with its resolved inputs and geometry.
///
/// # Errors
/// The engine's message, or the reason the host could not run the call.
pub async fn evaluate(instrument: InstrumentId, inputs: &Inputs) -> Result<Finding, String> {
	request(EVALUATE, &(instrument, inputs)).await
}

/// Finds the first crossing on a dial.
///
/// # Errors
/// The engine's message, or the reason the host could not run the call.
pub async fn search(spec: &BreakPointRequest) -> Result<BreakPoint, String> {
	request(SEARCH, spec).await
}

/// Checks up to four settings against the same fixed inputs.
///
/// # Errors
/// The request exceeds the batch size, or the host could not run the call.
pub async fn scan(
	instrument: InstrumentId,
	fixed: &Inputs,
	key: &str,
	values: &[f64],
) -> Result<Vec<Option<Verdict>>, String> {
	if values.len() > SAMPLE_BATCH {
		return Err("A ruler batch is too large.".into());
	}
	request(SCAN, &(instrument, fixed, key, values)).await
}

async fn request<T: DeserializeOwned>(
	method: MethodId,
	input: &impl Serialize,
) -> Result<T, String> {
	let client = ENGINE
		.with(|engine| *engine.get_or_init(|| Client::new(NAME)))
		.map_err(message)?;
	let bytes = serde_json::to_vec(input).map_err(|error| error.to_string())?;
	let reply = client
		.call(method, &bytes)
		.map_err(message)?
		.await
		.map_err(message)?;
	serde_json::from_slice::<Result<T, String>>(&reply).map_err(|error| error.to_string())?
}

fn message(error: Error) -> String {
	match error {
		Error::Unavailable => "This app needs a native host with the physics plugin.".into(),
		other => other.to_string(),
	}
}
