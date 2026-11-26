//! Discovery and bounded, browser-decoded ground photo downloads.

use std::cell::RefCell;
use std::rc::Rc;

use wasm_bindgen::JsCast;
use wasm_bindgen::JsValue;
use wasm_bindgen_futures::JsFuture;
use web_sys::AbortController;
use web_sys::RequestInit;
use web_sys::Response;
use web_sys::Window;

use crate::GroundCapture;
use crate::GroundImage;
use crate::GroundLighting;
use crate::Position;
use crate::RgbaImage;
use crate::ground::MAX_GROUND_ALTITUDE;
use crate::ground::ground_jpeg_size;
use crate::ground::wrap;
use crate::ground_catalogue_url;
use crate::ground_wire::MAX_CAPTURES;
use crate::preferred_ground_capture;
use crate::web::State;

const DISCOVERY_BYTES: usize = 84_000;

#[derive(Default)]
pub(crate) struct GroundDownloads {
	pub(crate) prefer_mosaic: bool,
	pub(crate) timeline: bool,
	catalogue: Option<Catalogue>,
	running: Option<AbortController>,
	wanted: Option<String>,
	pinned: Option<i64>,
	failed: bool,
}

struct Catalogue {
	centre: Position,
	seconds: i64,
	photos: Vec<GroundCapture>,
}

/// One available ground acquisition on the capture timeline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GroundCaptureMark {
	/// Acquisition time, or the start of its published date or range.
	pub captured: i64,
	/// Inclusive end of a published acquisition range, if known.
	pub capture_through: Option<i64>,
	/// Metres per pixel of the detailed cut-out.
	pub metres_per_pixel: f32,
}

impl Drop for GroundDownloads {
	fn drop(&mut self) {
		self.cancel();
	}
}

/// The photo request state and metadata for the centre of the viewport.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GroundReadout {
	/// Dated photograph currently drawn at the centre.
	pub photograph: Option<GroundCapture>,
	/// The event or investigation time, in Unix seconds.
	pub selected_seconds: i64,
	/// Delivered metres per texel of the current detail/overview.
	pub displayed_metres: Option<f32>,
	/// Lighting mode actually used for the ground and its context.
	pub lighting: GroundLighting,
	/// A catalogue or image request is in flight.
	pub loading: bool,
	/// The request failed. Absence of a collection is reported separately.
	pub failed: bool,
	/// The visible point has a completed ground catalogue request.
	pub searched: bool,
	/// Available photos covering the view focus, when the timeline is enabled.
	pub captures: Vec<GroundCaptureMark>,
	/// Satellite or bundled imagery visible beyond the photograph's footprint.
	pub surrounding_imagery: Option<crate::ImagerySource>,
	/// A strictly earlier acquisition is available.
	pub previous: bool,
	/// A strictly later acquisition is available.
	pub next: bool,
}

impl GroundDownloads {
	fn cancel(&mut self) {
		if let Some(controller) = self.running.take() {
			controller.abort();
		}
		self.wanted = None;
	}

	pub(crate) fn retry(&mut self) {
		if self.failed {
			self.catalogue = None;
			self.failed = false;
			self.wanted = None;
		}
	}

	pub(crate) fn unpin(&mut self) {
		self.pinned = None;
	}

	pub(crate) fn prefer_mosaic(&mut self, prefer: bool) {
		self.prefer_mosaic = prefer;
		self.unpin();
		if self.wanted.is_some() {
			self.cancel();
			self.failed = false;
		}
	}

	fn target(&self, centre: Position, seconds: i64) -> Option<&GroundCapture> {
		if self.timeline {
			let photos = &self.catalogue.as_ref()?.photos;
			if let Some(pinned) = self.pinned
				&& let Some(photo) = self
					.photos_at(centre)
					.find(|photo| photo.captured == pinned)
			{
				return Some(photo);
			}
			return crate::closest_ground_capture(photos, centre, seconds);
		}
		preferred_ground_capture(
			&self.catalogue.as_ref()?.photos,
			centre,
			self.pinned.unwrap_or(seconds),
			self.prefer_mosaic,
		)
	}

	fn neighbour(&self, centre: Position, current: i64, later: bool) -> Option<i64> {
		let mosaic = self.target(centre, current)?.capture_through.is_some();
		let times = self
			.photos_at(centre)
			.filter(|photo| self.timeline || photo.capture_through.is_some() == mosaic)
			.map(|photo| photo.captured);
		if later {
			times.filter(|&time| time > current).min()
		} else {
			times.filter(|&time| time < current).max()
		}
	}

	fn photos_at(&self, centre: Position) -> impl Iterator<Item = &GroundCapture> {
		self.catalogue
			.iter()
			.flat_map(|catalogue| &catalogue.photos)
			.filter(move |photo| {
				photo
					.footprint()
					.contains(centre.latitude, wrap(centre.longitude))
			})
	}

	pub(crate) fn step(&mut self, centre: Position, base: i64, later: bool) -> bool {
		let Some(time) = self.neighbour(centre, base, later) else {
			return false;
		};
		self.pinned = Some(time);
		true
	}

	pub(crate) fn readout(
		&self,
		centre: Position,
		seconds: i64,
		altitude: f64,
		photo: Option<&GroundCapture>,
		lighting: GroundLighting,
	) -> GroundReadout {
		if altitude >= MAX_GROUND_ALTITUDE {
			return GroundReadout {
				selected_seconds: seconds,
				..Default::default()
			};
		}
		let photograph = photo.filter(|photo| {
			photo
				.footprint()
				.contains(centre.latitude, wrap(centre.longitude))
		});
		let current = photograph.map_or(seconds, |photo| photo.captured);
		let displayed_metres = photograph.filter(|_| altitude < 95_000.0).map(|photo| {
			let detail = &photo.detail;
			if altitude < 14_500.0 && detail.contains(centre.latitude, wrap(centre.longitude)) {
				detail.metres_per_pixel
			} else {
				photo.footprint().metres_per_pixel
			}
		});
		GroundReadout {
			photograph: photograph.cloned(),
			selected_seconds: seconds,
			displayed_metres,
			lighting,
			loading: self.running.is_some(),
			failed: self.failed,
			searched: self.catalogue.is_some()
				&& !self.failed
				&& (self.running.is_none() || self.wanted.is_some()),
			captures: if self.timeline {
				self.photos_at(centre)
					.map(|photo| {
						GroundCaptureMark {
							captured: photo.captured,
							capture_through: photo.capture_through,
							metres_per_pixel: photo.detail.metres_per_pixel,
						}
					})
					.collect()
			} else {
				Vec::new()
			},
			surrounding_imagery: None,
			previous: self.neighbour(centre, current, false).is_some(),
			next: self.neighbour(centre, current, true).is_some(),
		}
	}
}

pub(crate) fn centre(state: &State) -> Position {
	let camera = state.globe.camera();
	camera
		.unproject(camera.focus_pixel())
		.unwrap_or_else(|| camera.position())
}

pub(crate) fn pump(state: &Rc<RefCell<State>>) {
	let mut inner = state.borrow_mut();
	let Some(base) = inner.atlas_base.clone() else {
		return;
	};
	let centre = centre(&inner);
	let seconds = inner.globe.selected_seconds();
	let altitude = inner.globe.camera().position().altitude;
	if altitude >= MAX_GROUND_ALTITUDE || centre.latitude.abs() > 85.0 {
		let mut cleared = GroundDownloads::default();
		cleared.prefer_mosaic = inner.ground_downloads.prefer_mosaic;
		cleared.timeline = inner.ground_downloads.timeline;
		inner.ground_downloads = cleared;
		inner.globe.clear_ground_photo();
		return;
	}
	let window = inner.window.clone();
	let State {
		ground_downloads: downloads,
		globe,
		..
	} = &mut *inner;
	if downloads.catalogue.as_ref().is_none_or(|known| {
		known.seconds.abs_diff(seconds) > 31 * 86_400
			|| known.centre.to_ecef().distance(centre.to_ecef()) > 500.0
	}) {
		let same_area = globe.ground_photo().is_some_and(|photo| {
			photo
				.footprint()
				.contains(centre.latitude, wrap(centre.longitude))
		});
		if !same_area {
			downloads.unpin();
		}
		downloads.cancel();
		downloads.catalogue = Some(Catalogue {
			centre,
			seconds,
			photos: Vec::new(),
		});
		let Ok(controller) = AbortController::new() else {
			return;
		};
		downloads.running = Some(controller.clone());
		downloads.failed = false;
		let state = Rc::downgrade(state);
		let url = ground_catalogue_url(&base, centre, downloads.pinned.unwrap_or(seconds));
		wasm_bindgen_futures::spawn_local(async move {
			let result = discover(&window, &url, &controller).await;
			let Some(state) = state.upgrade() else { return };
			let mut inner = state.borrow_mut();
			let downloads = &mut inner.ground_downloads;
			if downloads.running.as_ref() != Some(&controller) {
				return;
			}
			if let (Ok(photos), Some(catalogue)) = (result.as_ref(), downloads.catalogue.as_mut()) {
				catalogue.photos.clone_from(photos);
			}
			downloads.failed = result.is_err();
			downloads.running = None;
			inner.globe.camera_mut().invalidate();
			inner.request_frame();
		});
		return;
	}
	if downloads.running.is_some() && downloads.wanted.is_none() {
		return;
	}
	let Some(photo) = downloads.target(centre, seconds).cloned() else {
		downloads.cancel();
		globe.clear_ground_photo();
		return;
	};
	if globe.ground_photo() == Some(&photo)
		|| downloads.wanted.as_ref() == Some(&photo.detail.digest)
	{
		return;
	}
	downloads.cancel();
	let Ok(controller) = AbortController::new() else {
		return;
	};
	downloads.running = Some(controller.clone());
	downloads.wanted = Some(photo.detail.digest.clone());
	downloads.failed = false;
	let state = Rc::downgrade(state);
	wasm_bindgen_futures::spawn_local(async move {
		let result = load_capture(&window, &base, &photo, &controller).await;
		let Some(state) = state.upgrade() else { return };
		let mut inner = state.borrow_mut();
		if inner.ground_downloads.running.as_ref() != Some(&controller) {
			return;
		}
		inner.ground_downloads.running = None;
		inner.ground_downloads.failed = result.map_or(true, |(detail, overview)| {
			let detailed = rgba(photo.detail.size, detail.as_slice());
			let regional = photo
				.overview
				.as_ref()
				.zip(overview.as_ref())
				.map(|(image, data)| rgba(image.size, data.as_slice()));
			inner
				.globe
				.set_ground_photo(photo, detailed, regional)
				.is_err()
		});
		inner.globe.camera_mut().invalidate();
		inner.request_frame();
	});
}

fn rgba([width, height]: [u32; 2], bytes: &[u8]) -> RgbaImage<'_> {
	RgbaImage {
		width,
		height,
		bytes,
	}
}

async fn discover(
	window: &Window,
	url: &str,
	controller: &AbortController,
) -> Result<Vec<GroundCapture>, JsValue> {
	let bytes = fetch(window, url, controller, DISCOVERY_BYTES).await?;
	let json = std::str::from_utf8(&bytes)
		.map_err(|_| JsValue::from_str("invalid ground photo catalogue encoding"))?;
	let photos: js_sys::Array = js_sys::JSON::parse(json)?.dyn_into()?;
	if photos.length() > MAX_CAPTURES as u32 {
		return Err(JsValue::from_str("invalid ground photo metadata"));
	}
	photos
		.iter()
		.map(|value| {
			decode_capture(&value)
				.filter(GroundCapture::valid)
				.ok_or_else(|| JsValue::from_str("invalid ground photo metadata"))
		})
		.collect()
}

fn field(value: &JsValue, name: &str) -> Option<JsValue> {
	js_sys::Reflect::get(value, &JsValue::from_str(name)).ok()
}

fn integer(value: &JsValue) -> Option<f64> {
	value.as_f64().filter(|n| n.is_finite() && n.fract() == 0.0)
}

fn array<const N: usize>(value: JsValue) -> Option<[f64; N]> {
	let array: js_sys::Array = value.dyn_into().ok()?;
	if array.length() as usize != N {
		return None;
	}
	let mut result = [0.0; N];
	for (slot, value) in result.iter_mut().zip(array.iter()) {
		*slot = value.as_f64()?;
	}
	Some(result)
}

fn decode_capture(value: &JsValue) -> Option<GroundCapture> {
	let text = |name| field(value, name)?.as_string();
	let cloud = |name| {
		match field(value, name)? {
			entry if entry.is_null() => Some(None),
			entry => Some(Some(entry.as_f64()? as f32)),
		}
	};
	let overview = field(value, "overview")?;
	let through = field(value, "capture_through")?;
	Some(GroundCapture {
		scene: text("scene")?,
		source: text("source")?,
		licence: text("licence")?,
		credit: text("credit")?,
		captured: integer(&field(value, "captured")?)? as i64,
		date_only: field(value, "date_only")?.as_bool()?,
		capture_through: if through.is_undefined() || through.is_null() {
			None
		} else {
			Some(integer(&through)? as i64)
		},
		native_metres: field(value, "native_metres")?.as_f64()? as f32,
		cloud_percent: cloud("cloud_percent")?,
		overview_cloud_percent: cloud("overview_cloud_percent")?,
		detail: decode_image(&field(value, "detail")?)?,
		overview: if overview.is_null() {
			None
		} else {
			Some(decode_image(&overview)?)
		},
	})
}

fn decode_image(value: &JsValue) -> Option<GroundImage> {
	let size = array::<2>(field(value, "size")?)?;
	let unsigned =
		|n: f64| (n.fract() == 0.0 && (0.0..=f64::from(u32::MAX)).contains(&n)).then_some(n as u32);
	Some(GroundImage {
		digest: field(value, "digest")?.as_string()?,
		bounds: array(field(value, "bounds")?)?,
		size: [unsigned(size[0])?, unsigned(size[1])?],
		bytes: unsigned(field(value, "bytes")?.as_f64()?)?,
		metres_per_pixel: field(value, "metres_per_pixel")?.as_f64()? as f32,
	})
}

async fn load_capture(
	window: &Window,
	base: &str,
	photo: &GroundCapture,
	controller: &AbortController,
) -> Result<(Vec<u8>, Option<Vec<u8>>), JsValue> {
	let detail = fetch_photo(window, base, &photo.detail, controller).await?;
	let overview = if let Some(overview) = &photo.overview {
		Some(fetch_photo(window, base, overview, controller).await?)
	} else {
		None
	};
	Ok((detail, overview))
}

async fn fetch_photo(
	window: &Window,
	base: &str,
	image: &GroundImage,
	controller: &AbortController,
) -> Result<Vec<u8>, JsValue> {
	let url = format!(
		"{}/ground-image/{}",
		base.trim_end_matches('/'),
		image.digest
	);
	let bytes = fetch(window, &url, controller, image.bytes as usize).await?;
	if bytes.len() != image.bytes as usize || ground_jpeg_size(&bytes) != Some(image.size) {
		return Err(JsValue::from_str(
			"ground photo does not match the manifest",
		));
	}
	let typed = js_sys::Uint8Array::from(bytes.as_slice());
	let pieces = js_sys::Array::of1(typed.as_ref());
	let blob = web_sys::Blob::new_with_u8_array_sequence(&pieces)?;
	crate::web_imagery::decode_blob(window, &blob, image.size)
		.await?
		.ok_or_else(|| JsValue::from_str("could not decode ground photo"))
}

async fn fetch(
	window: &Window,
	url: &str,
	controller: &AbortController,
	limit: usize,
) -> Result<Vec<u8>, JsValue> {
	let options = RequestInit::new();
	options.set_credentials(web_sys::RequestCredentials::Omit);
	options.set_redirect(web_sys::RequestRedirect::Error);
	options.set_referrer_policy(web_sys::ReferrerPolicy::NoReferrer);
	options.set_signal(Some(&controller.signal()));
	let response: Response = JsFuture::from(window.fetch_with_str_and_init(url, &options))
		.await?
		.dyn_into()?;
	if !response.ok() || response.redirected() {
		return Err(JsValue::from_str("atlas photo request failed"));
	}
	crate::web_places::limited_body(response, controller, limit).await
}
