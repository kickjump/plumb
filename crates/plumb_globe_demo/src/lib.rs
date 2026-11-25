//! Browser demo for the Plumb globe.

#[cfg(target_arch = "wasm32")]
mod browser {
	use std::cell::RefCell;
	use std::rc::Rc;

	use plumb_globe::Position;
	use plumb_globe::Quality;
	use plumb_globe::Viewpoint;
	use plumb_globe::web::FrameTiming;
	use plumb_globe::web::TextureUrls;
	use plumb_globe::web::WebGlobe;
	use wasm_bindgen::prelude::*;
	use web_sys::Document;
	use web_sys::Element;
	use web_sys::Event;
	use web_sys::HtmlCanvasElement;
	use web_sys::HtmlInputElement;
	use web_sys::HtmlSelectElement;

	const INSTANT: TextureUrls<'static> = TextureUrls {
		day: "globe/instant/day.jpg",
		night: "globe/instant/night.jpg",
		surface: "globe/instant/surface.png",
	};
	const STANDARD: TextureUrls<'static> = TextureUrls {
		day: "globe/standard/day.jpg",
		night: "globe/standard/night.jpg",
		surface: "globe/standard/surface.png",
	};
	const MIDNIGHT: f64 = 1_710_892_800.0;

	thread_local! {
		static APP: RefCell<Option<Demo>> = const { RefCell::new(None) };
	}

	struct Demo {
		_host: Rc<WebGlobe>,
		_controls: [Closure<dyn FnMut(Event)>; 2],
	}

	#[wasm_bindgen(start)]
	fn start() -> Result<(), JsValue> {
		let document = web_sys::window()
			.and_then(|window| window.document())
			.ok_or("document unavailable")?;
		let status = element(&document, "status")?;

		wasm_bindgen_futures::spawn_local(async move {
			if let Err(failure) = connect(&document, &status).await {
				let message = failure.as_string().or_else(|| {
					failure
						.dyn_ref::<js_sys::Error>()
						.map(|err| err.message().into())
				});
				status.set_text_content(Some(
					message.as_deref().unwrap_or("Could not render the globe."),
				));
				web_sys::console::error_1(&failure);
			}
		});

		Ok(())
	}

	async fn connect(document: &Document, status: &Element) -> Result<(), JsValue> {
		let canvas: HtmlCanvasElement = element(document, "earth")?.dyn_into()?;
		let time: HtmlInputElement = element(document, "time")?.dyn_into()?;
		let quality: HtmlSelectElement = element(document, "quality")?.dyn_into()?;
		let timing = element(document, "timing")?;
		let utc = element(document, "utc")?;
		let width = f64::from(canvas.client_width());
		let height = f64::from(canvas.client_height().max(1));
		let altitude = 15_500_000.0 * (height / width.max(1.0)).max(1.0);
		let initial = Viewpoint::nadir(Position::new(18.0, -35.0, altitude));

		let host = Rc::new(
			WebGlobe::attach(
				canvas,
				INSTANT,
				initial,
				MIDNIGHT + time.value_as_number(),
				move |stats| {
					timing.set_text_content(Some(&timing_text(stats)));
				},
			)
			.await?,
		);

		if width < 720.0 {
			quality.set_value("low");
			host.set_quality(Quality::Low);
		}

		let host_for_time = Rc::clone(&host);
		let time_control = time.clone();
		let update_time = Closure::<dyn FnMut(Event)>::new(move |_| {
			let seconds = time_control.value_as_number();
			let hours = seconds as u32 / 3600;
			let minutes = seconds as u32 % 3600 / 60;
			utc.set_text_content(Some(&format!("20 Mar 2024 · {hours:02}:{minutes:02} UTC")));
			host_for_time.set_time(MIDNIGHT + seconds);
		});
		time.add_event_listener_with_callback("input", update_time.as_ref().unchecked_ref())?;

		let host_for_quality = Rc::clone(&host);
		let quality_control = quality.clone();
		let update_quality = Closure::<dyn FnMut(Event)>::new(move |_| {
			host_for_quality.set_quality(if quality_control.value() == "high" {
				Quality::High
			} else {
				Quality::Low
			});
		});
		quality
			.add_event_listener_with_callback("change", update_quality.as_ref().unchecked_ref())?;

		time.set_disabled(false);
		quality.set_disabled(false);
		status.set_text_content(None);
		let backend = match host.backend() {
			plumb_globe::web::Backend::BrowserWebGpu => "WebGPU",
			_ => "WebGL2",
		};
		document
			.document_element()
			.ok_or("document root unavailable")?
			.set_attribute("data-backend", backend)?;

		APP.with(|app| {
			*app.borrow_mut() = Some(Demo {
				_host: Rc::clone(&host),
				_controls: [update_time, update_quality],
			});
		});

		let host_for_stars = Rc::clone(&host);
		wasm_bindgen_futures::spawn_local(async move {
			if let Err(failure) = host_for_stars.load_stars("globe/stars.bin").await {
				web_sys::console::warn_1(&failure);
			}
		});

		let status = status.clone();
		wasm_bindgen_futures::spawn_local(async move {
			match host.load_textures(STANDARD).await {
				Ok(()) => {
					let _ = status.set_attribute("data-textures", "standard");
				}
				Err(failure) => web_sys::console::warn_1(&failure),
			}
		});

		Ok(())
	}

	fn element(document: &Document, id: &str) -> Result<Element, JsValue> {
		document
			.get_element_by_id(id)
			.ok_or_else(|| JsValue::from_str(id))
	}

	fn timing_text(timing: FrameTiming) -> String {
		match timing.interval_ms {
			Some(interval) => format!("{interval:.1} ms frame · {:.1} ms submit", timing.submit_ms),
			None => format!("{:.1} ms submit", timing.submit_ms),
		}
	}
}
