//! Dispatch physics work for the investigation screens.

use plumb_engine::BreakPoint;
use plumb_engine::BreakPointRequest;
use plumb_engine::Finding;
use plumb_engine::Inputs;
use plumb_engine::InstrumentId;

use crate::ui::dial::Ruler;
use crate::ui::dial_state::DialState;

#[cfg(all(
	target_arch = "wasm32",
	feature = "hydrate",
	not(feature = "extension"),
	not(feature = "native")
))]
mod web;

#[cfg(all(target_arch = "wasm32", feature = "native"))]
pub(super) use plumb_engine_native::guest::evaluate as evaluate_native;

/// Owns a native bridge request for as long as its screen still needs it.
#[derive(Default)]
pub(super) struct Task {
	#[cfg(all(target_arch = "wasm32", feature = "native"))]
	abort: Option<futures::future::AbortHandle>,
}

#[cfg(all(target_arch = "wasm32", feature = "native"))]
impl Drop for Task {
	fn drop(&mut self) {
		if let Some(abort) = self.abort.take() {
			abort.abort();
		}
	}
}

#[cfg(all(target_arch = "wasm32", feature = "native"))]
fn native_task<F: Future<Output = ()> + 'static>(
	future: F,
	spawn: impl FnOnce(futures::future::Abortable<F>),
) -> Task {
	let (abort, registration) = futures::future::AbortHandle::new_pair();
	spawn(futures::future::Abortable::new(future, registration));
	Task { abort: Some(abort) }
}

#[cfg(all(target_arch = "wasm32", feature = "native"))]
pub(super) fn background(future: impl Future<Output = ()> + 'static) -> Task {
	native_task(future, |work| {
		// Screen builds queue work for the next poll. The guest's spawn runs
		// immediately, which can try to render while that build is in progress.
		leptoskit::leptos::task::spawn_local(async move {
			let _ = work.await;
		});
	})
}

pub(super) const LOCAL_PRESETS_ONLY: bool = cfg!(all(
	target_arch = "wasm32",
	feature = "extension",
	not(feature = "native")
));

pub(super) fn warm() {
	#[cfg(all(
		target_arch = "wasm32",
		feature = "hydrate",
		not(feature = "extension"),
		not(feature = "native")
	))]
	web::warm();
}

pub(super) fn evaluate(
	instrument: InstrumentId,
	inputs: Inputs,
	finish: impl FnOnce(Inputs, Result<Finding, String>) + 'static,
) -> Task {
	#[cfg(all(target_arch = "wasm32", feature = "native"))]
	return native_task(
		async move {
			let finding = evaluate_native(instrument, &inputs).await;
			finish(inputs, finding);
		},
		|work| {
			leptoskit::guest::spawn(async move {
				let _ = work.await;
			})
		},
	);
	#[cfg(all(
		target_arch = "wasm32",
		feature = "hydrate",
		not(feature = "extension"),
		not(feature = "native")
	))]
	{
		leptoskit::leptos::task::spawn_local(async move {
			let finding = web::run(instrument, &inputs).await;
			finish(inputs, finding);
		});
		Task::default()
	}
	#[cfg(not(all(
		target_arch = "wasm32",
		any(
			feature = "native",
			all(feature = "hydrate", not(feature = "extension"))
		)
	)))]
	{
		let finding =
			plumb_engine::evaluate(instrument, &inputs).map_err(|error| error.to_string());
		finish(inputs, finding);
		Task::default()
	}
}

pub(super) fn search(
	request: BreakPointRequest,
	current: impl Fn() -> bool + 'static,
	finish: impl FnOnce(Result<BreakPoint, String>) + 'static,
) -> Task {
	#[cfg(all(target_arch = "wasm32", feature = "native"))]
	return native_task(
		async move {
			if current() {
				finish(plumb_engine_native::guest::search(&request).await);
			}
		},
		|work| {
			leptoskit::guest::spawn(async move {
				let _ = work.await;
			})
		},
	);
	#[cfg(all(
		target_arch = "wasm32",
		feature = "hydrate",
		not(feature = "extension"),
		not(feature = "native")
	))]
	{
		leptoskit::leptos::task::spawn_local(async move {
			if current() {
				finish(web::search(&request).await);
			}
		});
		Task::default()
	}
	#[cfg(not(all(
		target_arch = "wasm32",
		any(
			feature = "native",
			all(feature = "hydrate", not(feature = "extension"))
		)
	)))]
	{
		if current() {
			finish(plumb_engine::break_point(&request).map_err(|error| error.to_string()));
		}
		Task::default()
	}
}

pub(super) fn cancel_search() {
	#[cfg(all(
		target_arch = "wasm32",
		feature = "hydrate",
		not(feature = "extension"),
		not(feature = "native")
	))]
	web::cancel_search();
}

pub(super) fn rulers(
	key: (&str, &str),
	instrument: InstrumentId,
	inputs: &Inputs,
	dials: &[DialState],
	updating: bool,
) -> Vec<Ruler> {
	#[cfg(all(
		target_arch = "wasm32",
		any(
			feature = "native",
			all(feature = "hydrate", not(feature = "extension"))
		)
	))]
	return super::ruler::rulers(key, instrument, inputs, dials, updating);
	#[cfg(not(all(
		target_arch = "wasm32",
		any(
			feature = "native",
			all(feature = "hydrate", not(feature = "extension"))
		)
	)))]
	{
		let _ = (key, instrument, inputs, updating);
		vec![Ruler::unavailable(); dials.len()]
	}
}

#[cfg(all(
	target_arch = "wasm32",
	any(
		feature = "native",
		all(feature = "hydrate", not(feature = "extension"))
	)
))]
pub(super) mod samples {
	use plumb_engine::Verdict;

	use super::*;

	pub(in crate::screens) const CANCEL_ON_MOVE: bool = cfg!(feature = "native");

	pub(in crate::screens) fn spawn(future: impl Future<Output = ()> + 'static) -> Task {
		#[cfg(feature = "native")]
		return background(future);
		#[cfg(not(feature = "native"))]
		{
			leptoskit::leptos::task::spawn_local(future);
			Task::default()
		}
	}

	pub(in crate::screens) async fn pause() {
		#[cfg(feature = "native")]
		let _ = leptoskit::guest::sleep(std::time::Duration::from_millis(200)).await;
		#[cfg(not(feature = "native"))]
		web::pause_ruler().await;
	}

	pub(in crate::screens) async fn scan(
		session: &str,
		instrument: InstrumentId,
		inputs: &Inputs,
		key: &str,
		values: &[f64],
	) -> Option<Vec<Option<Verdict>>> {
		#[cfg(feature = "native")]
		{
			let _ = session;
			plumb_engine_native::guest::scan(instrument, inputs, key, values)
				.await
				.ok()
		}
		#[cfg(not(feature = "native"))]
		{
			web::scan(session, instrument, inputs, key, values).await
		}
	}

	pub(in crate::screens) fn time() -> u64 {
		#[cfg(feature = "native")]
		return leptoskit::query::now_ms();
		#[cfg(not(feature = "native"))]
		return js_sys::Date::now() as u64;
	}
}
