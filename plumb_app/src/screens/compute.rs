//! Runs expensive evaluations off the browser's main thread.

use plumb_engine::Finding;
use plumb_engine::Inputs;
use plumb_engine::InstrumentId;
use wasm_bindgen::prelude::*;

#[wasm_bindgen(inline_js = r#"
let worker;
let inFlight;
let queued;

function send() {
	if (!inFlight && queued) {
		inFlight = queued;
		queued = undefined;
		worker.postMessage(inFlight.payload);
	}
}

function fail() {
	worker.terminate();
	worker = undefined;
	inFlight?.reject("The physics worker stopped. Try moving a dial again.");
	queued?.reject("The physics worker stopped. Try moving a dial again.");
	inFlight = undefined;
	queued = undefined;
}

export function evaluatePhysics(module, request) {
	const glue = Array.from(document.querySelectorAll('link[rel="modulepreload"]'))
		.find(link => new URL(link.href).pathname.endsWith("/plumb_app.js"))?.href;
	if (!glue) return Promise.reject("The physics module could not be found.");

	if (!worker) {
		worker = new Worker("/assets/physics-worker.js", { type: "module" });
		worker.onmessage = ({ data }) => {
			const job = inFlight;
			inFlight = undefined;
			if (data.error) job.reject(data.error);
			else job.resolve(data.result);
			send();
		};
		worker.onerror = fail;
		worker.onmessageerror = fail;
	}

	return new Promise((resolve, reject) => {
		queued?.reject("Superseded by newer dial settings.");
		queued = { payload: { glue, module, request }, resolve, reject };
		send();
	});
}
"#)]
extern "C" {
	#[wasm_bindgen(catch, js_name = evaluatePhysics)]
	async fn evaluate_physics(module: JsValue, request: String) -> Result<JsValue, JsValue>;
}

pub(super) async fn run(instrument: InstrumentId, inputs: &Inputs) -> Result<Finding, String> {
	let request =
		serde_json::to_string(&(instrument, inputs)).map_err(|error| error.to_string())?;
	let value = evaluate_physics(wasm_bindgen::module(), request)
		.await
		.map_err(|error| {
			error
				.as_string()
				.unwrap_or_else(|| "The physics worker couldn't run.".into())
		})?;
	let response = value
		.as_string()
		.ok_or_else(|| "The physics worker returned an invalid result.".to_owned())?;
	serde_json::from_str(&response).map_err(|error| error.to_string())
}

/// Entry point used by the web worker after instantiating the same Wasm module.
#[wasm_bindgen]
pub fn plumb_physics(request: &str) -> Result<String, JsValue> {
	let (instrument, inputs): (InstrumentId, Inputs) =
		serde_json::from_str(request).map_err(|error| error.to_string())?;
	let finding = plumb_engine::evaluate(instrument, &inputs).map_err(|error| error.to_string())?;
	serde_json::to_string(&finding).map_err(|error| error.to_string().into())
}
