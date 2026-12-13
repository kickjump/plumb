//! Account records stay in LeptosKit. Device records never sync implicitly.

use leptos::prelude::*;
use leptos::task::spawn_local;
use leptoskit::rpc::client::call;
use plumb_backend::rpc::investigations::DeleteInvestigation;
use plumb_backend::rpc::investigations::ListInvestigations;
use plumb_backend::rpc::investigations::SaveInvestigation;
use plumb_backend::rpc::investigations::SavedInvestigation;
use plumb_shared::investigation::Investigation;
use plumb_shared::investigation::Kind;
use plumb_shared::investigation::examples;
use uuid::Uuid;
use wasm_bindgen_futures::JsFuture;

use super::Desk;
use super::Sheet;
use super::confirm;
use super::icon;
use super::kind_name;

const STORAGE_KEY: &str = "plumb.library.v1";
const STORAGE_ERROR: &str = "Device storage unavailable. Export a copy to keep this case.";
const INVALID_STORAGE: &str = "The device library is unreadable. It has been left untouched.";

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Key {
	Device(Uuid),
	Account(Uuid),
}

fn storage() -> Result<web_sys::Storage, &'static str> {
	window()
		.local_storage()
		.map_err(|_| STORAGE_ERROR)?
		.ok_or(STORAGE_ERROR)
}

fn local() -> Result<Vec<SavedInvestigation>, &'static str> {
	let data = storage()?
		.get_item(STORAGE_KEY)
		.map_err(|_| STORAGE_ERROR)?;
	data.map_or_else(
		|| Ok(vec![]),
		|data| serde_json::from_str(&data).map_err(|_| INVALID_STORAGE),
	)
}

fn write_local(records: &[SavedInvestigation]) -> Result<(), &'static str> {
	let contents = serde_json::to_string(records).map_err(|_| INVALID_STORAGE)?;
	storage()?
		.set_item(STORAGE_KEY, &contents)
		.map_err(|_| STORAGE_ERROR)
}

fn save_local(previous: Option<Key>, case: Investigation) -> Result<Key, &'static str> {
	let mut records = local()?;
	let id = if let Some(Key::Device(id)) = previous {
		records.retain(|record| record.id != id);
		id
	} else {
		let mut bytes = [0; 16];
		window()
			.crypto()
			.and_then(|crypto| crypto.get_random_values_with_u8_array(&mut bytes))
			.map_err(|_| STORAGE_ERROR)?;
		Uuid::from_bytes(bytes)
	};
	records.insert(0, SavedInvestigation { id, case });
	write_local(&records)?;
	Ok(Key::Device(id))
}

pub(super) fn save(desk: Desk, copy: bool) {
	if desk.busy.get_untracked() {
		return;
	}
	let key = desk.key.get_untracked().filter(|_| !copy);
	let case = desk.case.get_untracked();
	desk.busy.set(true);
	let account = desk.signed_in.get_untracked();
	spawn_local(async move {
		let result = if account {
			let id = match key {
				Some(Key::Account(id)) => Some(id),
				_ => None,
			};
			call(SaveInvestigation {
				id,
				case: case.clone(),
			})
			.await
			.map(|saved| Key::Account(saved.id))
			.map_err(|_| "Account save failed. Check sign-in or export a copy.")
		} else if matches!(key, Some(Key::Account(_))) {
			Err("Sign in again to update this account case.")
		} else {
			save_local(key, case.clone())
		};
		if desk.busy.try_set(false).is_some() {
			return;
		}
		match result {
			Ok(saved) => {
				if desk.case.with_untracked(|c| *c == case) {
					desk.key.set(Some(saved));
					desk.original.set(Some(case));
				}
				if desk.sheet.get_untracked() == Some(Sheet::Library) {
					desk.close();
				}
				desk.notice.set(
					if account {
						"Saved to your account."
					} else {
						"Saved on this device."
					}
					.into(),
				);
			}
			Err(message) => desk.notice.set(message.into()),
		}
	});
}

type Records = RwSignal<Result<Vec<SavedInvestigation>, &'static str>>;

fn delete(desk: Desk, key: Key, records: Records) {
	if desk.busy.get_untracked() || !confirm("Delete this saved case? This cannot be undone.") {
		return;
	}
	desk.busy.set(true);
	spawn_local(async move {
		let (id, result) = match key {
			Key::Account(id) => {
				(
					id,
					call(DeleteInvestigation { id })
						.await
						.map_err(|_| "Account delete failed."),
				)
			}
			Key::Device(id) => {
				(
					id,
					local().and_then(|mut items| {
						items.retain(|r| r.id != id);
						write_local(&items).map(|()| true)
					}),
				)
			}
		};
		if desk.busy.try_set(false).is_some() {
			return;
		}
		match result {
			Ok(true) => {
				records.try_update(|result| {
					if let Ok(items) = result {
						items.retain(|r| r.id != id);
					}
				});
				if desk.key.get_untracked() == Some(key) {
					desk.key.set(None);
					desk.original.set(None);
				}
				desk.notice.set("Saved case deleted.".into());
			}
			_ => {
				desk.notice.set(
					"Could not delete the case. Check your connection or device storage.".into(),
				)
			}
		}
	});
}

fn saved_list(desk: Desk, account: bool) -> impl IntoView {
	let records = RwSignal::new(if account { Err("Loading…") } else { local() });
	if account {
		spawn_local(async move {
			let result = call(ListInvestigations {})
				.await
				.map_err(|_| "Could not load your account library.");
			records.try_set(result);
		});
	}
	view! {
		<div class="saved-list">
			<h3>{if account {"Your account"} else {"On this device"}}</h3>
			{move || match records.get() {
				Ok(items) if items.is_empty() => view! {
					<p class="empty">{icon("save")}
						{if !account && desk.signed_in.get_untracked() {
							"No cases on this device. New saves go to your account."
						} else if account {
							"Save a case to find it here when you sign in."
						} else {
							"Save a case to keep it in this browser. Export a copy to take it elsewhere."
						}}
					</p>
				}.into_any(),
				Ok(items) => items.into_iter().map(|record| {
					let key = if account {Key::Account(record.id)} else {Key::Device(record.id)};
					let title = record.case.title.clone();
					view! {
						<div class="line">
							<button class="load" on:click=move |_| desk.replace(record.case.clone(),Some(key),false)>{title}</button>
							<button class="danger" aria-label="Delete case" title="Delete case" disabled=move || desk.busy.get()
								on:click=move |_| delete(desk,key,records)>{icon("trash")}</button>
						</div>
					}
				}).collect_view().into_any(),
				Err(message) => view! {<p role="status">{message}</p>}.into_any(),
			}}
		</div>
	}
}

fn sketch(kind: Kind) -> impl IntoView {
	let (silhouette, outline, guide) = match kind {
		Kind::Journey => {
			(
				"M62 23l6-1 2-8 2-1 2 8 9-2 17-13 4-1-8 13q15-1 21 2-6 3-21 3l9 12-4-1-18-10-9 1-2 7-2-1-2-6z",
				"M11 55Q75 18 149 51M25 48l-2 5m10-8-2 5m10-7-2 4m10-6-2 4m10-5-2 4m10-5-2 4m10-5-2 4m10-4-2 4m10-4-2 4m10-3-2 4m10-3-2 5m10-4-2 5m10-3-2 5m10-3-2 5M19 50a3 3 0 1 0 .1 0M137 47a3 3 0 1 0 .1 0",
				"M19 49Q34 29 60 24M119 24Q131 32 137 46",
			)
		}
		Kind::Sound => {
			(
				"M41 48q15-3 23-8l9-9 7 1 6-1 10 10 20 7H91l-8-10 3 8-10-9-8 9 2-8-11 10z",
				"M9 48h142M28 53h39m8 0h6m12 0h29M54 58h43M74 27l-3-6m8 4V15m6 12 4-7M64 37a21 21 0 0 1 31 0M52 39a32 32 0 0 1 55 0M39 42a44 44 0 0 1 81 0",
				"M26 43a57 57 0 0 1 107 0",
			)
		}
		Kind::Horizon => {
			(
				"M101 44V32h6v9h3V26h7v17h3V19h3v-5h6v5h3v30h-3V27h-2v20l-3-1V30h-1v16zm34 6V35h6v18zM16 51l10-8 6 1 7-4 5 1z",
				"M10 54Q83 20 151 58M20 54Q78 28 143 58M28 55Q80 35 135 58M124 14V6m4 8V5M30 46V26m-3 7 6 1m-3 1-4 9m4-9 4 8M30 22a2 2 0 1 0 .1 0",
				"M33 23l89-9",
			)
		}
	};
	view! {
		<svg class="sketch" aria-hidden="true" viewBox="0 0 160 64" stroke-linejoin="round" stroke-linecap="round">
			<path fill="currentColor" d=silhouette/>
			<path stroke="currentColor" stroke-width="1.3" fill="none" d=outline/>
			<path stroke="currentColor" stroke-width="1.5" stroke-dasharray="3 4" fill="none" d=guide/>
		</svg>
	}
}

fn example(desk: Desk, case: Investigation) -> impl IntoView {
	let title = case.title.clone();
	let kind = case.kind;
	view! {
		<button class="load" on:click=move |_| desk.replace(case.clone(),None,false)>
			{sketch(kind)}
			<span>{title}</span>
			<small>{kind_name(kind)}</small>
		</button>
	}
}

pub(super) fn library(desk: Desk) -> impl IntoView {
	view! {
		<div class="library">
			<div class="actions">
				<button class="primary" on:click=move |_| desk.show(Sheet::New)>{icon("plus")}"New case"</button>
				<button on:click=move |_| desk.show(Sheet::Transfer)>"Import & export"</button>
				<button disabled=move || desk.busy.get() on:click=move |_| save(desk,true)>"Save a copy"</button>
			</div>
			<h3>"Examples"</h3>
			<div class="examples">
				{examples().into_iter().map(|case| example(desk, case)).collect_view()}
			</div>
			{move || desk.signed_in.get().then(|| saved_list(desk,true))}
			{saved_list(desk,false)}
			<a href="/case?slug=starship-flight-15" target="_blank" rel="noopener">"Open the Starship flight archive" {icon("out")}</a>
		</div>
	}
}

pub(super) fn transfer(desk: Desk) -> impl IntoView {
	let json = serde_json::to_string_pretty(&desk.case.get_untracked()).expect("validated case");
	let download = format!(
		"data:application/json;charset=utf-8,{}",
		String::from(js_sys::encode_uri_component(&json))
	);
	let input = RwSignal::new(String::new());
	let load_file = move |event| {
		let files = event_target::<web_sys::HtmlInputElement>(&event).files();
		let Some(file) = files.and_then(|files| files.get(0)) else {
			return;
		};
		input.set(String::new());
		if file.size() > 1024. * 1024. {
			desk.notice.set("Choose a JSON file under 1 MB.".into());
			return;
		}
		spawn_local(async move {
			match JsFuture::from(file.text())
				.await
				.ok()
				.and_then(|data| data.as_string())
			{
				Some(text) => {
					input.try_set(text);
				}
				None => {
					desk.notice.try_set("Could not read this file.".into());
				}
			}
		});
	};
	view! {
		<div class="transfer">
			<div class="fields">
				<a class="download" download="plumb-case.json" href=download>"Download this case as JSON" {icon("out")}</a>
				<label>"Import a Plumb case"<input type="file" accept=".json,application/json" aria-describedby="file-help" on:change=load_file/></label>
				<p id="file-help">"Choose a JSON file up to 1 MB or paste its contents below. Import opens an unsaved case."</p>
				<label>"Case JSON"<textarea rows="8" spellcheck="false" prop:value=move || input.get() on:input=move |event| input.set(event_target_value(&event))></textarea></label>
			</div>
			<div class="actions">
				<button on:click=move |_| desk.show(Sheet::Library)>"Library"</button>
				<button class="primary" on:click=move |_| match serde_json::from_str(&input.get_untracked()) {
					Ok(case) => desk.replace(case,None,true),
					Err(error) => desk.notice.set(format!("Invalid case JSON. {error}")),
				}>"Import case"</button>
			</div>
		</div>
	}
}
