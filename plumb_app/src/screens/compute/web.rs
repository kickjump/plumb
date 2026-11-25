//! Runs dial evaluations and searches off the browser's main thread.

use plumb_engine::BreakPoint;
use plumb_engine::BreakPointRequest;
use plumb_engine::Finding;
use plumb_engine::Inputs;
use plumb_engine::InstrumentId;
use wasm_bindgen::prelude::*;

#[wasm_bindgen(inline_js = r#"
let worker;
let inFlight;
let queued;
const superseded = "Superseded by newer dial settings.";
let rulerWorker;
let rulerSession;
let rulerReject;

export function pauseRuler() {
	return new Promise(resolve => setTimeout(resolve, 200));
}

function physicsGlue() {
	return Array.from(document.querySelectorAll('link[rel="modulepreload"]'))
		.find(link => new URL(link.href).pathname.endsWith("/plumb_app.js"))?.href;
}

export function scanRuler(module, session, request) {
	if (!rulerWorker || rulerSession !== session) {
		rulerWorker?.terminate();
		rulerReject?.(superseded);
		const glue = physicsGlue();
		if (!glue) throw new Error("The physics module could not be found.");
		rulerSession = session;
		rulerWorker = new Worker("/assets/physics-worker.js", { type: "module" });
		rulerWorker.postMessage({ glue, module });
	}
	const active = rulerWorker;
	return new Promise((resolve, reject) => {
		rulerReject = reject;
		const fail = message => {
			active.terminate();
			if (active === rulerWorker) rulerWorker = undefined;
			rulerReject = undefined;
			reject(message);
		};
		active.onmessage = ({data}) => {
			if (data.error || data.initializationError) {
				fail(data.error || data.initializationError);
			} else {
				rulerReject = undefined;
				resolve(data.result);
			}
		};
		active.onerror = () => fail("The ruler's worker stopped.");
		active.postMessage({ operation: "evaluate", request });
	});
}

function send() {
	if (!inFlight && queued) {
		inFlight = queued;
		queued = undefined;
		worker.postMessage(inFlight.payload);
	}
}

function stop(message) {
	worker?.terminate();
	worker = undefined;
	inFlight?.reject(message);
	queued?.reject(message);
	inFlight = undefined;
	queued = undefined;
}

export function warmPhysics(module) {
	if (worker) return;
	const glue = physicsGlue();
	if (!glue) throw new Error("The physics module could not be found.");

	const active = new Worker("/assets/physics-worker.js", { type: "module" });
	worker = active;
	active.onmessage = ({ data }) => {
		if (worker !== active) return;
		if (data.initializationError) {
			stop(data.initializationError);
			return;
		}
		const job = inFlight;
		inFlight = undefined;
		if (data.error) job.reject(data.error);
		else job.resolve(data.result);
		send();
	};
	const fail = () => {
		if (worker === active) stop("The physics worker stopped. Try moving a dial again.");
	};
	active.onerror = fail;
	active.onmessageerror = fail;
	active.postMessage({ glue, module });
}

export function runPhysics(module, operation, request) {
	if (inFlight?.payload.operation === "search") stop(superseded);

	warmPhysics(module);
	return new Promise((resolve, reject) => {
		queued?.reject(superseded);
		queued = { payload: { operation, request }, resolve, reject };
		send();
	});
}

export function cancelSearch() {
	if (inFlight?.payload.operation === "search") {
		stop(superseded);
	} else if (queued?.payload.operation === "search") {
		queued.reject(superseded);
		queued = undefined;
	}
}
"#)]
extern "C" {
	#[wasm_bindgen(catch, js_name = warmPhysics)]
	fn warm_physics(module: JsValue) -> Result<(), JsValue>;

	#[wasm_bindgen(js_name = cancelSearch)]
	pub(super) fn cancel_search();

	#[wasm_bindgen(js_name = pauseRuler)]
	pub(super) async fn pause_ruler() -> JsValue;

	#[wasm_bindgen(catch, js_name = scanRuler)]
	async fn scan_ruler(
		module: JsValue,
		session: &str,
		request: String,
	) -> Result<JsValue, JsValue>;

	#[wasm_bindgen(catch, js_name = runPhysics)]
	async fn run_physics(
		module: JsValue,
		operation: &str,
		request: String,
	) -> Result<JsValue, JsValue>;
}

pub(super) fn warm() {
	// If prewarming fails, the first actual dial action retries and can show an error.
	let _ = warm_physics(wasm_bindgen::module());
}

pub(super) async fn run(instrument: InstrumentId, inputs: &Inputs) -> Result<Finding, String> {
	let payload =
		serde_json::to_string(&(instrument, inputs)).map_err(|error| error.to_string())?;
	let response = request("evaluate", payload).await?;
	serde_json::from_str(&response).map_err(|error| error.to_string())
}

pub(super) async fn search(spec: &BreakPointRequest) -> Result<BreakPoint, String> {
	let payload = serde_json::to_string(spec).map_err(|error| error.to_string())?;
	let response = request("search", payload).await?;
	serde_json::from_str(&response).map_err(|error| error.to_string())
}

pub(super) async fn scan(
	session: &str,
	instrument: InstrumentId,
	inputs: &Inputs,
	key: &str,
	values: &[f64],
) -> Option<Vec<Option<plumb_engine::Verdict>>> {
	let payload = serde_json::to_string(&(instrument, inputs, key, values)).ok()?;
	let result = scan_ruler(wasm_bindgen::module(), session, payload)
		.await
		.ok()?;
	serde_json::from_str(&result.as_string()?).ok()
}

async fn request(operation: &str, request: String) -> Result<String, String> {
	let value = run_physics(wasm_bindgen::module(), operation, request)
		.await
		.map_err(|error| {
			error
				.as_string()
				.unwrap_or_else(|| "The physics worker couldn't run.".into())
		})?;
	value
		.as_string()
		.ok_or_else(|| "The physics worker returned an invalid result.".to_owned())
}

/// Evaluates one set of inputs in the worker's instance of the application Wasm.
#[wasm_bindgen]
pub fn plumb_physics(request: &str) -> Result<String, JsValue> {
	if let Ok((instrument, mut inputs, key, values)) =
		serde_json::from_str::<(InstrumentId, Inputs, String, Vec<f64>)>(request)
	{
		let instrument = plumb_engine::describe(instrument);
		let verdicts: Vec<_> = values
			.into_iter()
			.map(|value| {
				inputs.set(&key, value);
				plumb_engine::instrument::evaluate_with(&instrument, &inputs)
					.ok()
					.map(|finding| finding.verdict)
			})
			.collect();
		return serde_json::to_string(&verdicts).map_err(|error| error.to_string().into());
	}
	let (instrument, inputs): (InstrumentId, Inputs) =
		serde_json::from_str(request).map_err(|error| error.to_string())?;
	let finding = plumb_engine::evaluate(instrument, &inputs).map_err(|error| error.to_string())?;
	serde_json::to_string(&finding).map_err(|error| error.to_string().into())
}

/// Searches one dial in the worker's instance of the application Wasm.
#[wasm_bindgen]
pub fn plumb_break_point(request: &str) -> Result<String, JsValue> {
	let spec = serde_json::from_str(request).map_err(|error| error.to_string())?;
	let point = plumb_engine::break_point(&spec).map_err(|error| error.to_string())?;
	serde_json::to_string(&point).map_err(|error| error.to_string().into())
}
