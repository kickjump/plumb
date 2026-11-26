//! Browser canvas integration. Dropping the host cancels its frame and event subscriptions.

use std::cell::RefCell;
use std::rc::Rc;

use glam::DVec2;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use web_sys::Event;
use web_sys::EventTarget;
use web_sys::HtmlCanvasElement;
use web_sys::HtmlElement;
use web_sys::ImageBitmap;
use web_sys::ImageBitmapOptions;
use web_sys::PointerEvent;
use web_sys::Response;
use web_sys::WheelEvent;
use web_sys::Window;
/// Graphics backend used by the browser host.
pub use wgpu::Backend;

use crate::Camera;
use crate::Dot;
use crate::Globe;
use crate::ImagerySource;
use crate::Input;
use crate::Insets;
use crate::OverlayHit;
use crate::OverlayId;
use crate::Path;
use crate::PathPoint;
use crate::Position;
use crate::Quality;
use crate::Ring;
use crate::TextureSet;
use crate::Viewpoint;
use crate::render::image_texture;
use crate::web_anchors::Anchors;
pub use crate::web_ground::GroundCaptureMark;
use crate::web_ground::GroundDownloads;
pub use crate::web_ground::GroundReadout;
use crate::web_imagery::Downloads;
use crate::web_imagery::{self};
use crate::web_places::PlaceDownloads;

/// URLs for one equirectangular texture tier.
#[derive(Clone, Copy)]
pub struct TextureUrls<'a> {
	/// sRGB day albedo image.
	pub day: &'a str,
	/// Grayscale night light intensity.
	pub night: &'a str,
	/// Linear RG normal and blue water coverage.
	pub surface: &'a str,
}

/// Timing observed by the browser's main thread.
#[derive(Clone, Copy, Debug)]
pub struct FrameTiming {
	/// Time spent submitting and presenting the frame on the main thread.
	pub submit_ms: f64,
	/// Browser animation frame interval during active motion, when available.
	pub interval_ms: Option<f64>,
}

/// Alignment of a positioned HTML element relative to its projected point.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum AnchorAlignment {
	/// Aligns the element's centre to the point.
	#[default]
	Centre,
	/// Aligns the bottom centre of the element to the point.
	Above,
}

/// Positioning options for an HTML anchor.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AnchorOptions {
	/// Alignment relative to the projected point.
	pub alignment: AnchorAlignment,
	/// Offset in CSS pixels, positive to the right and down.
	pub offset: [f64; 2],
}

/// A draw-on-demand globe attached to an HTML canvas.
pub struct WebGlobe {
	inner: Rc<RefCell<State>>,
	_listeners: Vec<Listener>,
	_observer: ResizeObserver,
}

pub(crate) struct State {
	gpu: CanvasGpu,
	pub(crate) globe: Globe,
	pub(crate) window: Window,
	pub(crate) downloads: Downloads,
	pub(crate) atlas_base: Option<String>,
	pub(crate) place_downloads: PlaceDownloads,
	pub(crate) ground_downloads: GroundDownloads,
	canvas: HtmlCanvasElement,
	anchors: Anchors,
	css_per_pixel: DVec2,
	insets: Insets,
	pointers: [Option<Pointer>; 2],
	pending: Option<i32>,
	last_frame: Option<f64>,
	frame: Option<Closure<dyn FnMut(f64)>>,
	dpr: Option<Listener>,
	configured: bool,
	stopped: bool,
}

#[derive(Clone, Copy)]
struct Pointer {
	id: i32,
	pixel: DVec2,
	moved_at: f64,
}

struct CanvasGpu {
	instance: wgpu::Instance,
	surface: wgpu::Surface<'static>,
	config: wgpu::SurfaceConfiguration,
	device: wgpu::Device,
	queue: wgpu::Queue,
	backend: wgpu::Backend,
}

impl WebGlobe {
	/// Attaches to a CSS-sized canvas and loads its first texture set.
	///
	/// # Errors
	///
	/// Returns a browser error on unsupported graphics, invalid texture URLs,
	/// or failed browser event registration.
	pub async fn attach(
		canvas: HtmlCanvasElement,
		textures: TextureUrls<'_>,
		initial: Viewpoint,
		unix_seconds: f64,
		on_frame: impl Fn(FrameTiming) + 'static,
	) -> Result<Self, JsValue> {
		let window = web_sys::window().ok_or_else(|| error("no browser window"))?;
		let gpu = CanvasGpu::open(&canvas).await?;
		let textures = load(&window, &gpu.device, &gpu.queue, textures, u32::MAX).await?;
		let camera = Camera::new(initial, 1, 1);
		let globe = Globe::new(
			&gpu.device,
			&gpu.queue,
			gpu.config.format,
			camera,
			unix_seconds,
			&textures,
		);

		let state = Rc::new(RefCell::new(State {
			gpu,
			globe,
			window,
			downloads: Downloads::default(),
			atlas_base: None,
			place_downloads: PlaceDownloads::default(),
			ground_downloads: GroundDownloads::default(),
			canvas,
			anchors: Anchors::default(),
			css_per_pixel: DVec2::ONE,
			insets: Insets::default(),
			pointers: [None; 2],
			pending: None,
			last_frame: None,
			frame: None,
			dpr: None,
			configured: false,
			stopped: false,
		}));
		let weak = Rc::downgrade(&state);
		state.borrow_mut().frame = Some(Closure::new(move |now| {
			let timing = weak.upgrade().and_then(|state| {
				state.borrow_mut().advance(now);
				web_imagery::pump(&state);
				crate::web_places::pump(&state);
				crate::web_ground::pump(&state);
				state.borrow_mut().draw(now)
			});
			if let Some(timing) = timing {
				on_frame(timing);
			}
		}));

		let listeners = controls(&state)?;
		let observer = ResizeObserver::new(&state)?;
		watch_dpr(&state);
		state.borrow_mut().resize();
		Ok(Self {
			_listeners: listeners,
			_observer: observer,
			inner: state,
		})
	}

	/// Returns the selected wgpu backend.
	pub fn backend(&self) -> wgpu::Backend {
		self.inner.borrow().gpu.backend
	}

	/// Changes the UTC illumination in Unix seconds.
	pub fn set_time(&self, unix_seconds: f64) {
		let mut state = self.inner.borrow_mut();
		state.ground_downloads.unpin();
		state.globe.set_time(unix_seconds);
		state.request_frame();
	}

	/// Starts streaming public, dated NASA imagery for the current camera and date.
	/// Returns false when the adapter cannot hold the atlas.
	pub fn enable_imagery(&self) -> bool {
		self.update(Globe::enable_imagery)
	}

	/// Streams terrain, dated features and imagery through the given atlas service
	/// base URL, including its mount path. Returns whether imagery could be enabled.
	pub fn enable_atlas(&self, atlas_base: &str) -> bool {
		let mut inner = self.inner.borrow_mut();
		if inner.atlas_base.as_deref() != Some(atlas_base) {
			inner.downloads = Downloads::default();
			inner.place_downloads = PlaceDownloads::default();
			inner.ground_downloads = GroundDownloads::default();
			inner.globe.reset_atlas();
			inner.atlas_base = Some(atlas_base.to_owned());
		}
		inner.globe.enable_places();
		let imagery = inner.globe.enable_compact_imagery();
		inner.request_frame();
		imagery
	}

	/// Limits zoom using the loaded ground data, or the bundled imagery's nominal
	/// metres per texel while finer data is unavailable.
	pub fn limit_zoom_to_resolution(&self, bundled_metres_per_texel: f64) {
		self.update(|globe| globe.set_bundled_metres(bundled_metres_per_texel));
	}

	/// Returns the current loaded-data altitude floor in metres.
	pub fn minimum_altitude(&self) -> f64 {
		self.inner.borrow().globe.camera().minimum_altitude()
	}

	/// Returns the camera position, including its current ellipsoidal altitude.
	pub fn camera_position(&self) -> Position {
		self.inner.borrow().globe.camera().position()
	}

	/// Enables the capture timeline, the investigation-day background and paper shadow hatch.
	pub fn use_ground_capture_timeline(&self) {
		let mut state = self.inner.borrow_mut();
		state.ground_downloads.timeline = true;
		state.globe.use_paper_ground();
		state.request_frame();
	}

	/// Returns the surface point at the centre of the uncovered viewport.
	pub fn ground_focus_position(&self) -> Position {
		crate::web_ground::centre(&self.inner.borrow())
	}

	/// Reports the dated photograph visible at the centre and available capture steps.
	pub fn ground_readout(&self) -> GroundReadout {
		let state = self.inner.borrow();
		let mut readout = state.ground_downloads.readout(
			crate::web_ground::centre(&state),
			state.globe.selected_seconds(),
			state.globe.camera().position().altitude,
			state.globe.context_photo(),
			state.globe.ground_lighting(),
		);
		if state.ground_downloads.timeline
			&& readout.displayed_metres.is_some()
			&& let Some(photo) = &readout.photograph
		{
			let camera = state.globe.camera();
			let (start, end) = camera.view_bounds();
			readout.surrounding_imagery = [
				start,
				DVec2::new(end.x, start.y),
				DVec2::new(start.x, end.y),
				end,
			]
			.into_iter()
			.filter_map(|pixel| camera.unproject(pixel))
			.find(|point| {
				!photo
					.footprint()
					.contains(point.latitude, crate::ground::wrap(point.longitude))
			})
			.map(|point| state.globe.imagery_at(point));
		}
		readout
	}

	/// Moves to the previous or next photograph while preserving the investigation minute.
	pub fn step_ground_photo(&self, later: bool) -> bool {
		let mut state = self.inner.borrow_mut();
		let centre = crate::web_ground::centre(&state);
		let base = state
			.globe
			.ground_photo()
			.map_or(state.globe.selected_seconds(), |photo| photo.captured);
		let changed = state.ground_downloads.step(centre, base, later);
		if changed {
			state.globe.camera_mut().invalidate();
			state.request_frame();
		}
		changed
	}

	/// Switches between photograph lighting and an overlay of calculated shadow predictions.
	pub fn set_ground_lighting(&self, lighting: crate::GroundLighting) {
		self.update(|globe| globe.set_ground_lighting(lighting));
	}

	/// Prefers a sharper aerial mosaic with an uncertain date over a dated acquisition.
	pub fn prefer_ground_mosaic(&self, prefer: bool) {
		let mut state = self.inner.borrow_mut();
		state.ground_downloads.prefer_mosaic(prefer);
		state.globe.camera_mut().invalidate();
		state.request_frame();
	}

	/// Retries failed terrain, feature and ground photo downloads.
	pub fn retry_failed_place_tiles(&self) {
		let mut state = self.inner.borrow_mut();
		state.ground_downloads.retry();
		state.globe.retry_failed_place_tiles();
		state.request_frame();
	}

	/// Sets the near-field surface and building materials.
	pub fn set_place_style(&self, style: crate::PlaceStyle) {
		self.update(|globe| globe.set_place_style(style));
	}

	/// Highlights added and removed map features relative to a UTC Unix second.
	pub fn set_place_comparison(&self, reference_unix_second: Option<i64>) {
		self.update(|globe| globe.set_place_comparison(reference_unix_second));
	}

	/// Returns the atlas survey and provenance at a visible surface position.
	pub fn place_coverage_at(&self, position: Position) -> crate::PlaceCoverage {
		self.inner.borrow().globe.place_coverage_at(position)
	}

	/// Returns the tallest active building extrusion containing the map point.
	pub fn place_height_at(&self, position: Position) -> Option<crate::PlaceHeight> {
		self.inner.borrow().globe.place_height_at(position)
	}

	/// Returns the atlas survey and provenance beneath the middle of the canvas.
	pub fn centre_place_coverage(&self) -> Option<crate::PlaceCoverage> {
		let inner = self.inner.borrow();
		let camera = inner.globe.camera();
		camera
			.unproject(camera.focus_pixel())
			.map(|position| inner.globe.place_coverage_at(position))
	}

	/// Returns the primary imagery source at the centre of the canvas.
	pub fn centre_imagery(&self) -> Option<ImagerySource> {
		let inner = self.inner.borrow();
		let camera = inner.globe.camera();
		camera
			.unproject(camera.focus_pixel())
			.map(|position| inner.globe.imagery_at(position))
	}

	/// Returns the primary imagery source at a WGS84 coordinate.
	pub fn imagery_at(&self, position: Position) -> ImagerySource {
		self.inner.borrow().globe.imagery_at(position)
	}

	/// Changes runtime quality.
	pub fn set_quality(&self, quality: Quality) {
		self.update(|globe| globe.set_quality(quality));
	}

	/// Flies to a new viewpoint.
	pub fn fly_to(&self, viewpoint: Viewpoint, seconds: f64) {
		self.update(|globe| globe.camera_mut().fly_to(viewpoint, seconds));
	}

	/// Sets the CSS-pixel insets used by the camera projection and flights.
	pub fn set_insets(&self, insets: Insets) {
		let mut state = self.inner.borrow_mut();
		state.insets = insets;
		state.apply_insets();
		state.request_frame();
	}

	/// Fits the positions inside the uncovered viewport. Returns false for
	/// an empty or invalid set.
	pub fn frame_positions(&self, positions: &[Position], seconds: f64) -> bool {
		self.update(|globe| globe.camera_mut().frame_positions(positions, seconds))
	}

	/// Inserts or replaces a path. Stroke widths are in CSS pixels.
	pub fn set_path(&self, id: OverlayId, path: Path<'_>) {
		self.update(|globe| globe.set_path(id, path));
	}

	/// Replaces one path's points, preserving its appearance and reveal.
	pub fn set_path_points(&self, id: OverlayId, points: &[PathPoint]) -> bool {
		self.update(|globe| globe.set_path_points(id, points))
	}

	/// Changes one path's reveal.
	pub fn set_path_reveal(&self, id: OverlayId, reveal: f64) -> bool {
		self.update(|globe| globe.set_path_reveal(id, reveal))
	}

	/// Inserts or replaces a ring. Stroke widths are in CSS pixels.
	pub fn set_ring(&self, id: OverlayId, ring: Ring) {
		self.update(|globe| globe.set_ring(id, ring));
	}

	/// Inserts or replaces a dot. Its diameter and ring thickness are in CSS pixels.
	pub fn set_dot(&self, id: OverlayId, dot: Dot) {
		self.update(|globe| globe.set_dot(id, dot));
	}

	/// Removes an overlay and returns whether it existed.
	pub fn remove_overlay(&self, id: OverlayId) -> bool {
		self.update(|globe| globe.remove_overlay(id))
	}

	/// Removes all paths, rings and dots.
	pub fn clear_overlays(&self) {
		self.update(Globe::clear_overlays);
	}

	/// Picks the nearest visible overlay. The point is relative to the canvas
	/// origin, and all input and output distances are in CSS pixels.
	pub fn pick_overlay(&self, pixel: [f64; 2], radius: f64) -> Option<OverlayHit> {
		let mut state = self.inner.borrow_mut();
		let scale = state.css_per_pixel;
		let mut hit = state
			.globe
			.pick_overlay(DVec2::from_array(pixel) / scale, radius / scale.y)?;
		hit.distance *= scale.y;
		Some(hit)
	}

	/// Attaches an app-owned element. Give it absolute positioning at `top: 0`
	/// and `left: 0` in a layer that shares the canvas's origin. The host
	/// manages its inline transform and visibility until removal or drop.
	pub fn set_anchor(
		&self,
		id: u32,
		element: &HtmlElement,
		position: Position,
		options: AnchorOptions,
	) {
		let mut state = self.inner.borrow_mut();
		state.anchors.insert(id, element, position, options);
		state.globe.camera_mut().invalidate();
		state.request_frame();
	}

	/// Moves or changes an existing HTML anchor. Returns false for an absent id.
	pub fn update_anchor(&self, id: u32, position: Position, options: AnchorOptions) -> bool {
		let mut state = self.inner.borrow_mut();
		if !state.anchors.update(id, position, options) {
			return false;
		}
		state.globe.camera_mut().invalidate();
		state.request_frame();
		true
	}

	/// Detaches an anchor and restores the inline transform and visibility.
	pub fn remove_anchor(&self, id: u32) -> bool {
		self.inner.borrow_mut().anchors.remove(id)
	}

	/// Loads another tier with the browser's image decoder and replaces the entire set.
	///
	/// # Errors
	///
	/// Returns an error for failed requests or image decoding.
	pub async fn load_textures(&self, urls: TextureUrls<'_>) -> Result<(), JsValue> {
		self.load_textures_bounded(urls, u32::MAX).await
	}

	/// Loads a texture tier with each dimension limited to the supplied edge.
	///
	/// # Errors
	/// Returns an error for failed requests or image decoding.
	pub async fn load_textures_bounded(
		&self,
		urls: TextureUrls<'_>,
		edge: u32,
	) -> Result<(), JsValue> {
		let (window, device, queue) = {
			let state = self.inner.borrow();
			(
				state.window.clone(),
				state.gpu.device.clone(),
				state.gpu.queue.clone(),
			)
		};
		let textures = load(&window, &device, &queue, urls, edge.max(1)).await?;
		self.update(|globe| globe.set_textures(&textures));
		Ok(())
	}

	/// Loads the generated bright-star catalogue and requests a new frame.
	///
	/// # Errors
	///
	/// Returns an error if the request fails or the binary records are invalid.
	pub async fn load_stars(&self, url: &str) -> Result<(), JsValue> {
		let fetch = self.inner.borrow().window.fetch_with_str(url);
		let response: Response = JsFuture::from(fetch).await?.dyn_into()?;

		if !response.ok() {
			return Err(error(format!(
				"{} returned HTTP {}",
				response.url(),
				response.status()
			)));
		}

		let buffer = JsFuture::from(response.array_buffer()?).await?;
		let catalogue = js_sys::Uint8Array::new(&buffer).to_vec();
		let mut state = self.inner.borrow_mut();
		state.globe.set_star_catalogue(&catalogue).map_err(error)?;
		state.request_frame();
		Ok(())
	}

	fn update<T>(&self, apply: impl FnOnce(&mut Globe) -> T) -> T {
		let mut state = self.inner.borrow_mut();
		let result = apply(&mut state.globe);
		state.request_frame();
		result
	}
}

impl Drop for WebGlobe {
	fn drop(&mut self) {
		let mut state = self.inner.borrow_mut();

		if let Some(id) = state.pending.take() {
			let _ = state.window.cancel_animation_frame(id);
		}
	}
}

impl CanvasGpu {
	async fn open(canvas: &HtmlCanvasElement) -> Result<Self, JsValue> {
		let instance = instance(wgpu::Backends::BROWSER_WEBGPU);

		// A canvas cannot switch context types. Probe WebGPU before claiming it.
		if let Ok(adapter) = instance
			.request_adapter(&wgpu::RequestAdapterOptions::default())
			.await
			&& let Ok((device, queue)) = request_device(&adapter).await
		{
			let surface = instance
				.create_surface(wgpu::SurfaceTarget::Canvas(canvas.clone()))
				.map_err(error)?;
			return Self::new(instance, surface, &adapter, device, queue);
		}

		#[cfg(feature = "webgl")]
		{
			let instance = instance_for_webgl();
			let surface = instance
				.create_surface(wgpu::SurfaceTarget::Canvas(canvas.clone()))
				.map_err(error)?;
			let adapter = instance
				.request_adapter(&wgpu::RequestAdapterOptions {
					compatible_surface: Some(&surface),
					..wgpu::RequestAdapterOptions::default()
				})
				.await
				.map_err(error)?;
			let (device, queue) = request_device(&adapter).await.map_err(error)?;
			Self::new(instance, surface, &adapter, device, queue)
		}

		#[cfg(not(feature = "webgl"))]
		Err(error("WebGPU is unavailable"))
	}

	fn new(
		instance: wgpu::Instance,
		surface: wgpu::Surface<'static>,
		adapter: &wgpu::Adapter,
		device: wgpu::Device,
		queue: wgpu::Queue,
	) -> Result<Self, JsValue> {
		let config = surface
			.get_default_config(adapter, 1, 1)
			.ok_or_else(|| error("canvas format unavailable"))?;
		let backend = adapter.get_info().backend;
		Ok(Self {
			instance,
			surface,
			config,
			device,
			queue,
			backend,
		})
	}

	fn configure(&self) {
		self.surface.configure(&self.device, &self.config);
	}
}

impl State {
	pub(crate) fn request_frame(&mut self) {
		if self.stopped || self.pending.is_some() || !self.globe.needs_frame() {
			return;
		}

		if let Some(frame) = &self.frame {
			match self
				.window
				.request_animation_frame(frame.as_ref().unchecked_ref())
			{
				Ok(id) => self.pending = Some(id),
				Err(failure) => web_sys::console::error_1(&failure),
			}
		}
	}

	fn advance(&mut self, now: f64) {
		let seconds = self.last_frame.map_or(0.0, |then| now - then).min(50.0) / 1000.0;
		self.globe.camera_mut().advance(seconds);
		self.globe.advance_places(seconds);
	}

	fn draw(&mut self, now: f64) -> Option<FrameTiming> {
		self.pending = None;
		let interval = self.last_frame.replace(now).map(|then| now - then);
		let start = self.window.performance().map_or(now, |clock| clock.now());

		let timing = match self.gpu.surface.get_current_texture() {
			wgpu::CurrentSurfaceTexture::Success(frame) => {
				Some(self.present(frame, start, interval))
			}
			wgpu::CurrentSurfaceTexture::Suboptimal(frame) => {
				let timing = self.present(frame, start, interval);
				self.gpu.configure();
				Some(timing)
			}
			wgpu::CurrentSurfaceTexture::Timeout => None,
			wgpu::CurrentSurfaceTexture::Occluded => {
				self.last_frame = None;
				return None;
			}
			wgpu::CurrentSurfaceTexture::Outdated => {
				self.gpu.configure();
				None
			}
			wgpu::CurrentSurfaceTexture::Lost => {
				self.recreate_surface();
				None
			}
			wgpu::CurrentSurfaceTexture::Validation => {
				self.stop(&error("globe surface validation failed"));
				None
			}
		};

		self.request_frame();

		if self.pending.is_none() {
			self.last_frame = None;
		}

		timing
	}

	fn present(
		&mut self,
		frame: wgpu::SurfaceTexture,
		start: f64,
		interval: Option<f64>,
	) -> FrameTiming {
		let target = frame
			.texture
			.create_view(&wgpu::TextureViewDescriptor::default());
		self.globe.draw(&target);
		self.anchors
			.project(self.globe.camera(), self.css_per_pixel);
		self.gpu.queue.present(frame);
		let end = self.window.performance().map_or(start, |clock| clock.now());
		FrameTiming {
			submit_ms: end - start,
			interval_ms: interval,
		}
	}

	fn recreate_surface(&mut self) {
		match self
			.gpu
			.instance
			.create_surface(wgpu::SurfaceTarget::Canvas(self.canvas.clone()))
		{
			Ok(surface) => {
				self.gpu.surface = surface;
				self.gpu.configure();
			}
			Err(failure) => self.stop(&error(failure)),
		}
	}

	fn stop(&mut self, failure: &JsValue) {
		self.stopped = true;
		web_sys::console::error_1(failure);
	}

	fn resize(&mut self) {
		let bounds = self.canvas.get_bounding_client_rect();
		let multiplier = self.window.device_pixel_ratio();
		let max = f64::from(self.gpu.device.limits().max_texture_dimension_2d);
		let ratio = multiplier.min(max / bounds.width().max(bounds.height()).max(1.0));
		let width = (bounds.width() * ratio).round().max(1.0) as u32;
		let height = (bounds.height() * ratio).round().max(1.0) as u32;
		self.css_per_pixel = DVec2::new(
			bounds.width().max(1.0) / f64::from(width),
			bounds.height().max(1.0) / f64::from(height),
		);
		self.globe.overlays.pixel_scale = self.css_per_pixel.y.recip();
		self.apply_insets();

		if !self.configured || (width, height) != (self.gpu.config.width, self.gpu.config.height) {
			self.canvas.set_width(width);
			self.canvas.set_height(height);
			self.gpu.config.width = width;
			self.gpu.config.height = height;
			self.gpu.configure();
			self.configured = true;
			self.pointers = [None; 2];
			self.globe.camera_mut().resize(width, height);
		}

		self.globe.camera_mut().invalidate();
		self.request_frame();
	}

	fn apply_insets(&mut self) {
		let scale = self.css_per_pixel;
		self.globe.camera_mut().set_insets(Insets {
			left: self.insets.left / scale.x,
			top: self.insets.top / scale.y,
			right: self.insets.right / scale.x,
			bottom: self.insets.bottom / scale.y,
		});
	}

	fn pixel(&self, x: i32, y: i32) -> DVec2 {
		let bounds = self.canvas.get_bounding_client_rect();
		DVec2::new(
			(f64::from(x) - bounds.left()) * f64::from(self.canvas.width())
				/ bounds.width().max(1.0),
			(f64::from(y) - bounds.top()) * f64::from(self.canvas.height())
				/ bounds.height().max(1.0),
		)
	}

	fn pointer(&mut self, kind: &str, event: &PointerEvent) {
		let id = event.pointer_id();
		let current = Pointer {
			id,
			pixel: self.pixel(event.client_x(), event.client_y()),
			moved_at: event.time_stamp(),
		};

		match kind {
			"pointerdown" if event.button() == 0 => {
				if let Some(slot) = self.pointers.iter_mut().find(|slot| slot.is_none()) {
					*slot = Some(current);
					let _ = self.canvas.set_pointer_capture(id);
					let input = if self.pointers[1].is_some() {
						Input::Cancel
					} else {
						Input::PointerDown(current.pixel)
					};
					self.globe.camera_mut().input(input);
				}
			}
			"pointermove" => self.move_pointer(current),
			"pointerup" | "pointercancel" | "lostpointercapture" => {
				self.release_pointer(current, kind != "pointerup");
			}
			_ => {}
		}

		self.request_frame();
	}

	fn move_pointer(&mut self, current: Pointer) {
		let Some(index) = self
			.pointers
			.iter()
			.position(|slot| slot.is_some_and(|point| point.id == current.id))
		else {
			return;
		};
		let Some(previous) = self.pointers[index].replace(current) else {
			return;
		};

		let input = if let Some(other) = self.pointers[1 - index] {
			let distance = (previous.pixel - other.pixel).length();
			Input::Pinch {
				from: 0.5 * (previous.pixel + other.pixel),
				to: 0.5 * (current.pixel + other.pixel),
				spread: (current.pixel - other.pixel).length().max(1.0) / distance.max(1.0),
			}
		} else {
			Input::PointerMove {
				pixel: current.pixel,
				seconds: (current.moved_at - previous.moved_at) / 1000.0,
			}
		};

		self.globe.camera_mut().input(input);
	}

	fn release_pointer(&mut self, current: Pointer, cancel: bool) {
		let Some(index) = self
			.pointers
			.iter()
			.position(|slot| slot.is_some_and(|point| point.id == current.id))
		else {
			return;
		};
		let previous = self.pointers[index].take();
		self.pointers.swap(0, 1 - index);

		let input = if let Some(active) = self.pointers[0] {
			Input::PointerDown(active.pixel)
		} else if cancel || previous.is_some_and(|point| current.moved_at - point.moved_at > 80.0) {
			Input::Cancel
		} else {
			Input::PointerUp
		};

		self.globe.camera_mut().input(input);
	}

	fn wheel(&mut self, event: &WheelEvent) {
		event.prevent_default();
		let pixel = self.pixel(event.client_x(), event.client_y());
		let unit = match event.delta_mode() {
			WheelEvent::DOM_DELTA_LINE => 16.0,
			WheelEvent::DOM_DELTA_PAGE => f64::from(self.canvas.client_height()),
			_ => 1.0,
		};
		self.pointers = [None; 2];
		self.globe.camera_mut().input(Input::Wheel {
			pixel,
			delta: event.delta_y() * unit / 420.0,
		});
		self.request_frame();
	}
}

fn controls(state: &Rc<RefCell<State>>) -> Result<Vec<Listener>, JsValue> {
	let target = EventTarget::from(state.borrow().canvas.clone());
	let window = EventTarget::from(state.borrow().window.clone());
	state
		.borrow()
		.canvas
		.style()
		.set_property("touch-action", "none")?;
	let mut listeners = Vec::with_capacity(9);

	for kind in [
		"pointerdown",
		"pointermove",
		"pointerup",
		"pointercancel",
		"lostpointercapture",
	] {
		let weak = Rc::downgrade(state);
		listeners.push(Listener::new(target.clone(), kind, true, move |event| {
			if let Some(state) = weak.upgrade() {
				state.borrow_mut().pointer(kind, event.unchecked_ref());
			}
		})?);
	}

	let weak = Rc::downgrade(state);
	listeners.push(Listener::new(target, "wheel", false, move |event| {
		if let Some(state) = weak.upgrade() {
			state.borrow_mut().wheel(event.unchecked_ref());
		}
	})?);

	for kind in ["resize", "pageshow"] {
		let weak = Rc::downgrade(state);
		listeners.push(Listener::new(window.clone(), kind, true, move |_| {
			if let Some(state) = weak.upgrade() {
				state.borrow_mut().resize();
			}
		})?);
	}

	if let Some(document) = state.borrow().window.document() {
		let weak = Rc::downgrade(state);
		listeners.push(Listener::new(
			document.into(),
			"visibilitychange",
			true,
			move |_| {
				if let Some(state) = weak.upgrade() {
					state.borrow_mut().request_frame();
				}
			},
		)?);
	}

	Ok(listeners)
}

fn watch_dpr(state: &Rc<RefCell<State>>) {
	let window = state.borrow().window.clone();
	let query = format!("(resolution: {}dppx)", window.device_pixel_ratio());
	let Ok(Some(media)) = window.match_media(&query) else {
		return;
	};
	let weak = Rc::downgrade(state);
	let watcher = Listener::new(media.into(), "change", true, move |_| {
		if let Some(state) = weak.upgrade() {
			state.borrow_mut().resize();
			let weak = Rc::downgrade(&state);
			wasm_bindgen_futures::spawn_local(async move {
				if let Some(state) = weak.upgrade() {
					watch_dpr(&state);
				}
			});
		}
	});
	state.borrow_mut().dpr = watcher.ok();
}

struct Listener {
	target: EventTarget,
	kind: &'static str,
	callback: Closure<dyn FnMut(Event)>,
}

impl Listener {
	fn new(
		target: EventTarget,
		kind: &'static str,
		passive: bool,
		callback: impl FnMut(Event) + 'static,
	) -> Result<Self, JsValue> {
		let callback = Closure::new(callback);
		let options = web_sys::AddEventListenerOptions::new();
		options.set_passive(passive);
		target.add_event_listener_with_callback_and_add_event_listener_options(
			kind,
			callback.as_ref().unchecked_ref(),
			&options,
		)?;
		Ok(Self {
			target,
			kind,
			callback,
		})
	}
}

impl Drop for Listener {
	fn drop(&mut self) {
		let _ = self
			.target
			.remove_event_listener_with_callback(self.kind, self.callback.as_ref().unchecked_ref());
	}
}

struct ResizeObserver {
	observer: web_sys::ResizeObserver,
	_callback: Closure<dyn FnMut()>,
}

impl ResizeObserver {
	fn new(state: &Rc<RefCell<State>>) -> Result<Self, JsValue> {
		let weak = Rc::downgrade(state);
		let callback = Closure::new(move || {
			if let Some(state) = weak.upgrade() {
				state.borrow_mut().resize();
			}
		});
		let observer = web_sys::ResizeObserver::new(callback.as_ref().unchecked_ref())?;
		let options = web_sys::ResizeObserverOptions::new();
		options.set_box(web_sys::ResizeObserverBoxOptions::DevicePixelContentBox);
		observer.observe_with_options(&state.borrow().canvas, &options);
		Ok(Self {
			observer,
			_callback: callback,
		})
	}
}

impl Drop for ResizeObserver {
	fn drop(&mut self) {
		self.observer.disconnect();
	}
}

async fn load(
	window: &Window,
	device: &wgpu::Device,
	queue: &wgpu::Queue,
	urls: TextureUrls<'_>,
	edge: u32,
) -> Result<TextureSet, JsValue> {
	let day = window.fetch_with_str(urls.day);
	let night = window.fetch_with_str(urls.night);
	let surface = window.fetch_with_str(urls.surface);
	Ok(TextureSet {
		day: upload(window, device, queue, day, true, edge).await?,
		night: upload(window, device, queue, night, false, edge).await?,
		surface: upload(window, device, queue, surface, false, edge).await?,
	})
}

async fn upload(
	window: &Window,
	device: &wgpu::Device,
	queue: &wgpu::Queue,
	fetching: js_sys::Promise,
	srgb: bool,
	edge: u32,
) -> Result<wgpu::TextureView, JsValue> {
	let response: Response = JsFuture::from(fetching).await?.dyn_into()?;

	if !response.ok() {
		return Err(error(format!(
			"{} returned HTTP {}",
			response.url(),
			response.status()
		)));
	}

	let blob = JsFuture::from(response.blob()?).await?.dyn_into()?;
	let options = ImageBitmapOptions::new();
	options.set_color_space_conversion(web_sys::ColorSpaceConversion::None);
	options.set_premultiply_alpha(web_sys::PremultiplyAlpha::None);
	let decode = || window.create_image_bitmap_with_blob_and_image_bitmap_options(&blob, &options);
	let mut bitmap: ImageBitmap = JsFuture::from(decode()?).await?.dyn_into()?;
	let limit = device.limits().max_texture_dimension_2d.min(edge);

	if bitmap.width().max(bitmap.height()) > limit {
		let factor = f64::from(limit) / f64::from(bitmap.width().max(bitmap.height()));
		options.set_resize_width((f64::from(bitmap.width()) * factor).round().max(1.0) as u32);
		options.set_resize_height((f64::from(bitmap.height()) * factor).round().max(1.0) as u32);
		options.set_resize_quality(web_sys::ResizeQuality::High);
		bitmap.close();
		bitmap = JsFuture::from(decode()?).await?.dyn_into()?;
	}

	let texture = image_texture(device, bitmap.width(), bitmap.height(), srgb);
	queue.copy_external_image_to_texture(
		&wgpu::CopyExternalImageSourceInfo {
			source: wgpu::ExternalImageSource::ImageBitmap(bitmap.clone()),
			origin: wgpu::Origin2d::ZERO,
			flip_y: false,
		},
		wgpu::CopyExternalImageDestInfo {
			texture: &texture,
			mip_level: 0,
			origin: wgpu::Origin3d::ZERO,
			aspect: wgpu::TextureAspect::All,
			color_space: wgpu::PredefinedColorSpace::Srgb,
			premultiplied_alpha: false,
		},
		texture.size(),
	);
	// The WebGL backend reads the ImageBitmap when its pending copy is submitted.
	queue.submit([]);
	bitmap.close();
	Ok(texture.create_view(&wgpu::TextureViewDescriptor::default()))
}

fn instance(backends: wgpu::Backends) -> wgpu::Instance {
	let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
	descriptor.backends = backends;
	wgpu::Instance::new(descriptor)
}

#[cfg(feature = "webgl")]
fn instance_for_webgl() -> wgpu::Instance {
	instance(wgpu::Backends::GL)
}

async fn request_device(
	adapter: &wgpu::Adapter,
) -> Result<(wgpu::Device, wgpu::Queue), wgpu::RequestDeviceError> {
	adapter
		.request_device(&wgpu::DeviceDescriptor {
			required_limits: wgpu::Limits::downlevel_webgl2_defaults()
				.using_resolution(adapter.limits()),
			..wgpu::DeviceDescriptor::default()
		})
		.await
}

fn error(message: impl std::fmt::Display) -> JsValue {
	js_sys::Error::new(&message.to_string()).into()
}
