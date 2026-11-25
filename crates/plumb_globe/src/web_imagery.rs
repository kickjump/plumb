//! Browser transport for the host-independent globe tile queue.

use std::cell::RefCell;
use std::rc::Rc;
use std::rc::Weak;

use wasm_bindgen::JsCast;
use wasm_bindgen::JsValue;
use wasm_bindgen_futures::JsFuture;
use web_sys::AbortController;
use web_sys::ImageBitmap;
use web_sys::ImageBitmapOptions;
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
		wasm_bindgen_futures::spawn_local(async move {
			let result = fetch(&window, request, &controller).await.ok().flatten();
			complete(&task, request, result);
		});
	}
}

fn complete(
	state: &Weak<RefCell<State>>,
	request: TileRequest,
	result: Option<(Observation, Vec<u8>)>,
) {
	let Some(state) = state.upgrade() else { return };
	let mut state = state.borrow_mut();
	let Some(index) = state
		.downloads
		.0
		.iter()
		.position(|(key, _)| *key == request)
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
) -> Result<Option<(Observation, Vec<u8>)>, JsValue> {
	let options = RequestInit::new();
	options.set_credentials(web_sys::RequestCredentials::Omit);
	options.set_referrer_policy(web_sys::ReferrerPolicy::NoReferrer);
	options.set_cache(web_sys::RequestCache::NoStore);
	options.set_signal(Some(&controller.signal()));
	let response: Response =
		JsFuture::from(window.fetch_with_str_and_init(&request.url(), &options))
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
	let blob = JsFuture::from(response.blob()?).await?.dyn_into()?;

	if controller.signal().aborted() {
		return Ok(None);
	}

	let options = ImageBitmapOptions::new();
	options.set_color_space_conversion(web_sys::ColorSpaceConversion::None);
	options.set_premultiply_alpha(web_sys::PremultiplyAlpha::None);
	let image: ImageBitmap = JsFuture::from(
		window.create_image_bitmap_with_blob_and_image_bitmap_options(&blob, &options)?,
	)
	.await?
	.dyn_into()?;
	let pixels = read_bitmap(&image);
	image.close();

	Ok(pixels?.map(|pixels| (observation, pixels)))
}

fn read_bitmap(image: &ImageBitmap) -> Result<Option<Vec<u8>>, JsValue> {
	if image.width() != EDGE || image.height() != EDGE {
		return Ok(None);
	}

	let canvas = OffscreenCanvas::new(EDGE, EDGE)?;
	let Some(context) = canvas.get_context("2d")? else {
		return Ok(None);
	};
	let context: OffscreenCanvasRenderingContext2d = context.dyn_into()?;
	context.draw_image_with_image_bitmap(image, 0.0, 0.0)?;
	let pixels = context
		.get_image_data(0.0, 0.0, f64::from(EDGE), f64::from(EDGE))?
		.data();
	Ok(Some(pixels.0))
}
