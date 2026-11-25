//! A case's guided playback, including the shared format's generated balance.

mod playback;

use leptoskit::prelude::*;
use playback::Playback;
use playback::Timer;
use playback::caption_duration;
use playback::stop_id;
use plumb_backend::rpc::cases::GetCase;
use plumb_engine::Verdict;
use plumb_shared::case::Author;
use plumb_shared::case::CaseDocument;
use plumb_shared::case::CaseSource;
use plumb_shared::case::Claim;
use plumb_shared::case::ClaimCheck;
use plumb_shared::case::ContraryEvidence;
use plumb_shared::case::GlobePosition;
use plumb_shared::case::NO_CONTRARY_EVIDENCE_NOTE;
use plumb_shared::case::PlaybackStep;
use plumb_shared::case::WalkthroughStep;
use plumb_shared::records::CaseDetail;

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
use crate::ui::investigation::Body;
use crate::ui::investigation::Caption;
use crate::ui::investigation::CopyText;
use crate::ui::investigation::Inset;
use crate::ui::investigation::Loading;
use crate::ui::investigation::MapPin;
use crate::ui::investigation::Problem;
use crate::ui::investigation::Section;
use crate::ui::investigation::Title;
use crate::ui::sheet::Detent;
use crate::ui::walkthrough::WalkthroughFrame;
use crate::ui::walkthrough::citation_label;
use crate::ui::walkthrough::notice;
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
	let close = case_link(&navigation, &case, "Close walkthrough");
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
		WalkthroughFrame(close.clone(), vec![], None, caption, vec![], vec![])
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
	let steps = &playback.steps;
	let schedule: Vec<_> = steps
		.iter()
		.map(|step| (stop_id(step).to_owned(), caption_duration(step)))
		.collect();
	// A new deep link or a replaced sequence gets a fresh, paused cursor. The
	// timer is disposed with this screen's remembered state when a link leaves it.
	let key = (&route.slug, &route.stop, &schedule);
	let state = remember_keyed(&key, || Playback::at(steps, route.stop.as_deref()));
	let timer = remember_keyed(&key, Timer::default);
	let cursor = state.get();
	let step = &steps[cursor.index];
	let total = steps.len();
	let index = cursor.index;
	let stop_links = steps
		.iter()
		.enumerate()
		.map(|(i, step)| {
			let title = format!("{}. {}", i + 1, stop_title(step));
			let target = WalkthroughRoute {
				slug: route.slug.clone(),
				stop: Some(stop_id(step).into()),
			};
			navigation
				.link_replace(target.clone(), title.clone())
				.test_id("walkthrough-stop-link")
				.on_press({
					let navigation = navigation.clone();
					let same_route = target == route;
					move || {
						timer.set(Timer::default());
						if same_route {
							state.update(|cursor| cursor.go_to(i));
						} else {
							navigation.replace(target.clone());
						}
					}
				})
				.aria_current(if i == index {
					leptoskit::native::Current::Step
				} else {
					leptoskit::native::Current::False
				})
				.child(stop_label(title, i == index))
		})
		.collect();
	let transport = vec![
		ActionButton("Previous".into(), ButtonKind::Quiet, index > 0, move || {
			timer.set(Timer::default());
			state.update(|cursor| cursor.go_to(index.saturating_sub(1)));
		}),
		ActionButton(
			if cursor.playing() { "Pause" } else { "Play" }.into(),
			ButtonKind::Primary,
			true,
			{
				let slug = route.slug.clone();
				move || {
					if state.get_untracked().playing() {
						timer.set(Timer::default());
						state.update(|cursor| cursor.pause(leptoskit::query::now_ms()));
					} else {
						state.update(Playback::play);
						timer.set(playback::start(state, slug.clone(), schedule.clone()));
					}
				}
			},
		),
		ActionButton(
			"Next".into(),
			ButtonKind::Quiet,
			index + 1 < total,
			move || {
				timer.set(Timer::default());
				state.update(|cursor| cursor.go_to((index + 1).min(total - 1)));
			},
		),
		case_link(&navigation, &case, "Open the case"),
	];

	let mut scene = globe::scene(
		format!("walkthrough:{}:{}", route.slug, stop_id(step)),
		None,
		Detent::Half,
		false,
		false,
	);
	let pins = if globe::ready() {
		let camera_stop = steps[..=index].iter().rev().find_map(|step| {
			match step {
				PlaybackStep::Authored { step, .. } => Some(*step),
				PlaybackStep::ClosingBalance(_) => None,
			}
		});
		if let Some(camera_stop) = camera_stop {
			let camera = &camera_stop.camera;
			scene.shot = Some(WalkthroughShot {
				position: Position::new(
					camera.place.point.lat_deg,
					camera.place.point.lon_deg,
					camera.height_m,
				),
				heading: camera.heading_deg,
				tilt: camera.tilt_deg,
			});
			scene.time = Some(camera_stop.moment.timestamp_millis() as f64 / 1000.0);
		}
		let pins = match step {
			PlaybackStep::Authored { step, .. } => add_step(&mut scene, step, &detail, &navigation),
			PlaybackStep::ClosingBalance(_) => vec![],
		};
		globe::present(scene);
		pins
	} else {
		vec![]
	};

	let meta = format!(
		"{} · {}{}",
		playback.title,
		duration_label(steps),
		if document.illustrative {
			" · illustrative"
		} else {
			""
		}
	);
	let author = if document.authors.is_empty() {
		"No authors declared".into()
	} else {
		format!(
			"Case authors: {}",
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
	WalkthroughFrame(
		View()
			.class("gap-1")
			.child(close)
			.child(CopyText(meta))
			.child(Caption(author)),
		stop_links,
		Some(StopHeader(step, index, total, offline)),
		StopDetails(document, step, &navigation),
		transport,
		pins,
	)
}

fn case_link(navigation: &Navigation, case: &CaseRoute, label: &str) -> Element {
	navigation
		.link(case.clone(), label)
		.class("min-h-11 justify-center px-2")
		.child(citation_label(label.into()))
}

fn stop_title(step: &PlaybackStep<'_>) -> String {
	match step {
		PlaybackStep::Authored { step, .. } => {
			let mut name = step.id.replace('-', " ");
			if let Some(first) = name.get_mut(..1) {
				first.make_ascii_uppercase();
			}
			name
		}
		PlaybackStep::ClosingBalance(_) => "Closing balance".into(),
	}
}

fn duration_label(steps: &[PlaybackStep<'_>]) -> String {
	let total = steps
		.iter()
		.map(caption_duration)
		.sum::<std::time::Duration>()
		.as_secs();
	format!("{}:{:02}", total / 60, total % 60)
}

#[component]
fn StopHeader<'a>(
	stop: &'a PlaybackStep<'a>,
	index: usize,
	total: usize,
	offline: bool,
) -> Element {
	let mut items = vec![
		Caption(format!("{} of {total}", index + 1)).test_id("walkthrough-position"),
		Title(stop_title(stop)),
		notice("Simulation, not footage"),
	];
	if offline {
		items.push(Caption("Offline · bundled case".into()));
	}
	if let PlaybackStep::Authored { step, .. } = stop {
		items.push(Caption(format!(
			"{} · {}",
			step.camera.place.label,
			step.moment.format("%e %b %Y, %H:%M:%S UTC")
		)));
		items.push(CopyText(step.caption.clone()).test_id("walkthrough-step-caption"));
	}
	View().class("gap-2 px-4 pt-3 pb-1").children(items)
}

#[component]
fn StopDetails<'a>(
	document: &CaseDocument,
	stop: &'a PlaybackStep<'a>,
	navigation: &Navigation,
) -> Element {
	let scope = (&document.slug, stop_id(stop));
	let mut items = Vec::new();
	items.extend(stop.balance().iter().map(|balance| {
		let rows = match &balance.contrary {
			ContraryEvidence::NoneRecorded => vec![CopyText(NO_CONTRARY_EVIDENCE_NOTE.into())],
			ContraryEvidence::Rows(rows) => {
				rows.iter()
					.map(|evidence| {
						View()
							.class("gap-1")
							.child(CopyText(evidence.row.observation.text.clone()))
							.children(evidence.sources.iter().map(|source| {
								source_link(source, &(scope, &balance.hypothesis.id, evidence.id))
							}))
					})
					.collect()
			}
		};
		Inset(vec![
			Caption("Generated balance".into()),
			CopyText(format!(
				"Evidence that does not fit: {}",
				balance.hypothesis.title
			))
			.class("font-semibold")
			.role(leptoskit::native::Role::Heading)
			.aria_level(2),
			View().class("gap-2").children(rows),
		])
		.test_id("walkthrough-balance")
	}));
	if let PlaybackStep::Authored { step, .. } = stop {
		items.extend(step.narration.iter().enumerate().map(|(index, sentence)| {
			View()
				.class("gap-1")
				.child(CopyText(sentence.text.clone()))
				.children(
					sentence
						.claim_ids
						.iter()
						.filter_map(|id| document.claims.iter().find(|c| &c.id == id))
						.map(|claim| claim_link(navigation, document, claim)),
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
			items.push(Section(
				"Under these assumptions".into(),
				document
					.claims
					.iter()
					.filter(|claim| step.visible_claim_ids.contains(&claim.id))
					.map(|claim| {
						let row = View().child(claim_link(navigation, document, claim));
						let ClaimCheck::Physics(check) = &claim.check else {
							return row;
						};
						row.children(super::claim::dial_specs(check).into_iter().map(|dial| {
							CopyText(format!("{}: {}", dial.label, dial.format(dial.reported)))
						}))
					})
					.collect(),
			));
		}
		let labels: Vec<_> = step
			.paths
			.iter()
			.map(|path| path.label.as_str())
			.chain(step.marks.iter().map(|mark| mark.label.as_str()))
			.collect();
		if !labels.is_empty() {
			items.push(Caption(format!("On the globe: {}", labels.join(" · "))));
		}
	}
	Body(items)
}

fn claim_link(navigation: &Navigation, document: &CaseDocument, claim: &Claim) -> Element {
	navigation
		.link(
			ClaimRoute {
				slug: document.slug.clone(),
				claim: claim.id.clone(),
			},
			claim.statement.clone(),
		)
		.class("min-h-11 justify-center")
		.child(citation_label(claim.statement.clone()))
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
	document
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
		.collect()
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
			1440.0,
			900.0,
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
		tester.get_by_text("9 of 9").unwrap();
		tester
			.get_by_text("Evidence that does not fit: An unmentioned explanation")
			.unwrap();
		tester.get_by_text(NO_CONTRARY_EVIDENCE_NOTE).unwrap();
		assert!(tester.get_by_test_id("walkthrough-step-caption").is_err());
	}

	#[test]
	fn an_authored_stop_shows_contrary_rows_and_their_citations_or_the_shared_notice() {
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
		let tester = screen(case, route(Some("booster-loss")));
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
		tester.get_by_text("3 of 8").unwrap();
		tester.get_by_label("Play").unwrap();

		tester.tap(&Finder::label("Play")).unwrap();
		tester.get_by_label("Pause").unwrap();
		tester.tap(&Finder::label("Pause")).unwrap();
		tester.get_by_label("Play").unwrap();
		tester.get_by_text("3 of 8").unwrap();

		tester.tap(&Finder::label("Next")).unwrap();
		tester.get_by_text("4 of 8").unwrap();
		tester.tap(&Finder::label("Previous")).unwrap();
		tester.get_by_text("3 of 8").unwrap();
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
