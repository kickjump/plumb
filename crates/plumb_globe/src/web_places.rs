//! Bounded browser downloads for the atlas's place tiles.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use wasm_bindgen::JsCast;
use wasm_bindgen::JsValue;
use wasm_bindgen_futures::JsFuture;
use web_sys::AbortController;
use web_sys::RequestInit;
use web_sys::Response;
use web_sys::Window;

use crate::PlaceTile;
use crate::PlaceTileData;
use crate::place::HEIGHT_EDGE;
use crate::web::State;

const PARALLEL: usize = 4;

#[derive(Default)]
pub(crate) struct PlaceDownloads {
	waiting: VecDeque<PlaceTile>,
	running: Vec<(PlaceTile, AbortController)>,
}

impl Drop for PlaceDownloads {
	fn drop(&mut self) {
		for (_, controller) in self.running.drain(..) {
			controller.abort();
		}
	}
}

pub(super) fn pump(state: &Rc<RefCell<State>>) {
	let mut inner = state.borrow_mut();
	let Some(base) = inner.atlas_base.clone() else {
		return;
	};
	let window = inner.window.clone();
	let requested = inner.globe.place_requests();
	let State {
		globe,
		place_downloads: queue,
		..
	} = &mut *inner;
	queue.waiting.extend(requested);
	queue.waiting.retain(|&tile| globe.wants_place_tile(tile));
	queue.running.retain(|(tile, controller)| {
		let keep = globe.wants_place_tile(*tile);
		if !keep {
			controller.abort();
		}
		keep
	});

	while queue.running.len() < PARALLEL {
		let Some(tile) = queue.waiting.pop_front() else {
			break;
		};
		let Ok(controller) = AbortController::new() else {
			globe.finish_place_tile(tile, PlaceTileData::Failed);
			continue;
		};
		queue.running.push((tile, controller.clone()));
		let window = window.clone();
		let task = Rc::downgrade(state);
		let url = tile.url(&base);

		wasm_bindgen_futures::spawn_local(async move {
			let result = fetch(&window, tile, &url, &controller).await;
			let Some(state) = task.upgrade() else { return };
			let mut state = state.borrow_mut();
			let Some(index) = state
				.place_downloads
				.running
				.iter()
				.position(|(_, running)| *running == controller)
			else {
				return;
			};
			state.place_downloads.running.swap_remove(index);
			let data = match &result {
				Ok(None) => PlaceTileData::Unavailable,
				Ok(Some(bytes)) if tile.is_terrain() => PlaceTileData::Terrarium(bytes),
				Ok(Some(bytes)) => PlaceTileData::Features(bytes),
				Err(_) => PlaceTileData::Failed,
			};
			state.globe.finish_place_tile(tile, data);
			state.request_frame();
		});
	}
}

async fn fetch(
	window: &Window,
	tile: PlaceTile,
	url: &str,
	controller: &AbortController,
) -> Result<Option<Vec<u8>>, JsValue> {
	let options = RequestInit::new();
	options.set_credentials(web_sys::RequestCredentials::Omit);
	options.set_referrer_policy(web_sys::ReferrerPolicy::NoReferrer);
	options.set_signal(Some(&controller.signal()));
	let response: Response = JsFuture::from(window.fetch_with_str_and_init(url, &options))
		.await?
		.dyn_into()?;
	if response.status() == 404 {
		return Ok(None);
	}
	if !response.ok() {
		return Err(JsValue::from_str("atlas tile request failed"));
	}
	if tile.is_terrain() {
		return crate::web_imagery::decode_image(window, response, HEIGHT_EDGE as u32)
			.await?
			.map(Some)
			.ok_or_else(|| JsValue::from_str("invalid Terrarium image"));
	}
	let buffer = JsFuture::from(response.array_buffer()?).await?;
	Ok(Some(js_sys::Uint8Array::new(&buffer).to_vec()))
}
