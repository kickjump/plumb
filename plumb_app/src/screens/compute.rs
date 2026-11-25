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
	const glue = Array.from(document.querySelectorAll('link[rel="modulepreload"]'))
		.find(link => new URL(link.href).pathname.endsWith("/plumb_app.js"))?.href;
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
