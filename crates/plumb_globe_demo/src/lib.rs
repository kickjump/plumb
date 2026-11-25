//! Browser demo for the Plumb globe.

#[cfg(target_arch = "wasm32")]
#[path = "../../plumb_globe/examples/support/overlays.rs"]
mod sample;

#[cfg(target_arch = "wasm32")]
mod browser {
	use std::cell::Cell;
	use std::cell::RefCell;
	use std::rc::Rc;

	use plumb_globe::FeatureCoverage;
	use plumb_globe::GroundLighting;
	use plumb_globe::ImagerySource;
	use plumb_globe::Insets;
	use plumb_globe::Path;
	use plumb_globe::PathPoint;
	use plumb_globe::PlaceCoverage;
	use plumb_globe::PlaceStyle;
	use plumb_globe::Position;
	use plumb_globe::Quality;
	use plumb_globe::Viewpoint;
	use plumb_globe::web::AnchorAlignment;
	use plumb_globe::web::AnchorOptions;
	use plumb_globe::web::FrameTiming;
	use plumb_globe::web::GroundReadout;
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
	const GROUND_EXTENT_ID: u32 = 11;
	const REVEAL_MILLISECONDS: f64 = 3600.0;

	thread_local! {
		static APP: RefCell<Option<Demo>> = const { RefCell::new(None) };
	}

	type EventHandler = Closure<dyn FnMut(Event)>;

	struct Demo {
		host: Rc<WebGlobe>,
		playing_since: Cell<Option<f64>>,
		_controls: Vec<EventHandler>,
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
		let coverage = element(document, "coverage")?;
		let ground = element(document, "ground")?;
		let earlier = element(document, "previous-capture")?;
		let later = element(document, "next-capture")?;
		let light: HtmlSelectElement = element(document, "ground-light")?.dyn_into()?;
		let source: HtmlSelectElement = element(document, "ground-source")?.dyn_into()?;
		let boundary: HtmlInputElement = element(document, "photo-boundary")?.dyn_into()?;
		let show_boundary = boundary.clone();
		let photo_controls = [earlier.clone(), later.clone()];
		let last_ground = RefCell::new(None);
		let last_source = RefCell::new(None);
		let last_coverage = Cell::new(None);
		let width = f64::from(canvas.client_width());
		let height = f64::from(canvas.client_height().max(1));
		let altitude = 2_850_000.0 * (height / width.max(1.0)).max(1.0);
		let location = web_sys::window().ok_or("window unavailable")?.location();
		let search = location.search()?;
		let params = web_sys::UrlSearchParams::new_with_str(&search)?;
		if params.get("ground").as_deref() == Some("mosaic") {
			source.set_value("mosaic");
		}
		let preset = params.get("place");
		let mut initial = preset
			.as_deref()
			.and_then(preset_view)
			.unwrap_or_else(|| Viewpoint::nadir(Position::new(26.8, -93.0, altitude)));
		let camera_input = |key, min, max| {
			params
				.get(key)
				.and_then(|value| value.parse::<f64>().ok())
				.filter(|value| (min..=max).contains(value))
		};
		if let Some(km) = camera_input("altitude", 0.025, 40_000.0) {
			initial.position.altitude = km * 1000.0;
		}
		if let Some(tilt) = camera_input("tilt", 0.0, 65.0) {
			initial.tilt = tilt;
		}
		if let Some(heading) = camera_input("heading", -360.0, 360.0) {
			initial.heading = heading;
		}
		if let Some(value) = params.get("date") {
			date.set_value(&value);
		}
		if let Some(seconds) = params.get("seconds") {
			time.set_value(&seconds);
		}
		utc.set_text_content(Some(&time_label(time.value_as_number())));

		let host = Rc::new(
			WebGlobe::attach(
				canvas,
				INSTANT,
				initial,
				date.value_as_number() / 1000.0 + time.value_as_number(),
				move |stats| {
					timing.set_text_content(Some(&timing_text(stats)));
					update_imagery_readout(&imagery, &last_source);
					update_place_readout(&coverage, &last_coverage);
					if update_ground_readout(&ground, &photo_controls, &last_ground) {
						show_photo_extent(show_boundary.checked());
					}
					advance_ascent();
				},
			)
			.await?,
		);
		let atlas = params
			.get("atlas")
			.and_then(|url| atlas_override(&location.href().ok()?, &url))
			.or_else(|| {
				document
					.query_selector("meta[name=atlas-base]")
					.ok()
					.flatten()?
					.get_attribute("content")
			})
			.ok_or("atlas base is missing")?;
		host.enable_atlas(&atlas);

		if width < 720.0 {
			quality.set_value("low");
			host.set_quality(Quality::Low);
		}

		let [update_time, update_quality] =
			install_frame_controls(&host, &time, &date, &quality, utc)?;
		status.set_text_content(None);
		let backend = match host.backend() {
			plumb_globe::web::Backend::BrowserWebGpu => "WebGPU",
			_ => "WebGL2",
		};
		document
			.document_element()
			.ok_or("document root unavailable")?
			.set_attribute("data-backend", backend)?;

		let mut controls = vec![update_time, update_quality];
		controls.extend(install_ground_controls(
			&host,
			[earlier, later],
			light,
			source,
			boundary,
		)?);
		controls.extend(install_place_controls(document, &host, &params)?);
		if preset.is_none() {
			controls.extend(install_overlays(document, &host)?);
		} else {
			element(document, "frame")?.set_attribute("hidden", "")?;
			element(document, "replay")?.set_attribute("hidden", "")?;
			element(document, "sample-label")?.set_attribute("hidden", "")?;
		}

		APP.with(|app| {
			*app.borrow_mut() = Some(Demo {
				host: Rc::clone(&host),
				playing_since: Cell::new(preset.is_none().then(js_sys::Date::now)),
				_controls: controls,
			});
		});

		load_assets(host, status, initial.position.altitude > 160_000.0);

		Ok(())
	}

	fn install_frame_controls(
		host: &Rc<WebGlobe>,
		time: &HtmlInputElement,
		date: &HtmlInputElement,
		quality: &HtmlSelectElement,
		utc: Element,
	) -> Result<[EventHandler; 2], JsValue> {
		let host_for_time = Rc::clone(host);
		let time_control = time.clone();
		let date_control = date.clone();
		let update_time = Closure::<dyn FnMut(Event)>::new(move |_| {
			let seconds = time_control.value_as_number();
			let midnight = date_control.value_as_number() / 1000.0;
			if !midnight.is_finite() {
				return;
			}
			utc.set_text_content(Some(&time_label(seconds)));
			host_for_time.set_time(midnight + seconds);
		});
		time.add_event_listener_with_callback("input", update_time.as_ref().unchecked_ref())?;
		date.add_event_listener_with_callback("input", update_time.as_ref().unchecked_ref())?;

		let host_for_quality = Rc::clone(host);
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
		Ok([update_time, update_quality])
	}

	fn load_assets(host: Rc<WebGlobe>, status: &Element, load_standard: bool) {
		let host_for_stars = Rc::clone(&host);
		wasm_bindgen_futures::spawn_local(async move {
			if let Err(failure) = host_for_stars.load_stars("globe/stars.bin").await {
				web_sys::console::warn_1(&failure);
			}
		});

		if !load_standard {
			return;
		}
		let status = status.clone();
		wasm_bindgen_futures::spawn_local(async move {
			match host.load_textures_bounded(STANDARD, 1024).await {
				Ok(()) => {
					let _ = status.set_attribute("data-textures", "standard");
				}
				Err(failure) => web_sys::console::warn_1(&failure),
			}
		});
	}

	fn preset_view(preset: &str) -> Option<Viewpoint> {
		let (latitude, longitude, altitude, heading, tilt) = match preset {
			"starbase" => (25.981, -97.176, 3_600.0, 0.0, 24.0),
			"rotterdam" => (51.908, 4.480, 1_800.0, 0.0, 36.0),
			"ben-nevis" => (56.780, -5.004, 3_000.0, 0.0, 28.0),
			"reim" => (31.40, 34.47, 2_000.0, 0.0, 0.0),
			"gulf" => (26.0, -97.0, 1_500_000.0, 0.0, 0.0),
			_ => return None,
		};
		Some(Viewpoint {
			position: Position::new(latitude, longitude, altitude),
			heading,
			tilt,
			field_of_view: 42.0,
		})
	}

	fn time_label(seconds: f64) -> String {
		let hours = seconds as u32 / 3600;
		let minutes = seconds as u32 % 3600 / 60;
		format!("{hours:02}:{minutes:02} UTC")
	}

	fn install_place_controls(
		document: &Document,
		host: &Rc<WebGlobe>,
		params: &web_sys::UrlSearchParams,
	) -> Result<[EventHandler; 3], JsValue> {
		let place: HtmlSelectElement = element(document, "place")?.dyn_into()?;
		let look: HtmlSelectElement = element(document, "look")?.dyn_into()?;
		let compare: HtmlInputElement = element(document, "compare")?.dyn_into()?;
		if let Some(value) = params.get("place") {
			place.set_value(&value);
		}
		if let Some(value) = params.get("look") {
			look.set_value(&value);
		}
		let style = |look: &HtmlSelectElement| {
			if look.value() == "sketch" {
				PlaceStyle::Sketch
			} else {
				PlaceStyle::Plain
			}
		};
		host.set_place_style(style(&look));
		let place_control = place.clone();
		let place_host = Rc::clone(host);
		let fly = Closure::<dyn FnMut(Event)>::new(move |_| {
			if let Some(view) = preset_view(&place_control.value()) {
				place_host.clear_overlays();
				place_host.fly_to(view, 1.0);
			}
		});
		let look_control = look.clone();
		let look_host = Rc::clone(host);
		let redraw = Closure::<dyn FnMut(Event)>::new(move |_| {
			look_host.set_place_style(style(&look_control));
		});
		let compare_control = compare.clone();
		let compare_host = Rc::clone(host);
		let changes = Closure::<dyn FnMut(Event)>::new(move |_| {
			let time = compare_control.value_as_number();
			compare_host.set_place_comparison(time.is_finite().then_some((time / 1000.0) as i64));
		});
		place.set_disabled(false);
		look.set_disabled(false);
		compare.set_disabled(false);
		place.add_event_listener_with_callback("change", fly.as_ref().unchecked_ref())?;
		look.add_event_listener_with_callback("change", redraw.as_ref().unchecked_ref())?;
		compare.add_event_listener_with_callback("input", changes.as_ref().unchecked_ref())?;
		Ok([fly, redraw, changes])
	}

	fn atlas_override(page: &str, supplied: &str) -> Option<String> {
		let page = web_sys::Url::new(page).ok()?;
		let target = web_sys::Url::new_with_base(supplied, &page.href()).ok()?;
		(super::atlas_origin_allowed(
			&target.protocol(),
			(&page.origin(), &page.hostname()),
			(&target.origin(), &target.hostname()),
		) && target.username().is_empty()
			&& target.password().is_empty()
			&& target.search().is_empty()
			&& target.hash().is_empty())
		.then(|| target.href())
	}

	fn update_place_readout(output: &Element, previous: &Cell<Option<PlaceCoverage>>) {
		let report = APP.with(|app| app.borrow().as_ref()?.host.centre_place_coverage());
		if previous.replace(report) == report {
			return;
		}
		let Some(report) = report else {
			output.set_text_content(None);
			return;
		};
		let mut message = match report.features {
			FeatureCoverage::Inactive => String::new(),
			FeatureCoverage::Loading => "Loading map survey…".to_owned(),
			FeatureCoverage::Failed => "Map survey request failed".to_owned(),
			FeatureCoverage::Unsurveyed => {
				"No completed map survey at this date and location".to_owned()
			}
			FeatureCoverage::Surveyed => {
				format!(
					"{} · edit history · {} estimated heights nearby",
					report.feature_attribution.unwrap_or_default(),
					report.estimated_buildings
				)
			}
		};
		if let Some([from, through]) = report.current_survey {
			let date = |seconds: i64| {
				let date = js_sys::Date::new(&JsValue::from_f64(seconds as f64 * 1000.0));
				if !date.get_time().is_finite() {
					return "date out of range".to_owned();
				}
				date.to_iso_string()
					.as_string()
					.unwrap_or_default()
					.chars()
					.take(10)
					.collect::<String>()
			};
			message.push_str(&format!(
				" · current survey {} to {}",
				date(from),
				date(through)
			));
		}
		if let Some(reference) = report.comparison_features {
			let condition = match (report.features, reference) {
				(FeatureCoverage::Surveyed, FeatureCoverage::Surveyed) => "Both dates surveyed",
				(FeatureCoverage::Unsurveyed, _) => "Selected date not surveyed",
				(_, FeatureCoverage::Unsurveyed) => "Reference date not surveyed",
				(_, FeatureCoverage::Failed) => "Reference date survey unavailable",
				(_, FeatureCoverage::Loading) => "Loading reference date survey…",
				_ => "Comparison coverage unavailable",
			};
			if !message.is_empty() {
				message.push_str(" · ");
			}
			message.push_str(condition);
		}
		if let Some(attribution) = report.terrain_attribution {
			message.push_str(" · ");
			message.push_str(attribution);
		}
		output.set_text_content(Some(&message));
	}

	fn install_ground_controls(
		host: &Rc<WebGlobe>,
		buttons: [Element; 2],
		light: HtmlSelectElement,
		source: HtmlSelectElement,
		boundary: HtmlInputElement,
	) -> Result<Vec<EventHandler>, JsValue> {
		let mut controls = Vec::new();
		for (button, later) in buttons.into_iter().zip([false, true]) {
			let host = Rc::clone(host);
			let step = Closure::<dyn FnMut(Event)>::new(move |_| {
				host.step_ground_photo(later);
			});
			button.add_event_listener_with_callback("click", step.as_ref().unchecked_ref())?;
			controls.push(step);
		}
		light.set_disabled(false);
		let control = light.clone();
		let lighting_host = Rc::clone(host);
		let lighting = Closure::<dyn FnMut(Event)>::new(move |_| {
			lighting_host.set_ground_lighting(if control.value() == "computed" {
				GroundLighting::ComputedShadows
			} else {
				GroundLighting::Photograph
			});
		});
		light.add_event_listener_with_callback("change", lighting.as_ref().unchecked_ref())?;
		controls.push(lighting);
		source.set_disabled(false);
		host.prefer_ground_mosaic(source.value() == "mosaic");
		let control = source.clone();
		let source_host = Rc::clone(host);
		let choose = Closure::<dyn FnMut(Event)>::new(move |_| {
			source_host.prefer_ground_mosaic(control.value() == "mosaic");
		});
		source.add_event_listener_with_callback("change", choose.as_ref().unchecked_ref())?;
		controls.push(choose);
		let checkbox = boundary.clone();
		let show = Closure::<dyn FnMut(Event)>::new(move |_| show_photo_extent(checkbox.checked()));
		boundary.add_event_listener_with_callback("change", show.as_ref().unchecked_ref())?;
		controls.push(show);
		Ok(controls)
	}

	fn show_photo_extent(visible: bool) {
		APP.with(|app| {
			let value = app.borrow();
			let Some(demo) = value.as_ref() else {
				return;
			};
			let report = demo.host.ground_readout();
			let Some(photo) = report.photograph.filter(|_| visible) else {
				demo.host.remove_overlay(GROUND_EXTENT_ID);
				return;
			};
			let [w, s, e, n] = photo.footprint().bounds;
			let points = [[w, s], [e, s], [e, n], [w, n], [w, s]]
				.map(|[lon, lat]| PathPoint::from(Position::new(lat, lon, 0.0)));
			let mut extent = Path::new(&points);
			extent.style.core = [250, 197, 105, 255];
			extent.style.width = 1.5;
			demo.host.set_path(GROUND_EXTENT_ID, extent);
		});
	}

	fn update_ground_readout(
		output: &Element,
		buttons: &[Element; 2],
		previous: &RefCell<Option<GroundReadout>>,
	) -> bool {
		let report = APP.with(|app| app.borrow().as_ref().map(|demo| demo.host.ground_readout()));
		if *previous.borrow() == report {
			return false;
		}
		let Some(report) = report else {
			return false;
		};
		let changed = previous
			.borrow()
			.as_ref()
			.and_then(|old| old.photograph.as_ref())
			!= report.photograph.as_ref();
		for (button, enabled) in buttons.iter().zip([report.previous, report.next]) {
			if enabled {
				let _ = button.remove_attribute("disabled");
			} else {
				let _ = button.set_attribute("disabled", "");
			}
		}
		let message = ground_label(&report);
		output.set_text_content(Some(&message));
		previous.replace(Some(report));
		changed
	}

	fn ground_label(report: &GroundReadout) -> String {
		let Some(photo) = report.photograph.as_ref() else {
			return if report.loading {
				"Loading dated ground photograph…"
			} else if report.failed {
				"Ground photograph request failed"
			} else {
				"No collected ground photograph at this centre and scale"
			}
			.to_owned();
		};
		let iso = iso_time(photo.captured);
		let date = if let Some(end) = photo.capture_through {
			let through = iso_time(end);
			format!(
				"{} mosaic · published window {} to {} · exact flight dates unknown",
				iso.get(..4).unwrap_or(&iso),
				iso.get(..10).unwrap_or(&iso),
				through.get(..10).unwrap_or(&through),
			)
		} else if photo.date_only {
			format!(
				"{} · time of day unavailable",
				iso.get(..10).unwrap_or(&iso)
			)
		} else {
			format!("{} UTC", iso.get(..19).unwrap_or(&iso).replace('T', " "))
		};
		let elapsed = photo.captured - report.selected_seconds;
		let minutes = elapsed.abs() / 60;
		let offset = if let Some(end) = photo.capture_through {
			let seconds = report.selected_seconds;
			let nearest = seconds.clamp(photo.captured, end);
			if nearest == seconds {
				"Selected date lies in the published window".to_owned()
			} else {
				format!(
					"{} days from the published window",
					seconds.abs_diff(nearest).div_ceil(86_400)
				)
			}
		} else if photo.date_only {
			format!(
				"{} days from selected date",
				(photo.captured.div_euclid(86_400) - report.selected_seconds.div_euclid(86_400))
					.abs()
			)
		} else if elapsed == 0 {
			"At selected second".to_owned()
		} else {
			let direction = if elapsed < 0 { "before" } else { "after" };
			format!(
				"{}d {}h {}m {direction} selected moment",
				minutes / 1440,
				minutes % 1440 / 60,
				minutes % 60
			)
		};
		let cutout = |metres: f32, cloud: Option<f32>| {
			let cloud = cloud.map_or_else(
				|| "cloud unknown".to_owned(),
				|value| format!("{value:.1}% cloud"),
			);
			format!("{metres:.1} m/px, {cloud}")
		};
		let detail = cutout(photo.detail.metres_per_pixel, photo.cloud_percent);
		let delivered = photo.overview.as_ref().map_or(detail.clone(), |overview| {
			format!(
				"detail {detail} · overview {}",
				cutout(overview.metres_per_pixel, photo.overview_cloud_percent)
			)
		});
		let pending = if report.loading {
			" · loading another capture"
		} else if report.failed {
			" · requested capture unavailable"
		} else {
			""
		};
		let lighting = match report.lighting {
			GroundLighting::Photograph => {
				"As photographed · surrounding imagery uses its acquisition light"
			}
			GroundLighting::ComputedShadows => {
				"Estimated light for selected UTC · cyan hatch marks predicted shadows · photograph retains its own shadows"
			}
		};
		let label = if report.displayed_metres.is_some() {
			"Ground photo"
		} else {
			"Collected photo below 95 km"
		};
		let context = if report.displayed_metres.is_some() {
			" · edges blend into separately acquired satellite imagery (see imagery date)"
		} else {
			""
		};
		format!(
			"{label} · {} · {date} · {delivered} · {} m native · {offset} · {} · {lighting}{context}{pending}",
			photo.source, photo.native_metres, photo.credit
		)
	}

	fn iso_time(seconds: i64) -> String {
		js_sys::Date::new(&JsValue::from_f64(seconds as f64 * 1000.0))
			.to_iso_string()
			.as_string()
			.unwrap_or_default()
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
					"Globe context · {instrument} {} · local satellite overpasses{fallback}",
					observation.date
				)
			}
			Some(ImagerySource::BlueMarble) => {
				"Globe context · Blue Marble cloud-free fallback".into()
			}
			Some(ImagerySource::BlackMarble { observation, .. }) => {
				format!(
					"Globe context · Black Marble {} night-light composite",
					observation.date.year()
				)
			}
			Some(ImagerySource::NightComposite) => {
				"Globe context · 2016 VIIRS night-light composite".into()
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

#[cfg(any(target_arch = "wasm32", test))]
fn atlas_origin_allowed(
	protocol: &str,
	(page_origin, page_host): (&str, &str),
	(target_origin, target_host): (&str, &str),
) -> bool {
	let loopback = |host| matches!(host, "localhost" | "127.0.0.1" | "[::1]");
	matches!(protocol, "http:" | "https:")
		&& (target_origin == page_origin || (loopback(page_host) && loopback(target_host)))
}

#[cfg(test)]
mod tests {
	use super::atlas_origin_allowed;

	#[test]
	fn atlas_override_cannot_send_requests_to_a_third_party() {
		let deployed = ("https://maps.example", "maps.example");
		let local = ("http://localhost:8000", "localhost");
		let atlas = ("http://127.0.0.1:9000", "127.0.0.1");
		assert!(atlas_origin_allowed("https:", deployed, deployed));
		assert!(atlas_origin_allowed("http:", local, atlas));
		assert!(!atlas_origin_allowed("http:", deployed, atlas));
		assert!(!atlas_origin_allowed(
			"https:",
			deployed,
			("https://unknown.example", "unknown.example")
		));
		assert!(!atlas_origin_allowed("file:", deployed, deployed));
	}
}
