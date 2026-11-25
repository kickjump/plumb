// The page sends its compiled Wasm module once. Both operations use the
// worker's instance, keeping evaluation and integration off the UI thread.
let physics;

self.onmessage = async ({ data }) => {
	try {
		if (data.module) {
			physics = import(data.glue).then((glue) => {
				glue.initSync({ module: data.module });
				return glue;
			});
			await physics;
			return;
		}

		const glue = await physics;
		const run = data.operation === "search" ? glue.plumb_break_point : glue.plumb_physics;
		self.postMessage({ result: run(data.request) });
	} catch (error) {
		const message = String(error?.message ?? error);
		self.postMessage(data.module ? { initializationError: message } : { error: message });
	}
};
