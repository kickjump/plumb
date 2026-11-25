//! Browser demo for the Plumb globe.

#[cfg(target_arch = "wasm32")]
#[path = "../../plumb_globe/examples/support/overlays.rs"]
mod sample;

#[cfg(target_arch = "wasm32")]
mod browser {
	use std::cell::Cell;
	use std::cell::RefCell;
	use std::rc::Rc;

	use plumb_globe::ImagerySource;
	use plumb_globe::Insets;
	use plumb_globe::Position;
	use plumb_globe::Quality;
	use plumb_globe::Viewpoint;
	use plumb_globe::web::AnchorAlignment;
	use plumb_globe::web::AnchorOptions;
	use plumb_globe::web::FrameTiming;
	use plumb_globe::web::TextureUrls;
	use plumb_globe::web::WebGlobe;
	use wasm_bindgen::prelude::*;
	use web_sys::Document;
	use web_sys::Element;
	use web_sys::Event;
	use web_sys::HtmlCanvasElement;
	use web_sys::HtmlElement;
	use web_sys::HtmlInputElement;
	use web_sys::HtmlSelectElement;

	use crate::sample;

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
	const ASCENT_ID: u32 = 10;
	const REVEAL_MILLISECONDS: f64 = 3600.0;

	thread_local! {
		static APP: RefCell<Option<Demo>> = const { RefCell::new(None) };
	}

	type EventHandler = Closure<dyn FnMut(Event)>;

	struct Demo {
		host: Rc<WebGlobe>,
		playing_since: Cell<Option<f64>>,
		_controls: [EventHandler; 4],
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
		let date: HtmlInputElement = element(document, "date")?.dyn_into()?;
		let quality: HtmlSelectElement = element(document, "quality")?.dyn_into()?;
		let timing = element(document, "timing")?;
		let utc = element(document, "utc")?;
		let imagery = element(document, "imagery")?;
		let last_source = RefCell::new(None);
		let width = f64::from(canvas.client_width());
		let height = f64::from(canvas.client_height().max(1));
		let altitude = 2_850_000.0 * (height / width.max(1.0)).max(1.0);
		let initial = Viewpoint::nadir(Position::new(26.8, -93.0, altitude));

		let host = Rc::new(
			WebGlobe::attach(
				canvas,
				INSTANT,
				initial,
				date.value_as_number() / 1000.0 + time.value_as_number(),
				move |stats| {
					timing.set_text_content(Some(&timing_text(stats)));
					update_imagery_readout(&imagery, &last_source);
					advance_ascent();
				},
			)
			.await?,
		);
		host.enable_imagery();

		if width < 720.0 {
			quality.set_value("low");
			host.set_quality(Quality::Low);
		}

		let host_for_time = Rc::clone(&host);
		let time_control = time.clone();
		let date_control = date.clone();
		let update_time = Closure::<dyn FnMut(Event)>::new(move |_| {
			let seconds = time_control.value_as_number();
			let midnight = date_control.value_as_number() / 1000.0;
			if !midnight.is_finite() {
				return;
			}
			let hours = seconds as u32 / 3600;
			let minutes = seconds as u32 % 3600 / 60;
			utc.set_text_content(Some(&format!("{hours:02}:{minutes:02} UTC")));
			host_for_time.set_time(midnight + seconds);
		});
		time.add_event_listener_with_callback("input", update_time.as_ref().unchecked_ref())?;
		date.add_event_listener_with_callback("input", update_time.as_ref().unchecked_ref())?;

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
		date.set_disabled(false);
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

		let [fly, play] = install_overlays(document, &host)?;

		APP.with(|app| {
			*app.borrow_mut() = Some(Demo {
				host: Rc::clone(&host),
				playing_since: Cell::new(Some(js_sys::Date::now())),
				_controls: [update_time, update_quality, fly, play],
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

	fn update_imagery_readout(output: &Element, previous: &RefCell<Option<ImagerySource>>) {
		let source = APP.with(|app| {
			app.borrow()
				.as_ref()
				.and_then(|demo| demo.host.centre_imagery())
		});

		if *previous.borrow() != source {
			output.set_text_content(Some(&imagery_label(source.as_ref())));
			previous.replace(source);
		}
	}

	fn imagery_label(source: Option<&ImagerySource>) -> String {
		match source {
			Some(ImagerySource::Daily {
				observation,
				previous_day,
				..
			}) => {
				let instrument = if observation.layer.starts_with("MODIS_Terra") {
					"Terra MODIS"
				} else if observation.layer.starts_with("VIIRS_NOAA20") {
					"NOAA-20 VIIRS"
				} else {
					"Suomi NPP VIIRS"
				};
				let fallback = if *previous_day {
					" · previous-day fallback"
				} else {
					""
				};
				format!(
					"At centre · {instrument} {} · local satellite overpasses{fallback}",
					observation.date
				)
			}
			Some(ImagerySource::BlueMarble) => "At centre · Blue Marble cloud-free fallback".into(),
			Some(ImagerySource::BlackMarble { observation, .. }) => {
				format!(
					"At centre · Black Marble {} night-light composite",
					observation.date.year()
				)
			}
			Some(ImagerySource::NightComposite) => {
				"At centre · 2016 VIIRS night-light composite".into()
			}
			None => String::new(),
		}
	}

	fn install_overlays(
		document: &Document,
		host: &Rc<WebGlobe>,
	) -> Result<[EventHandler; 2], JsValue> {
		host.set_insets(Insets {
			top: 74.0,
			bottom: 120.0,
			..Insets::default()
		});
		host.set_path(ASCENT_ID, sample::ascent(0.0));
		host.set_path(1, sample::ground_track(&sample::orbit(0.0)));
		host.set_ring(2, sample::range(sample::STARBASE));
		for (i, (position, id)) in sample::ANCHORS
			.into_iter()
			.zip(["label-starbase", "label-downrange", "label-reference"])
			.enumerate()
		{
			let id_number = 3 + i as u32;
			host.set_dot(id_number, sample::mark(position));
			let label = element(document, id)?.dyn_into::<HtmlElement>()?;
			host.set_anchor(
				id_number,
				&label,
				position,
				AnchorOptions {
					alignment: AnchorAlignment::Above,
					offset: [0.0, -9.0],
				},
			);
		}

		let frame = element(document, "frame")?;
		let host_for_frame = Rc::clone(host);
		let fly = Closure::<dyn FnMut(Event)>::new(move |_| {
			let [start, downrange, reference] = sample::ANCHORS;
			let mut end = sample::ASCENT[sample::ASCENT.len() - 1].position;
			end.altitude *= sample::ASCENT_EXAGGERATION;
			let _ = host_for_frame.frame_positions(&[start, downrange, reference, end], 0.9);
		});
		frame.add_event_listener_with_callback("click", fly.as_ref().unchecked_ref())?;
		frame.remove_attribute("disabled")?;

		let replay = element(document, "replay")?;
		let play = Closure::<dyn FnMut(Event)>::new(move |_| {
			APP.with(|app| {
				if let Some(demo) = app.borrow().as_ref() {
					demo.playing_since.set(Some(js_sys::Date::now()));
					demo.host.set_path_reveal(ASCENT_ID, 0.0);
				}
			});
		});
		replay.add_event_listener_with_callback("click", play.as_ref().unchecked_ref())?;
		replay.remove_attribute("disabled")?;

		Ok([fly, play])
	}

	fn advance_ascent() {
		APP.with(|app| {
			let app = app.borrow();
			let Some(demo) = app.as_ref() else { return };
			if let Some(start) = demo.playing_since.get() {
				let reveal = ((js_sys::Date::now() - start) / REVEAL_MILLISECONDS).max(0.0001);
				demo.host.set_path_reveal(ASCENT_ID, reveal);
				if reveal >= 1.0 {
					demo.playing_since.set(None);
				}
			}
		});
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
