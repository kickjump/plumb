//! Browser transport for the host-independent globe tile queue.

use std::cell::RefCell;
use std::rc::Rc;
use std::rc::Weak;

use wasm_bindgen::JsCast;
use wasm_bindgen::JsValue;
use wasm_bindgen_futures::JsFuture;
use web_sys::AbortController;
use web_sys::ImageBitmap;
use web_sys::OffscreenCanvas;
use web_sys::OffscreenCanvasRenderingContext2d;
use web_sys::RequestInit;
use web_sys::Response;
use web_sys::Window;

use crate::Observation;
use crate::TileRequest;
use crate::imagery::EDGE;
use crate::web::State;

#[derive(Default)]
pub(super) struct Downloads(Vec<(TileRequest, AbortController)>);

impl Downloads {
	fn abort(&mut self, request: TileRequest) {
		if let Some(index) = self.0.iter().position(|(key, _)| *key == request) {
			self.0.swap_remove(index).1.abort();
		}
	}
}

impl Drop for Downloads {
	fn drop(&mut self) {
		for (_, controller) in self.0.drain(..) {
			controller.abort();
		}
	}
}

pub(super) fn pump(state: &Rc<RefCell<State>>) {
	let mut state_ref = state.borrow_mut();
	let requests = state_ref.globe.update_imagery(true);

	for request in requests.cancel {
		state_ref.downloads.abort(request);
	}

	for request in requests.start {
		let Ok(controller) = AbortController::new() else {
			state_ref.globe.finish_tile(request, None);
			continue;
		};
		let window = state_ref.window.clone();
		let task = Rc::downgrade(state);
		state_ref.downloads.0.push((request, controller.clone()));
		let atlas_base = state_ref.atlas_base.clone();
		wasm_bindgen_futures::spawn_local(async move {
			let result = fetch(&window, request, &controller, atlas_base.as_deref())
				.await
				.ok()
				.flatten();
			complete(&task, request, &controller, result);
		});
	}
}

fn complete(
	state: &Weak<RefCell<State>>,
	request: TileRequest,
	controller: &AbortController,
	result: Option<(Observation, Vec<u8>)>,
) {
	let Some(state) = state.upgrade() else { return };
	let mut state = state.borrow_mut();
	let Some(index) = state
		.downloads
		.0
		.iter()
		.position(|(key, pending)| *key == request && pending == controller)
	else {
		return;
	};
	state.downloads.0.swap_remove(index);
	state.globe.finish_tile(request, result);
	state.request_frame();
}

async fn fetch(
	window: &Window,
	request: TileRequest,
	controller: &AbortController,
	atlas_base: Option<&str>,
) -> Result<Option<(Observation, Vec<u8>)>, JsValue> {
	let options = RequestInit::new();
	options.set_credentials(web_sys::RequestCredentials::Omit);
	options.set_referrer_policy(web_sys::ReferrerPolicy::NoReferrer);
	if atlas_base.is_none() {
		options.set_cache(web_sys::RequestCache::NoStore);
	} else {
		options.set_redirect(web_sys::RequestRedirect::Error);
	}
	options.set_signal(Some(&controller.signal()));
	let url = atlas_base.map_or_else(|| request.url(), |base| request.atlas_url(base));
	let response: Response = JsFuture::from(window.fetch_with_str_and_init(&url, &options))
		.await?
		.dyn_into()?;

	if !response.ok() {
		return Ok(None);
	}

	let headers = response.headers();
	let Some(layer) = headers.get("layer-identifier-actual")? else {
		return Ok(None);
	};
	let Some(time) = headers.get("layer-time-actual")? else {
		return Ok(None);
	};
	let Some(observation) = Observation::from_headers(layer, &time) else {
		return Ok(None);
	};
	if controller.signal().aborted() {
		return Ok(None);
	}

	Ok(decode_image(window, response, EDGE)
		.await?
		.map(|pixels| (observation, pixels)))
}

pub(super) async fn decode_image(
	window: &Window,
	response: Response,
	edge: u32,
) -> Result<Option<Vec<u8>>, JsValue> {
	let blob = JsFuture::from(response.blob()?).await?.dyn_into()?;
	decode_blob(window, &blob, [edge; 2]).await
}

pub(crate) async fn decode_blob(
	window: &Window,
	blob: &web_sys::Blob,
	size: [u32; 2],
) -> Result<Option<Vec<u8>>, JsValue> {
	let options = web_sys::ImageBitmapOptions::new();
	options.set_color_space_conversion(web_sys::ColorSpaceConversion::None);
	options.set_premultiply_alpha(web_sys::PremultiplyAlpha::None);
	let image: ImageBitmap = JsFuture::from(
		window.create_image_bitmap_with_blob_and_image_bitmap_options(blob, &options)?,
	)
	.await?
	.dyn_into()?;
	let pixels = read_bitmap(&image, size);
	image.close();
	pixels
}

fn read_bitmap(image: &ImageBitmap, [width, height]: [u32; 2]) -> Result<Option<Vec<u8>>, JsValue> {
	if image.width() != width || image.height() != height {
		return Ok(None);
	}

	let canvas = OffscreenCanvas::new(width, height)?;
	let Some(context) = canvas.get_context("2d")? else {
		return Ok(None);
	};
	let context: OffscreenCanvasRenderingContext2d = context.dyn_into()?;
	context.draw_image_with_image_bitmap(image, 0.0, 0.0)?;
	let pixels = context
		.get_image_data(0.0, 0.0, f64::from(width), f64::from(height))?
		.data();
	Ok(Some(pixels.0))
}
