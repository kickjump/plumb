//! Bounded native execution for physics calls.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use leptoskit_bridge::Bytes;
use leptoskit_bridge::Error;
use leptoskit_bridge::MethodId;
use leptoskit_bridge::Reply;
use leptoskit_bridge::async_host::AsyncPlugin;
use leptoskit_bridge::async_host::CancellationToken;
use leptoskit_bridge::async_host::PluginFuture;
use plumb_engine::BreakPointRequest;
use plumb_engine::Inputs;
use plumb_engine::InstrumentId;
use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::sync::Semaphore;

use super::EVALUATE;
use super::NAME;
use super::SAMPLE_BATCH;
use super::SCAN;
use super::SEARCH;

/// The app shares one instance. Interactive evaluations and ruler samples
/// have their own lanes so a search cannot occupy either of them.
pub struct Engine {
	evaluations: Arc<Semaphore>,
	samples: Arc<Semaphore>,
	searches: Arc<Semaphore>,
}

impl Default for Engine {
	fn default() -> Self {
		Self {
			evaluations: Arc::new(Semaphore::new(1)),
			samples: Arc::new(Semaphore::new(1)),
			searches: Arc::new(Semaphore::new(2)),
		}
	}
}

/// Creates the plugin from `LeptosKit`'s configured options.
///
/// # Errors
/// The plugin takes no options.
pub fn from_config(options: &str) -> Result<Engine, Error> {
	let serde_json::Value::Object(options) = decode(options.as_bytes())? else {
		return Err(Error::InvalidArgument);
	};
	if !options.is_empty() {
		return Err(Error::InvalidArgument);
	}
	Ok(Engine::default())
}

impl AsyncPlugin for Engine {
	fn name(&self) -> &'static str {
		NAME
	}

	fn methods(&self) -> &'static [MethodId] {
		&[EVALUATE, SEARCH, SCAN]
	}

	fn reply_limit(&self, method: MethodId) -> Result<usize, Error> {
		match method {
			EVALUATE => Ok(2 * 1024 * 1024),
			SEARCH => Ok(16 * 1024),
			SCAN => Ok(4 * 1024),
			_ => Err(Error::Unavailable),
		}
	}

	fn invoke(
		&self,
		method: MethodId,
		payload: Bytes,
		cancellation: CancellationToken,
	) -> PluginFuture<'_> {
		Box::pin(async move {
			let lane = match method {
				EVALUATE => &self.evaluations,
				SEARCH => &self.searches,
				SCAN => &self.samples,
				_ => return Err(Error::Unavailable),
			};
			let permit = tokio::select! {
				biased;
				() = cancellation.cancelled() => return Err(Error::Cancelled),
				permit = Arc::clone(lane).acquire_owned() => permit.map_err(|_| Error::Native)?,
			};
			let stop = cancellation.clone();
			let mut worker = tokio::task::spawn_blocking(move || {
				let _permit = permit;
				run(method, &payload, &stop)
			});
			tokio::select! {
				biased;
				() = cancellation.cancelled() => {
					// Abort work that Tokio has not started. An engine call already
					// inside evaluate or break_point must return before reusing its lane.
					worker.abort();
					let _ = worker.await;
					Err(Error::Cancelled)
				}
				answer = &mut worker => answer.map_err(|_| Error::Native)?,
			}
		})
	}

	fn shutdown(&self) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
		Box::pin(async {})
	}
}

fn run(method: MethodId, payload: &[u8], stop: &CancellationToken) -> Result<Reply, Error> {
	check_cancelled(stop)?;
	match method {
		EVALUATE => {
			let (instrument, inputs): (InstrumentId, Inputs) = decode(payload)?;
			encode(&plumb_engine::evaluate(instrument, &inputs).map_err(|error| error.to_string()))
		}
		SEARCH => {
			let request: BreakPointRequest = decode(payload)?;
			encode(&plumb_engine::break_point(&request).map_err(|error| error.to_string()))
		}
		SCAN => {
			let (instrument, mut inputs, key, values): (InstrumentId, Inputs, String, Vec<f64>) =
				decode(payload)?;
			if values.len() > SAMPLE_BATCH {
				return Err(Error::InvalidArgument);
			}
			let spec = plumb_engine::describe(instrument);
			let mut verdicts = Vec::with_capacity(values.len());
			for value in values {
				check_cancelled(stop)?;
				inputs.set(&key, value);
				verdicts.push(
					plumb_engine::instrument::evaluate_with(&spec, &inputs)
						.ok()
						.map(|finding| finding.verdict),
				);
			}
			encode(&Ok(verdicts))
		}
		_ => Err(Error::Unavailable),
	}
}

fn check_cancelled(stop: &CancellationToken) -> Result<(), Error> {
	if stop.is_cancelled() {
		Err(Error::Cancelled)
	} else {
		Ok(())
	}
}

fn decode<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, Error> {
	serde_json::from_slice(bytes).map_err(|_| Error::InvalidArgument)
}

fn encode<T: Serialize>(result: &Result<T, String>) -> Result<Reply, Error> {
	serde_json::to_vec(result)
		.map(|bytes| Reply::from(Bytes::from(bytes)))
		.map_err(|_| Error::Native)
}

#[cfg(test)]
mod tests {
	use std::time::Duration;

	use plumb_engine::BreakGoal;
	use plumb_engine::Finding;
	use plumb_engine::Verdict;

	use super::*;

	#[tokio::test]
	async fn native_engine_returns_findings_searches_and_sample_verdicts() {
		let plugin = from_config("{}").unwrap();
		let instrument = InstrumentId::SoundArrival;
		let inputs = Inputs::default()
			.with("distance", 3_000.0)
			.with("delay", 8.7);
		let cancellation = CancellationToken::new();
		let evaluate = serde_json::to_vec(&(instrument, &inputs)).unwrap();
		let reply = plugin
			.invoke(EVALUATE, evaluate.into(), cancellation.clone())
			.await
			.unwrap();
		let finding: Result<Finding, String> = serde_json::from_slice(reply.bytes()).unwrap();
		assert_eq!(
			finding.unwrap(),
			plumb_engine::evaluate(instrument, &inputs).unwrap()
		);

		let request = BreakPointRequest {
			instrument,
			inputs: inputs.clone(),
			key: "delay".into(),
			goal: BreakGoal::Breaks,
			reported: None,
			plausible: None,
		};
		let evaluate = serde_json::to_vec(&request).unwrap();
		let reply = plugin
			.invoke(SEARCH, evaluate.into(), cancellation.clone())
			.await
			.unwrap();
		let point: Result<plumb_engine::BreakPoint, String> =
			serde_json::from_slice(reply.bytes()).unwrap();
		assert_eq!(point.unwrap(), plumb_engine::break_point(&request).unwrap());

		let evaluate = serde_json::to_vec(&(instrument, inputs, "delay", [8.7, 40.0])).unwrap();
		let reply = plugin
			.invoke(SCAN, evaluate.into(), cancellation)
			.await
			.unwrap();
		let verdicts: Result<Vec<Option<Verdict>>, String> =
			serde_json::from_slice(reply.bytes()).unwrap();
		assert_eq!(
			verdicts.unwrap(),
			vec![Some(Verdict::Holds), Some(Verdict::Breaks)]
		);
	}

	#[tokio::test]
	async fn an_abandoned_queued_search_releases_its_waiter_without_delaying_a_dial() {
		let plugin = Engine::default();
		let held = plugin.searches.acquire_many(2).await.unwrap();
		let cancellation = CancellationToken::new();
		let mut search = plugin.invoke(SEARCH, Bytes::new(), cancellation.clone());
		assert!(
			tokio::time::timeout(Duration::from_millis(10), &mut search)
				.await
				.is_err()
		);
		let evaluate =
			serde_json::to_vec(&(InstrumentId::SoundArrival, Inputs::default())).unwrap();
		let dial = plugin.invoke(EVALUATE, evaluate.into(), CancellationToken::new());
		assert!(
			tokio::time::timeout(Duration::from_secs(1), dial)
				.await
				.unwrap()
				.is_ok()
		);
		cancellation.cancel();
		assert!(matches!(search.await, Err(Error::Cancelled)));
		drop(held);
	}
}
