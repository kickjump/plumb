//! A case's guided playback, including the shared format's generated balance.

mod playback;
mod sequence;

use leptoskit::prelude::*;
use playback::Playback;
use playback::Timer;
use plumb_backend::rpc::cases::GetCase;
use plumb_engine::Verdict;
use plumb_shared::case::Author;
use plumb_shared::case::CaseDocument;
use plumb_shared::case::CaseSource;
use plumb_shared::case::Claim;
use plumb_shared::case::ClaimCheck;
use plumb_shared::case::ContraryEvidence;
use plumb_shared::case::GlobePosition;
use plumb_shared::case::HypothesisBalance;
use plumb_shared::case::NO_CONTRARY_EVIDENCE_NOTE;
use plumb_shared::case::WalkthroughStep;
use plumb_shared::records::CaseDetail;
use sequence::Content;
use sequence::sequence;

use super::data::Load;
use super::data::{self};
use super::globe;
use crate::globe::Overlay;
use crate::globe::Position;
use crate::globe::Scene;
use crate::globe::Tone;
use crate::globe::Vertex;
use crate::globe::WalkthroughShot;
use crate::routes::CaseRoute;
use crate::routes::ClaimRoute;
use crate::routes::Navigation;
use crate::routes::WalkthroughRoute;
use crate::ui::controls::ActionButton;
use crate::ui::controls::ButtonKind;
use crate::ui::icon::Glyph;
use crate::ui::icon::Icon;
use crate::ui::investigation::Body;
use crate::ui::investigation::Caption;
use crate::ui::investigation::CopyText;
use crate::ui::investigation::Loading;
use crate::ui::investigation::MapPin;
use crate::ui::investigation::Problem;
use crate::ui::investigation::Title;
use crate::ui::sheet::Detent;
use crate::ui::walkthrough::WalkthroughFrame;
use crate::ui::walkthrough::citation_label;
use crate::ui::walkthrough::claim_citation;
use crate::ui::walkthrough::evidence_square;
use crate::ui::walkthrough::notice;
use crate::ui::walkthrough::plot_tag;
use crate::ui::walkthrough::stop_label;

#[component]
pub fn WalkthroughPage(route: WalkthroughRoute, navigation: Navigation) -> Element {
	let query = data::rpc_query(&route.slug, {
		let slug = route.slug.clone();
		move || GetCase { slug: slug.clone() }
	});
	let load = data::load(query, || {
		remember_keyed(&route.slug, || offline_walkthrough(&route.slug)).get()
	});
	WalkthroughScreen(route, navigation, load, data::retry(query))
}

fn offline_walkthrough(slug: &str) -> Load<CaseDetail> {
	// The bundled documents were checked when admitted. Playback uses the authored
	// geography and citations, so opening it does not need to run the engine.
	plumb_shared::case::BUNDLED_CASES
		.iter()
		.filter_map(|json| CaseDocument::decode_json(json).ok())
		.find(|document| document.slug == slug)
		.map_or(Load::Error, |document| {
			Load::Offline(CaseDetail {
				document,
				public: true,
				findings: Default::default(),
			})
		})
}

#[component]
fn WalkthroughScreen(
	route: WalkthroughRoute,
	navigation: Navigation,
	load: Load<CaseDetail>,
	retry: impl Fn() + Send + Sync + 'static,
) -> Element {
	let case = CaseRoute {
		slug: route.slug.clone(),
		tab: None,
	};
	let close = navigation
		.link(case, "Close walkthrough")
		.class("w-11 h-11 shrink-0 items-center justify-center")
		.child(Icon(Glyph::Close, 20, crate::ui::theme::Tone::Ink));
	let status = |caption| {
		if globe::ready() {
			globe::present(globe::scene(
				format!("walkthrough:{}:loading", route.slug),
				None,
				Detent::Half,
				false,
				true,
			));
		}
		WalkthroughFrame(
			close.clone(),
			vec![],
			vec![],
			None,
			None,
			caption,
			View(),
			vec![],
			false,
			None,
		)
	};
	let offline = matches!(&load, Load::Offline(_));
	let detail = match load {
		Load::Ready(detail) | Load::Offline(detail) => detail,
		Load::Loading => return status(Loading("Loading walkthrough stops…".into())),
		Load::Missing => {
			return status(Body(vec![CopyText("This case could not be found.".into())]));
		}
		Load::Error => return status(Problem("This walkthrough could not load.".into(), retry)),
	};
	let document = &detail.document;
	let playback = match document.walkthrough_playback() {
		Ok(Some(playback)) if !playback.steps.is_empty() => playback,
		Ok(_) => return status(Body(vec![CopyText("This case has no walkthrough.".into())])),
		Err(_) => {
			return status(Problem(
				"Some walkthrough evidence could not be loaded.".into(),
				retry,
			));
		}
	};
	let stops = sequence(&playback.steps);
	let schedule: Vec<_> = stops.iter().map(|stop| stop.timing()).collect();
	let authored = schedule.iter().filter(|stop| !stop.insert).count();
	let inserts = stops.len() - authored;
	let total = schedule
		.iter()
		.map(|stop| stop.duration)
		.sum::<std::time::Duration>();
	let schedule = std::sync::Arc::new(schedule);

	// Only an address opened from outside the player creates a fresh cursor.
	// The rail uses seek on the existing cursor so unread inserts stay visible.
	let key = (&route.slug, &route.stop, &schedule);
	let state = remember_keyed(&key, || Playback::at(&schedule, route.stop.as_deref()));
	let timer = remember_keyed(&key, Timer::default);
	let cursor = state.get();
	let index = cursor.index;
	let stop = stops[index];
	let stop_link = |i: usize, rail: bool| {
		let stop = stops[i];
		let label = stop.label();
		let seek_schedule = std::sync::Arc::clone(&schedule);
		let rows = match stop.content {
			Content::Author => None,
			Content::Insert { balance, .. } => Some(balance.iter().map(row_count).sum()),
		};
		let detail = match stop.content {
			Content::Author => format!("{} · {}", stop.scene.caption, mmss(schedule[i].duration)),
			Content::Insert { balance, .. } => {
				balance
					.iter()
					.map(|group| {
						let count = row_count(group);
						let against = if count == 0 {
							"none recorded".into()
						} else {
							format!("{count} against")
						};
						format!("{}: {against}", group.hypothesis.title)
					})
					.collect::<Vec<_>>()
					.join(" · ")
			}
		};
		// The rail seeks within this cursor. Router links register their own
		// press handler which would restart it at the destination URL.
		let link = Pressable(if rail {
			label.clone()
		} else {
			format!("Jump to {label}")
		})
		.test_id(if rail {
			format!("walkthrough-rail-{i}")
		} else {
			format!("walkthrough-list-{i}")
		})
		.on_press(move || {
			timer.set(Timer::default());
			state.update(|cursor| cursor.seek(i, &seek_schedule));
		})
		.aria_current(if i == index {
			leptoskit::native::Current::Step
		} else {
			leptoskit::native::Current::False
		})
		.child(stop_label(label, detail, rows, rail, i == index));
		match (rail, rows) {
			(true, None) => {
				link.class("basis-0 min-w-[20px]").with_style(|style| {
					style.flex_grow = schedule[i].duration.as_secs_f32();
				})
			}
			(true, Some(_)) => link.class("w-7 shrink-0"),
			_ => link,
		}
	};
	let rail = (0..stops.len())
		.map(|index| stop_link(index, true))
		.collect();
	let list = (0..stops.len())
		.map(|index| stop_link(index, false))
		.collect();
	let prev = index.checked_sub(1).map(|previous| stops[previous].label());
	let next = stops.get(index + 1).map(|step| step.label());
	let transport = vec![
		ActionButton(
			prev.as_deref().map_or_else(
				|| "Previous".into(),
				|label| format!("Back to {}", control_label(label)),
			),
			ButtonKind::Quiet,
			prev.is_some(),
			move || {
				timer.set(Timer::default());
				state.update(|cursor| cursor.go_to(index.saturating_sub(1)));
			},
		),
		ActionButton(
			if cursor.playing() { "Pause" } else { "Play" }.into(),
			ButtonKind::Primary,
			true,
			{
				let slug = route.slug.clone();
				let schedule = std::sync::Arc::clone(&schedule);
				move || {
					if state.get_untracked().playing() {
						timer.set(Timer::default());
						state.update(|cursor| cursor.pause(leptoskit::query::now_ms()));
					} else {
						state.update(Playback::play);
						timer.set(playback::start(
							state,
							slug.clone(),
							schedule.as_ref().clone(),
						));
					}
				}
			},
		),
		ActionButton(
			next.as_deref().map_or_else(
				|| "Next".into(),
				|label| format!("Next: {}", control_label(label)),
			),
			ButtonKind::Quiet,
			next.is_some(),
			{
				let len = stops.len();
				move || {
					timer.set(Timer::default());
					state.update(|cursor| cursor.go_to((index + 1).min(len - 1)));
				}
			},
		),
	];

	let current_scene = stop.scene;
	let mut scene = globe::scene(
		format!("walkthrough:{}:{}", route.slug, current_scene.id),
		None,
		Detent::Half,
		false,
		false,
	);
	let pins = if globe::ready() {
		let camera = &current_scene.camera;
		scene.shot = Some(WalkthroughShot {
			position: Position::new(
				camera.place.point.lat_deg,
				camera.place.point.lon_deg,
				camera.height_m,
			),
			heading: camera.heading_deg,
			tilt: camera.tilt_deg,
		});
		scene.time = Some(current_scene.moment.timestamp_millis() as f64 / 1000.0);
		let pins = add_step(&mut scene, current_scene, &detail, &navigation);
		globe::present(scene);
		pins
	} else {
		vec![]
	};

	let author = if document.authors.is_empty() {
		"No author declared on this case".into()
	} else {
		format!(
			"Written by {}",
			document
				.authors
				.iter()
				.map(|author| {
					match author {
						Author::Person { name } => name.clone(),
						Author::Agent { name, model } => format!("{name} ({model})"),
					}
				})
				.collect::<Vec<_>>()
				.join(", ")
		)
	};
	let inserted = matches!(stop.content, Content::Insert { .. });
	let head = match stop.content {
		Content::Author => AuthoredHeader(current_scene, stop.ordinal, authored),
		Content::Insert { balance, closing } => InsertHeader(stop.ordinal, balance.len(), closing),
	};
	let details = match stop.content {
		Content::Author => AuthoredDetails(&detail, current_scene, &navigation),
		Content::Insert { balance, closing } => {
			InsertDetails(document, balance, stop.ordinal, closing)
		}
	};
	let facts = format!(
		"{authored} stops by the author, {inserts} inserts by Plumb · {}",
		mmss(total)
	);
	let controls = View()
		.class("gap-1")
		.child(
			View()
				.class("flex-row items-center gap-1")
				.child(close)
				.child(
					View()
						.class("flex-1 gap-1")
						.child(CopyText(playback.title.into()).class("font-semibold"))
						.child(Caption("The author's account, not a Plumb finding".into())),
				),
		)
		.child(Title("Walkthrough".into()).class("hidden min-[1000px]:flex"))
		.child(Caption(author))
		.child(Caption(facts))
		.children(offline.then(|| Caption("Offline · bundled case".into())));
	let imagery = crate::globe::GlobeHandle::current().and_then(crate::globe::GlobeHandle::imagery);
	let moment = View()
		.class("gap-1")
		.child(CopyText(
			current_scene
				.moment
				.format("%H:%M:%S UTC · %a %e %b %Y")
				.to_string(),
		))
		.child(Caption(current_scene.camera.place.label.clone()))
		.children(imagery.map(|label| Caption(label.caption)))
		.child(notice("Simulation, not footage"));
	let pause = if cursor.paused_jump {
		Some("Your jump paused here at an unread insert.")
	} else if inserted && !cursor.playing() {
		Some("Paused on Plumb's insert")
	} else {
		None
	};
	WalkthroughFrame(
		controls,
		rail,
		list,
		Some(moment),
		Some(head),
		details,
		View()
			.class("gap-1")
			.children(pause.map(|message| Caption(message.into()).test_id("walkthrough-paused")))
			.child(
				View()
					.class("flex-row flex-wrap items-center gap-1")
					.children(transport),
			),
		pins,
		inserted,
		(!inserted).then_some(stop.ordinal),
	)
}

fn control_label(label: &str) -> String {
	label.to_ascii_lowercase()
}

fn mmss(duration: std::time::Duration) -> String {
	let seconds = duration.as_secs();
	format!("{}:{:02}", seconds / 60, seconds % 60)
}

#[component]
fn AuthoredHeader(step: &WalkthroughStep, ordinal: usize, total: usize) -> Element {
	View()
		.class("gap-2 px-4 pt-3 pb-1")
		.child(
			Caption(format!("Stop {ordinal} of {total} · the author's words"))
				.test_id("walkthrough-position"),
		)
		.child(
			CopyText(step.caption.clone())
				.class("font-semibold")
				.test_id("walkthrough-step-caption"),
		)
}

#[component]
fn AuthoredDetails(
	detail: &CaseDetail,
	step: &WalkthroughStep,
	navigation: &Navigation,
) -> Element {
	let document = &detail.document;
	let scope = (&document.slug, &step.id);
	let mut items = Vec::new();
	items.extend(step.narration.iter().enumerate().map(|(index, sentence)| {
		View()
			.class("gap-1")
			.child(CopyText(sentence.text.clone()))
			.children(
				sentence
					.claim_ids
					.iter()
					.filter_map(|id| {
						document
							.claims
							.iter()
							.enumerate()
							.find(|(_, claim)| &claim.id == id)
					})
					.map(|(number, claim)| {
						citation_route(navigation, document, claim).child(claim_citation(
							number + 1,
							claim.statement.clone(),
							detail
								.findings
								.get(&claim.id)
								.map(|finding| finding.verdict),
						))
					}),
			)
			.children(
				sentence
					.source_ids
					.iter()
					.filter_map(|id| document.source(id))
					.map(|source| source_link(source, &(scope, index))),
			)
	}));
	if !step.visible_claim_ids.is_empty() {
		let assumptions = document
			.claims
			.iter()
			.filter(|claim| step.visible_claim_ids.contains(&claim.id))
			.map(|claim| {
				let row = View().child(claim_link(navigation, document, claim));
				match &claim.check {
					ClaimCheck::Physics(check) => {
						row.children(super::claim::dial_specs(check).into_iter().map(|dial| {
							CopyText(format!("{}: {}", dial.label, dial.format(dial.reported)))
						}))
					}
					ClaimCheck::Evidence(_) => row,
				}
			});
		items.push(
			View()
				.class("gap-1")
				.child(CopyText("Under these assumptions".into()).class("font-semibold"))
				.children(assumptions),
		);
	}
	Body(items)
}

#[component]
fn InsertHeader(ordinal: usize, explanations: usize, closing: bool) -> Element {
	let kicker = if closing {
		"After the last stop · explanations no stop presented".into()
	} else {
		format!("After stop {ordinal} · Plumb inserts this from the case's own evidence table")
	};
	let context = if closing {
		"These are the rows the table marks as not fitting each explanation.".into()
	} else {
		let explanation = if explanations == 1 {
			"explanation"
		} else {
			"explanations"
		};
		format!(
			"Stop {ordinal} presents {explanations} {explanation}. These are the rows the table marks as not fitting each one."
		)
	};
	View()
		.class("gap-1 px-4 pt-5 pb-1")
		.child(Caption(kicker).test_id("walkthrough-position"))
		.child(Title("What doesn't fit".into()))
		.child(Caption(context))
}

fn row_count(balance: &HypothesisBalance<'_>) -> usize {
	match &balance.contrary {
		ContraryEvidence::NoneRecorded => 0,
		ContraryEvidence::Rows(rows) => rows.len(),
	}
}

#[component]
fn InsertDetails<'a>(
	document: &CaseDocument,
	balances: &'a [HypothesisBalance<'a>],
	ordinal: usize,
	closing: bool,
) -> Element {
	let scope = (&document.slug, ordinal, closing);
	let mut items: Vec<_> = balances
		.iter()
		.map(|balance| {
			let count = row_count(balance);
			let count_label = match count {
				0 => "nothing in the table".into(),
				1 => "1 row in the table".into(),
				_ => format!("{count} rows in the table"),
			};
			let row = |square, contents| {
				View()
					.class("flex-row items-start gap-2")
					.child(square)
					.child(contents)
			};
			let rows = match &balance.contrary {
				ContraryEvidence::NoneRecorded => {
					vec![row(
						evidence_square(None),
						CopyText(NO_CONTRARY_EVIDENCE_NOTE.into()).class("flex-1"),
					)]
				}
				ContraryEvidence::Rows(rows) => {
					rows.iter()
						.map(|evidence| {
							let letter = document
								.evidence
								.rows()
								.position(|row| row.id.as_deref() == Some(evidence.id))
								.map(crate::ui::evidence_matrix::letter);
							let contents = View()
								.class("flex-1 gap-1")
								.child(CopyText(evidence.row.observation.text.clone()))
								.children(evidence.sources.iter().map(|source| {
									source_link(
										source,
										&(scope, &balance.hypothesis.id, evidence.id),
									)
								}));
							row(evidence_square(letter), contents)
						})
						.collect()
				}
			};
			View()
				.class("gap-1")
				.test_id("walkthrough-balance")
				.child(
					CopyText(format!(
						"Against “{}” · {count_label}",
						balance.hypothesis.title
					))
					.class("font-semibold")
					.role(leptoskit::native::Role::Heading)
					.aria_level(2),
				)
				.children(rows)
		})
		.collect();
	let when = if closing {
		"at the end".into()
	} else {
		format!("whenever stop {ordinal} is played")
	};
	items.push(Caption(format!("Written by Plumb from the case's own evidence table and shown {when}. The author can't remove it.")));
	Body(items)
}

fn claim_link(navigation: &Navigation, document: &CaseDocument, claim: &Claim) -> Element {
	citation_route(navigation, document, claim).child(citation_label(claim.statement.clone()))
}

fn citation_route(navigation: &Navigation, document: &CaseDocument, claim: &Claim) -> Element {
	navigation
		.link(
			ClaimRoute {
				slug: document.slug.clone(),
				claim: claim.id.clone(),
			},
			claim.statement.clone(),
		)
		.class("min-h-11 justify-center")
}

fn source_link(source: &CaseSource, location: &impl std::hash::Hash) -> Element {
	let title = source.title.clone();
	let pressable = Pressable(title.clone())
		.class("min-h-11 justify-center")
		.child(citation_label(title));
	if let Some(url) = &source.url
		&& (url.starts_with("https://") || url.starts_with("http://"))
	{
		return pressable
			.href(url.clone())
			.target(leptoskit::native::LinkTarget::NewTab);
	}
	let expanded = remember_keyed(&(location, &source.id), || false);
	let open = expanded.get();
	View()
		.child(
			pressable
				.aria_expanded(open)
				.on_press(move || expanded.update(|open| *open = !*open)),
		)
		.children(open.then(|| {
			source.excerpt.as_ref().map_or_else(
				|| {
					Caption(format!(
						"Recorded {}",
						source.retrieved_at.format("%e %b %Y")
					))
				},
				|excerpt| Caption(excerpt.clone()),
			)
		}))
}

fn add_step(
	scene: &mut Scene,
	step: &WalkthroughStep,
	detail: &CaseDetail,
	navigation: &Navigation,
) -> Vec<Element> {
	let document = &detail.document;
	scene.overlays.extend(step.paths.iter().map(|path| {
		Overlay::Path {
			points: path
				.points
				.iter()
				.copied()
				.map(|point| {
					Vertex {
						position: point_position(point),
						time: None,
					}
				})
				.collect(),
			altitude_scale: 1.0,
			tone: if path.dashed {
				Tone::WalkthroughEstimate
			} else {
				Tone::Reported
			},
		}
	}));
	scene.overlays.extend(step.marks.iter().map(|mark| {
		let position = point_position(mark.position);
		match mark.radius_m {
			Some(radius_m) => {
				Overlay::Ring {
					centre: position,
					radius_m,
					tone: Tone::Context,
				}
			}
			None => {
				Overlay::Dot {
					position,
					tone: Tone::Context,
				}
			}
		}
	}));
	let mut pins: Vec<_> = document
		.claims
		.iter()
		.enumerate()
		.filter(|(_, claim)| step.visible_claim_ids.contains(&claim.id))
		.map(|(index, claim)| {
			let pin = globe::pin_id(scene.pins.len());
			globe::add_pin(scene, &claim.place);
			let verdict = detail
				.findings
				.get(&claim.id)
				.map_or(Verdict::CantTell, |finding| finding.verdict);
			let navigation = navigation.clone();
			let route = ClaimRoute {
				slug: document.slug.clone(),
				claim: claim.id.clone(),
			};
			MapPin(
				pin,
				(index + 1).to_string(),
				claim.statement.clone(),
				verdict,
				move || navigation.navigate(route.clone()),
			)
		})
		.collect();
	let mut tag = |position, label, attribution| {
		let id = globe::pin_id(scene.pins.len());
		scene.pins.push(position);
		pins.push(plot_tag(id, label, attribution));
	};
	for path in &step.paths {
		if let Some(point) = path.points.get(path.points.len() / 2) {
			tag(
				point_position(*point),
				path.label.clone(),
				"Author's plot · simulation, not footage",
			);
		}
	}
	for mark in &step.marks {
		tag(
			point_position(mark.position),
			mark.label.clone(),
			"Author's plot",
		);
	}
	pins
}

fn point_position(point: GlobePosition) -> Position {
	Position::new(point.lat_deg, point.lon_deg, point.altitude_m)
}

#[cfg(test)]
mod tests {
	use leptoskit_router::Routable;
	use leptoskit_testing::Finder;
	use leptoskit_testing::Queries;
	use leptoskit_testing::WidgetTester;
	use plumb_shared::case::Hypothesis;

	use super::*;
	use crate::routes::Route;

	fn case() -> CaseDetail {
		match offline_walkthrough("starship-flight-15") {
			Load::Offline(case) => case,
			_ => panic!("the Starship walkthrough is bundled"),
		}
	}

	fn screen(case: CaseDetail, route: WalkthroughRoute) -> WidgetTester {
		screen_at(case, route, 1440.0, 900.0)
	}

	fn screen_at(
		case: CaseDetail,
		route: WalkthroughRoute,
		width: f32,
		height: f32,
	) -> WidgetTester {
		let navigation = Navigation::new(route);
		let remembered = leptoskit::native::remember::ScreenState::new();
		remembered.provide();
		WidgetTester::new(
			move || {
				remembered.build(|| {
					let Route::WalkthroughRoute(route) = navigation.current() else {
						return View();
					};
					WalkthroughScreen(route, navigation.clone(), Load::Ready(case.clone()), || {})
				})
			},
			width,
			height,
		)
		.unwrap()
	}

	fn route(stop: Option<&str>) -> WalkthroughRoute {
		WalkthroughRoute {
			slug: "starship-flight-15".into(),
			stop: stop.map(str::to_owned),
		}
	}

	#[test]
	fn the_screen_renders_the_shared_sequence_and_generated_closing_balance() {
		let _owner = crate::ui::testing::owner();
		let mut case = case();
		case.document.hypotheses.push(Hypothesis {
			id: "unmentioned".into(),
			title: "An unmentioned explanation".into(),
			description: "The authored walkthrough did not consider this explanation.".into(),
		});
		let tester = screen(case, route(Some("~balance")));
		tester
			.get_by_text("After the last stop · explanations no stop presented")
			.unwrap();
		tester
			.get_by_text("Against “An unmentioned explanation” · nothing in the table")
			.unwrap();
		tester.get_by_text(NO_CONTRARY_EVIDENCE_NOTE).unwrap();
		assert!(tester.get_by_test_id("walkthrough-step-caption").is_err());
	}

	#[test]
	fn an_insert_shows_contrary_rows_and_their_citations_or_the_shared_notice() {
		let _owner = crate::ui::testing::owner();
		let case = case();
		let source = case
			.document
			.evidence
			.rows()
			.find(|row| row.observation.text.starts_with("Friday: Huot"))
			.and_then(|row| case.document.source(&row.observation.source_ids[0]))
			.unwrap();
		let source = source.title.clone();
		let row = case
			.document
			.evidence
			.rows()
			.find(|row| row.observation.text.starts_with("Friday: Huot"))
			.unwrap()
			.observation
			.text
			.clone();
		let mut tester = screen(case, route(Some("booster-loss")));
		assert!(tester.get_by_test_id("walkthrough-balance").is_err());
		tester
			.tap(&Finder::label("Next: what doesn't fit"))
			.unwrap();
		assert_eq!(
			tester
				.get_all_by_test_id("walkthrough-balance")
				.unwrap()
				.len(),
			2
		);
		tester.get_by_text(&row).unwrap();
		assert!(!tester.get_all_by_label(&source).unwrap().is_empty());
		tester.get_by_text(NO_CONTRARY_EVIDENCE_NOTE).unwrap();
	}

	#[test]
	fn a_deep_link_opens_paused_and_the_controls_move_between_stops() {
		let _owner = crate::ui::testing::owner();
		let Route::WalkthroughRoute(route) =
			Route::parse("/walkthrough?slug=starship-flight-15&stop=booster-loss").unwrap()
		else {
			panic!("the URL opens the walkthrough");
		};
		let mut tester = screen(case(), route);
		tester
			.get_by_text("Stop 3 of 8 · the author's words")
			.unwrap();
		tester.get_by_label("Play").unwrap();

		tester.tap(&Finder::label("Play")).unwrap();
		tester.get_by_label("Pause").unwrap();
		tester.tap(&Finder::label("Pause")).unwrap();
		tester.get_by_label("Play").unwrap();
		tester
			.get_by_text("Stop 3 of 8 · the author's words")
			.unwrap();

		tester
			.tap(&Finder::label("Next: what doesn't fit"))
			.unwrap();
		tester.get_by_text("Paused on Plumb's insert").unwrap();
		tester.tap(&Finder::label("Back to stop 3")).unwrap();
		tester
			.get_by_text("Stop 3 of 8 · the author's words")
			.unwrap();
	}

	#[test]
	fn a_rail_jump_pauses_on_each_unread_insert_on_the_way() {
		let _owner = crate::ui::testing::owner();
		let mut tester = screen(case(), route(None));
		let last = Finder::label("Stop 8");
		tester.tap(&last).unwrap();
		tester
			.get_by_text("Your jump paused here at an unread insert.")
			.unwrap();
		tester
			.get_by_text("After stop 3 · Plumb inserts this from the case's own evidence table")
			.unwrap();
		tester.tap(&last).unwrap();
		tester
			.get_by_text("After stop 6 · Plumb inserts this from the case's own evidence table")
			.unwrap();
		tester.tap(&last).unwrap();
		tester
			.get_by_text("After stop 7 · Plumb inserts this from the case's own evidence table")
			.unwrap();
		tester.tap(&last).unwrap();
		tester
			.get_by_text("Stop 8 of 8 · the author's words")
			.unwrap();
	}

	#[test]
	fn phone_readers_can_open_the_rest_of_an_authored_stop() {
		let _owner = crate::ui::testing::owner();
		let mut tester = screen_at(case(), route(Some("booster-loss")), 390.0, 844.0);
		tester.tap(&Finder::label("The rest of stop 3")).unwrap();
		tester.get_by_label("Show less").unwrap();
		tester.tap(&Finder::label("Show less")).unwrap();
		tester.get_by_label("The rest of stop 3").unwrap();
		tester
			.tap(&Finder::label("Next: what doesn't fit"))
			.unwrap();
		assert!(tester.get_by_test_id("walkthrough-more").is_err());
	}

	#[test]
	fn reduced_motion_cuts_to_the_next_camera() {
		assert_eq!(crate::globe::move_seconds(true, true), 0.0);
		assert_eq!(crate::globe::move_seconds(true, false), 2.4);
	}

	#[test]
	fn a_citation_without_a_url_opens_its_plain_text_record() {
		let _owner = crate::ui::testing::owner();
		let mut source = case().document.source("plumb-derived").unwrap().clone();
		let excerpt = "<b>Recorded figure</b> [other report](https://example.test)";
		source.excerpt = Some(excerpt.into());
		let title = source.title.clone();
		let remembered = leptoskit::native::remember::ScreenState::new();
		remembered.provide();
		let mut tester = WidgetTester::new(
			move || remembered.build(|| source_link(&source, &"liftoff-second-sentence")),
			390.0,
			844.0,
		)
		.unwrap();
		assert!(tester.get_by_text(excerpt).is_err());
		tester.tap(&Finder::label(title)).unwrap();
		tester.get_by_text(excerpt).unwrap();
		assert!(tester.get_by_label("other report").is_err());
	}
}
