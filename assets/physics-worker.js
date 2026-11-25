// The page sends the already compiled Wasm module. The worker instantiates its
// own copy, keeping integration steps off the UI thread.
let physics;
self.onmessage = async ({ data }) => {
	try {
		if (!physics) {
			const glue = await import(data.glue);
			glue.initSync({ module: data.module });
			physics = glue.plumb_physics;
		}
		self.postMessage({ result: physics(data.request) });
	} catch (error) {
		self.postMessage({ error: String(error?.message ?? error) });
	}
};
