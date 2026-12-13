//! A grant refers to a single immutable snapshot. Its token lives only in memory.
use std::time::Duration;

use gloo_net::http::Request;
use gloo_net::http::Response;
use leptos::prelude::*;
use leptos::task::spawn_local;
use plumb_shared::investigation::Investigation;
use plumb_shared::investigation::Kind;
use plumb_shared::investigation::Place;
use plumb_shared::investigation::evaluate;
use serde::Deserialize;
use serde_json::json;
use wasm_bindgen_futures::JsFuture;

use super::Desk;
use super::Sheet;
use super::kind_name;

const PROMPT: &str = "Use Plumb’s read_investigation. Act as a challenger. Find the strongest alternative explanation, check whether sources share an origin, and test how much a measured value or assumption must change to reverse the finding. Run evaluate_investigation. Preserve the original scenarios and cite primary sources for new claims. Submit a complete revised case with propose_investigation and explain the uncertainty. I will decide whether to accept it.";
const NETWORK: &str = "Could not contact Plumb. Check your connection and try again.";
const EXPIRED: &str = "Agent link expired or revoked. Create a new link to continue.";

#[derive(Clone)]
pub(super) struct Pair {
	token: String,
	expires: f64,
	snapshot: Investigation,
	proposal: Option<Investigation>,
}

#[derive(Deserialize)]
struct Grant {
	token: String,
	expires_in: u32,
}

#[derive(Deserialize)]
struct Reply {
	proposal: Option<Investigation>,
}

fn status(response: Response) -> Result<Response, &'static str> {
	match response.status() {
		200..=299 => Ok(response),
		401 => Err(EXPIRED),
		403 => Err("This origin cannot create an agent link. Check the server’s allowed origin."),
		413 => Err("Case too large for an agent link."),
		429 => Err("Too many requests. Wait a minute before trying again."),
		_ => Err("Plumb could not process the request. Check the server and case."),
	}
}

async fn grant(snapshot: Investigation) -> Result<Pair, &'static str> {
	let response = Request::post("/agent/pair")
		.json(&json!({"case":snapshot}))
		.map_err(|_| "Could not encode the case.")?
		.send()
		.await
		.map_err(|_| NETWORK)?;
	let grant: Grant = status(response)?
		.json()
		.await
		.map_err(|_| "Invalid pairing reply.")?;
	Ok(Pair {
		token: grant.token,
		expires: js_sys::Date::now() + f64::from(grant.expires_in) * 1000.,
		snapshot,
		proposal: None,
	})
}

async fn proposal(token: &str) -> Result<Option<Investigation>, &'static str> {
	let response = Request::get("/agent/proposal")
		.header("Authorization", &format!("Bearer {token}"))
		.send()
		.await
		.map_err(|_| NETWORK)?;
	let reply: Reply = status(response)?
		.json()
		.await
		.map_err(|_| "Could not read the proposal.")?;
	if let Some(case) = &reply.proposal {
		evaluate(case).map_err(|_| "The proposed investigation is invalid.")?;
	}
	Ok(reply.proposal)
}

pub(super) fn disconnect(desk: Desk) {
	let Some(pair) = desk.pair.try_update(Option::take).flatten() else {
		return;
	};
	spawn_local(async move {
		let result = Request::delete("/agent/pair")
			.header("Authorization", &format!("Bearer {}", pair.token))
			.send()
			.await;
		if !matches!(result, Ok(response) if response.ok() || response.status()==401) {
			desk.notice.try_set("Link removed here. Revocation could not be confirmed. The original snapshot may remain accessible until the link expires.".into());
		}
	});
}

pub(super) fn expire_links(desk: Desk) {
	Effect::new(move |_| {
		if let Some(deadline) = desk
			.pair
			.with(|link| link.as_ref().map(|pair| pair.expires))
		{
			let duration = Duration::from_millis((deadline - js_sys::Date::now()).max(0.) as u64);
			let timer = leptos::leptos_dom::helpers::set_timeout(
				move || {
					desk.pair.set(None);
					desk.notice.set(EXPIRED.into());
				},
				duration,
			);
			if let Ok(timer) = timer {
				on_cleanup(move || timer.clear());
			}
		}
	});
}

fn check(desk: Desk) {
	if desk.busy.get_untracked() {
		return;
	}
	desk.busy.set(true);
	desk.notice.set("Checking for a proposal…".into());
	let Some(pair) = desk.pair.get_untracked() else {
		desk.busy.set(false);
		return;
	};
	spawn_local(async move {
		let result = proposal(&pair.token).await;
		if desk.busy.try_set(false).is_some()
			|| !desk
				.pair
				.with_untracked(|p| p.as_ref().is_some_and(|p| p.token == pair.token))
		{
			return;
		}
		match result {
			Ok(reply) => {
				desk.notice.set(if reply.is_some() {
					String::new()
				} else {
					"No proposal yet.".into()
				});
				desk.pair.update(|p| {
					if let Some(p) = p {
						p.proposal = reply;
					}
				});
			}
			Err(error) => {
				if error == EXPIRED {
					desk.pair.set(None);
				}
				desk.notice.set(error.into());
			}
		}
	});
}

fn create(desk: Desk) {
	if desk.busy.get_untracked() {
		return;
	}
	desk.busy.set(true);
	desk.notice.set("Creating a private link…".into());
	let snapshot = desk.case.get_untracked();
	spawn_local(async move {
		let result = grant(snapshot).await;
		if desk.busy.try_set(false).is_some() {
			return;
		}
		match result {
			Ok(pair) => {
				let stale = desk.sheet.get_untracked() != Some(Sheet::Agent)
					|| desk.case.get_untracked() != pair.snapshot;
				desk.pair.set(Some(pair));
				desk.notice.set(String::new());
				if stale {
					disconnect(desk);
				}
			}
			Err(error) => desk.notice.set(error.into()),
		}
	});
}

fn copy(desk: Desk, label: &'static str, text: String) -> impl IntoView {
	let value = text.clone();
	view! {
		<div class="copy">
			<button on:click=move |_| {
				if !window().is_secure_context() {
					desk.notice.set("Select the text below and copy it manually. Clipboard access requires HTTPS or localhost.".into());
					return;
				}
				let promise = window().navigator().clipboard().write_text(&text);
				spawn_local(async move {
					let message = if JsFuture::from(promise).await.is_ok() {"Copied."} else {"Select the text below and copy it manually."};
					desk.notice.try_set(message.into());
				});
			}>{label}</button>
			<details><summary>"Show text"</summary><pre>{value}</pre></details>
		</div>
	}
}

struct Change {
	label: String,
	before: String,
	after: String,
}

// Match entries by position, as the case format does for evidence stances.
// Keep the exact values here, even when the instrument would round them.
fn changes(current: &Investigation, revised: &Investigation) -> Vec<Change> {
	let mut rows = Vec::new();
	let mut compare = |label: String, before: String, after: String| {
		if before != after {
			rows.push(Change {
				label,
				before,
				after,
			});
		}
	};
	let place = |p: &Place| format!("{} ({}°, {}°)", p.name, p.lat, p.lon);
	let observation = |case: &Investigation| {
		if case.kind == Kind::Horizon {
			return format!("{} ± {} m", case.observed, case.tolerance);
		}
		if case.observed < 60. {
			return format!("{} ± {} s", case.observed, case.tolerance);
		}
		let elapsed = super::measure(case.kind, case.observed.floor());
		let exact = case.observed.to_string();
		let fraction = exact.find('.').map_or("", |index| &exact[index..]);
		format!("{elapsed}{fraction} ± {} s", case.tolerance)
	};
	compare("Title".into(), current.title.clone(), revised.title.clone());
	compare(
		"Question".into(),
		current.question.clone(),
		revised.question.clone(),
	);
	compare(
		"Model".into(),
		kind_name(current.kind).into(),
		kind_name(revised.kind).into(),
	);
	compare(
		"Origin".into(),
		place(&current.origin),
		place(&revised.origin),
	);
	compare(
		"Destination".into(),
		place(&current.destination),
		place(&revised.destination),
	);
	let label = match (current.kind, revised.kind) {
		(Kind::Horizon, Kind::Horizon) => "Observer height",
		(Kind::Horizon, _) | (_, Kind::Horizon) => "Observation",
		_ => "Elapsed time",
	};
	compare(label.into(), observation(current), observation(revised));
	for i in 0..current.scenarios.len().max(revised.scenarios.len()) {
		let scenario = |case: &Investigation| {
			case.scenarios
				.get(i)
				.map(|s| {
					format!(
						"{} · {}–{} {}\n{}",
						s.name,
						s.low,
						s.high,
						super::units(case.kind),
						s.assumption
					)
				})
				.unwrap_or_default()
		};
		compare(
			format!("Scenario {}", i + 1),
			scenario(current),
			scenario(revised),
		);
	}
	for i in 0..current.evidence.len().max(revised.evidence.len()) {
		let source = |case: &Investigation| {
			case.evidence
				.get(i)
				.map(|e| {
					let mut lines = vec![
						e.source.clone(),
						e.note.clone(),
						format!("Group · {}", e.group),
					];
					if !e.url.is_empty() {
						lines.push(e.url.clone());
					}
					for (j, stance) in e.stances.iter().enumerate() {
						lines.push(format!("Scenario {} · {stance:?}", j + 1));
					}
					lines.join("\n")
				})
				.unwrap_or_default()
		};
		compare(
			format!("Evidence {}", i + 1),
			source(current),
			source(revised),
		);
	}
	rows
}

fn review(desk: Desk, revised: Investigation) -> impl IntoView {
	let current = desk.case.get_untracked();
	let report = evaluate(&revised).expect("validated proposal");
	let before = serde_json::to_string_pretty(&current).expect("validated case");
	let after = serde_json::to_string_pretty(&revised).expect("validated proposal");
	let changed = revised != current;
	let rows = changes(&current, &revised);
	view! {
		<section class="review">
			<div class="sheet-body">
				<h3>"Review proposal"</h3>
				<p>{if changed {
					"Compare the proposal with your current case, including any local edits."
				} else {
					"The proposed case is identical to your current case."
				}}</p>
				<dl class="changes">
					{rows.into_iter().map(|change| view! {
						<div>
							<dt>{change.label}</dt>
							<dd><small>"Current"</small>{if change.before.is_empty() { "Not present".into() } else { change.before }}</dd>
							<dd><small>"Proposed"</small>{if change.after.is_empty() { "Removed".into() } else { change.after }}</dd>
						</div>
					}).collect_view()}
				</dl>
				<h3>"Proposed findings"</h3>
				{revised.scenarios.iter().zip(&report.findings).map(|(s,f)| view! {
					<div class="line finding">
						<span>{format!("{} · {}–{} {}",s.name,s.low,s.high,super::units(revised.kind))}</span>
						<strong>{format!("{:?}",f.verdict)}</strong>
					</div>
				}).collect_view()}
				<details><summary>"Current case, including local edits"</summary><pre>{before}</pre></details>
				<details><summary>"Full proposed case"</summary><pre>{after}</pre></details>
				<p>"Accepting opens a new, unsaved copy and revokes this link. Your saved records stay unchanged."</p>
			</div>
			<div class="actions">
				<button class="danger" on:click=move |_| disconnect(desk)>"Reject & revoke"</button>
				<button class="primary" disabled=!changed on:click=move |_| desk.replace(revised.clone(),None,true)>
					{if changed {"Accept as new case"} else {"No changes"}}
				</button>
			</div>
		</section>
	}
}

pub(super) fn connection(desk: Desk) -> impl IntoView {
	let origin = window().location().origin().expect("browser origin");
	let endpoint = format!("{origin}/mcp");
	let title = desk.case.with_untracked(|case| case.title.clone());
	view! {
		<div class="agent">
			{move || match desk.pair.get() {
				None => view! {
					<div class="sheet-body">
						<h3>{title.clone()}</h3>
						<p>"Create a private link for a trusted MCP client to challenge this case and suggest a revision."</p>
						<p class="terms"><strong>"Access lasts 30 minutes. "</strong>
							"Anyone with the token can read this snapshot and propose changes. Later edits stay private. Only you can accept a proposal."
						</p>
						<p>"MCP endpoint · Streamable HTTP"</p>
						<code>{endpoint.clone()}</code>
					</div>
					<div class="actions">
						<button class="primary" disabled=move || desk.busy.get() on:click=move |_| create(desk)>"Create agent link"</button>
					</div>
				}.into_any(),
				Some(pair) => {
					let config = json!({"mcpServers":{"plumb":{"type":"http","url":endpoint,"headers":{"Authorization":format!("Bearer {}", pair.token)}}}});
					let config = serde_json::to_string_pretty(&config).expect("MCP config");
					let expiry = js_sys::Date::new(&pair.expires.into()).to_locale_time_string("en-GB");
					let setup = view! {
						<div class="sheet-body">
							<h3>{pair.snapshot.title}</h3>
							<p>{format!("Expires at {} local time. Revoke this link before sharing another snapshot.",String::from(expiry))}</p>
							<p class="terms">"Keep the token private. Paste the configuration into a trusted MCP client using Streamable HTTP."</p>
							{copy(desk,"Copy MCP configuration",config)}
							<p>"Send the prompt to your agent, then check here for its proposal."</p>
							{copy(desk,"Copy challenger prompt",PROMPT.into())}
						</div>
						<div class="actions">
							<button class="danger" on:click=move |_| disconnect(desk)>"Revoke link"</button>
							<button class="primary" disabled=move || desk.busy.get() on:click=move |_| check(desk)>"Check proposal"</button>
						</div>
					};
					if let Some(case) = pair.proposal {
						view! {
							<details class="link-settings"><summary>"Agent link & access"</summary>{setup}</details>
							{review(desk,case)}
						}.into_any()
					} else {
						setup.into_any()
					}
				}
			}}
		</div>
	}
}

#[cfg(test)]
mod tests {
	use plumb_shared::investigation::examples;

	use super::*;

	#[test]
	fn review_matches_local_edits_and_includes_added_and_removed_entries() {
		let current = examples().remove(0);
		assert!(changes(&current, &current).is_empty());
		let mut proposed = current.clone();
		proposed.observed += 0.001;
		proposed.destination.lon += 0.01;
		proposed.scenarios[1].assumption = "Changed assumption".into();
		proposed.evidence.pop();
		let rows = changes(&current, &proposed);
		assert_eq!(rows.len(), 4);
		assert_eq!(rows[0].label, "Destination");
		assert_eq!(rows[1].before, "02:52:59 ± 1 s");
		assert_eq!(rows[1].after, "02:52:59.001 ± 1 s");
		assert!(rows[2].after.contains("Changed assumption"));
		assert_eq!(rows[3].label, "Evidence 3");
		assert!(rows[3].after.is_empty());
		assert!(changes(&proposed, &current)[3].before.is_empty());
	}
}
