use leptoskit::prelude::*;
use plumb_backend::rpc::cases::GetCase;
use plumb_engine::Verdict;
use plumb_shared::case::CaseDocument;
use plumb_shared::case::ClaimCheck;
use plumb_shared::case::Prompt;
use plumb_shared::records::CaseDetail;
use plumb_shared::records::VerdictCounts;

use super::claim::physics_claim;
use super::data::Load;
use super::data::{self};
use super::globe;
use crate::routes::CaseRoute;
use crate::routes::ClaimRoute;
use crate::routes::Navigation;
use crate::routes::Route;
use crate::routes::WalkthroughRoute;
use crate::ui::bob::PlumbBob;
use crate::ui::claim_row::ClaimRow;
use crate::ui::claim_row::ClaimRowModel;
use crate::ui::controls::ActionButton;
use crate::ui::controls::ButtonKind;
use crate::ui::controls::Divider;
use crate::ui::controls::PillGroup;
use crate::ui::controls::PillOption;
use crate::ui::evidence_matrix::EvidenceMatrix;
use crate::ui::evidence_matrix::EvidenceRow;
use crate::ui::investigation::Body;
use crate::ui::investigation::Caption;
use crate::ui::investigation::CopyText;
use crate::ui::investigation::Inset;
use crate::ui::investigation::InvestigationFrame;
use crate::ui::investigation::Loading;
use crate::ui::investigation::MapPin;
use crate::ui::investigation::MomentStamp;
use crate::ui::investigation::Problem;
use crate::ui::investigation::Section;
use crate::ui::investigation::Title;
use crate::ui::investigation::VerdictSummary;
use crate::ui::omnibox::Omnibox;
use crate::ui::omnibox::OmniboxAction;
use crate::ui::omnibox::OmniboxMode;
use crate::ui::sheet::Detent;
use crate::ui::sheet::SurfaceContent;
use crate::ui::verdict::VerdictChip;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Tab {
	#[default]
	Claims,
	Explanations,
	Unknowns,
}

impl Tab {
	fn parse(id: Option<&str>) -> Self {
		match id {
			Some("explanations") => Self::Explanations,
			Some("unknowns") => Self::Unknowns,
			_ => Self::Claims,
		}
	}

	fn id(self) -> &'static str {
		match self {
			Self::Claims => "claims",
			Self::Explanations => "explanations",
			Self::Unknowns => "unknowns",
		}
	}

	fn query(self) -> Option<String> {
		(self != Self::Claims).then(|| self.id().into())
	}
}

#[component]
pub fn CasePage(
	slug: String,
	tab: Option<String>,
	claim_id: Option<String>,
	navigation: Navigation,
) -> Element {
	let query = data::rpc_query(&slug, {
		let slug = slug.clone();
		move || GetCase { slug: slug.clone() }
	});
	let state = data::load(query, || data::offline_case(&slug, claim_id.as_deref()));
	CaseScreen(
		navigation,
		slug,
		Tab::parse(tab.as_deref()),
		claim_id,
		state,
		data::retry(query),
	)
}

#[component]
fn CaseScreen(
	navigation: Navigation,
	slug: String,
	tab: Tab,
	claim_id: Option<String>,
	state: Load<CaseDetail>,
	retry: impl Fn() + Send + Sync + 'static,
) -> Element {
	let detent = remember_keyed(&(&slug, &claim_id, tab.id()), || {
		if claim_id.is_some() {
			Detent::Tall
		} else if tab == Tab::Claims {
			Detent::Half
		} else {
			Detent::Full
		}
	});
	let open_tab = {
		let navigation = navigation.clone();
		let slug = slug.clone();
		move |tab: Tab| {
			navigation.navigate(CaseRoute {
				slug: slug.clone(),
				tab: tab.query(),
			})
		}
	};
	let open_claim = |id: String| {
		let navigation = navigation.clone();
		let slug = slug.clone();
		move || {
			navigation.navigate(ClaimRoute {
				slug: slug.clone(),
				claim: id.clone(),
			})
		}
	};
	let offline = matches!(&state, Load::Offline(_));
	let for_claim = claim_id.is_some();

	let case_omni = |mode| {
		let navigation = navigation.clone();
		let open_tab = open_tab.clone();
		Omnibox(mode, true, true, "P".into(), move |action| {
			match action {
				OmniboxAction::Back if for_claim => open_tab(Tab::Claims),
				OmniboxAction::Back => navigation.navigate(Route::Home),
				OmniboxAction::Profile => navigation.navigate(Route::SignIn),
				_ => (),
			}
		})
	};
	let detail = match state {
		Load::Ready(detail) | Load::Offline(detail) => detail,
		other => {
			let for_claim = claim_id.is_some();
			let title = if for_claim { "Claim" } else { "Case" };
			let body = match other {
				Load::Loading => Loading(format!("Loading {}…", title.to_lowercase())),
				Load::Missing => {
					Body(vec![CopyText(format!(
						"This {} couldn't be found.",
						title.to_lowercase()
					))])
				}
				_ => {
					Problem(
						format!(
							"This {} couldn't load. Your clips and dial settings are safe.",
							title.to_lowercase()
						),
						retry,
					)
				}
			};
			return InvestigationFrame(
				detent,
				SurfaceContent::new(body).omnibox(case_omni(OmniboxMode::BackOnly {
					title: title.into(),
				})),
				false,
				None,
				vec![],
			);
		}
	};
	let document = &detail.document;
	let wide = tab == Tab::Explanations;
	let current_detent = detent.get();
	let claim = claim_id.as_deref().and_then(|id| {
		document
			.claims
			.iter()
			.enumerate()
			.find(|(_, claim)| claim.id == id)
	});
	let time = claim.and_then(|(_, claim)| claim.time).or(document.time);
	let place = claim.map_or(&document.place, |(_, claim)| &claim.place);
	let moment = MomentStamp(place.label.clone(), time, wide, current_detent);
	let globe_ready = globe::ready();
	let mut map = globe::scene(
		format!("{slug}:{}", claim_id.as_deref().unwrap_or(tab.id())),
		time,
		current_detent,
		wide,
		false,
	);
	map.positions.push(globe::position(place));
	let mut pins = Vec::new();
	let wrap_body = |body| {
		if offline {
			View()
				.child(Body(vec![CopyText(
					"Offline. This case is bundled with Plumb.".into(),
				)]))
				.child(body)
		} else {
			body
		}
	};
	let content = if let Some((index, claim)) = claim {
		let finding = detail.findings.get(&claim.id);
		let verdict = finding.map_or(Verdict::CantTell, |finding| finding.verdict);
		if globe_ready {
			globe::add_pin(&mut map, &claim.place);
			pins.push(MapPin(
				globe::pin_id(0),
				(index + 1).to_string(),
				claim.statement.clone(),
				verdict,
				open_claim(claim.id.clone()),
			));
		}
		let (head, body) = match &claim.check {
			ClaimCheck::Physics(check) => {
				if let Some(finding) = finding {
					physics_claim(
						&navigation,
						document,
						claim,
						check,
						finding,
						offline,
						&mut map,
					)
				} else {
					(
						Title(claim.statement.clone()),
						Body(vec![
							CopyText("Verdict not yet computed.".into()),
							Sources(document, claim.source_ids.clone()),
						]),
					)
				}
			}
			ClaimCheck::Evidence(evidence) => {
				(
					View()
						.class("flex-row items-start gap-3")
						.child(PlumbBob(Verdict::CantTell, 64, None))
						.child(
							View()
								.class("flex-1 gap-2")
								.child(VerdictChip(Verdict::CantTell))
								.child(Title(claim.statement.clone())),
						),
					Body(vec![
						CopyText(evidence.question.clone()),
						Inset(vec![Section(
							"What would settle it".into(),
							vec![CopyText(evidence.would_settle.clone())],
						)]),
						ActionButton(
							"Compare the explanations".into(),
							ButtonKind::Primary,
							true,
							{
								let open = open_tab.clone();
								move || open(Tab::Explanations)
							},
						),
						ActionButton(
							"See what can't be verified".into(),
							ButtonKind::Secondary,
							true,
							{
								let open = open_tab.clone();
								move || open(Tab::Unknowns)
							},
						),
						Sources(document, claim.source_ids.clone()),
					]),
				)
			}
		};
		let content = SurfaceContent::new(wrap_body(body))
			.head(head)
			.omnibox(case_omni(OmniboxMode::BackOnly {
				title: format!("Claim {} of {}", index + 1, document.claims.len()),
			}));
		if matches!(claim.check, ClaimCheck::Physics(_)) {
			content.more("Evidence and sources below")
		} else {
			content
		}
	} else if claim_id.is_some() {
		SurfaceContent::new(Body(vec![CopyText("This claim couldn't be found.".into())])).omnibox(
			case_omni(OmniboxMode::BackOnly {
				title: "Claim".into(),
			}),
		)
	} else {
		let mut counts = VerdictCounts::default();
		let mut rows = Vec::new();
		for (index, claim) in document.claims.iter().enumerate() {
			let finding = detail.findings.get(&claim.id);
			let verdict = match &claim.check {
				ClaimCheck::Physics(_) => finding.map(|finding| finding.verdict),
				ClaimCheck::Evidence(_) => Some(Verdict::CantTell),
			};
			if let Some(verdict) = verdict {
				counts.add(verdict);
			}
			let open = open_claim(claim.id.clone());
			if globe_ready {
				globe::add_pin(&mut map, &claim.place);
				if let Some(finding) = finding {
					globe::add_finding(&mut map, finding);
				}
				pins.push(MapPin(
					globe::pin_id(index),
					(index + 1).to_string(),
					claim.statement.clone(),
					verdict.unwrap_or(Verdict::CantTell),
					open.clone(),
				));
			}
			if index > 0 {
				rows.push(Divider(56));
			}
			rows.push(ClaimRow(
				ClaimRowModel {
					number: (index + 1) as u32,
					title: claim.statement.clone(),
					place: claim.place.label.clone(),
					sources: claim.source_ids.len() as u32,
					difficulty: finding.map_or_else(
						|| {
							match &claim.check {
								ClaimCheck::Evidence(_) => {
									"No physics to push. Evidence decides this one.".into()
								}
								ClaimCheck::Physics(_) => {
									"The physics check has no result yet.".into()
								}
							}
						},
						|finding| {
							finding.difficulties.first().map_or_else(
								|| finding.summary.clone(),
								|difficulty| difficulty.title.clone(),
							)
						},
					),
					verdict,
				},
				open,
			));
		}
		let head = CaseHead(
			document,
			counts,
			data::uncomputed(&detail),
			tab,
			open_tab.clone(),
		);
		let body = match tab {
			Tab::Claims if rows.is_empty() => {
				Body(vec![CopyText("This case has no claims yet.".into())])
			}
			Tab::Claims => View().children(rows),
			Tab::Explanations => {
				let focus = remember_keyed(&slug, || None);
				let rows = document
					.evidence
					.iter()
					.map(|observation| {
						EvidenceRow {
							observation: observation.clone(),
							sources: source_names(document, &observation.source_ids),
						}
					})
					.collect();
				EvidenceMatrix(document.hypotheses.clone(), rows, focus)
			}
			Tab::Unknowns => Unknowns(document, open_claim),
		};
		let prompt = match &document.prompt {
			Prompt::Question { text } => text,
			Prompt::Link { url } => url,
		};
		let body = View()
			.child(Body(vec![
				CopyText(document.summary.clone()),
				CopyText(prompt.clone()).test_id("case-prompt"),
			]))
			.child(body);
		SurfaceContent::new(wrap_body(body))
			.head(
				View()
					.children(document.walkthrough.as_ref().map(|_| {
						navigation
							.link(
								WalkthroughRoute {
									slug: slug.clone(),
									stop: None,
								},
								"Open walkthrough",
							)
							.class("min-h-11 justify-center")
							.child(crate::ui::walkthrough::citation_label(
								"Open walkthrough".into(),
							))
					}))
					.child(head),
			)
			.omnibox(case_omni(OmniboxMode::BackOnly {
				title: "Case".into(),
			}))
	};

	if globe_ready {
		globe::present(map);
	}
	InvestigationFrame(detent, content, wide, Some(moment), pins)
}

#[component]
fn CaseHead(
	document: &CaseDocument,
	counts: VerdictCounts,
	uncomputed: usize,
	tab: Tab,
	open_tab: impl Fn(Tab) + Send + Sync + 'static,
) -> Element {
	View()
		.class("gap-2")
		.child(Title(document.title.clone()))
		.child(VerdictSummary(counts, uncomputed))
		.children(
			document
				.illustrative
				.then(|| Caption("Sample data, illustrative".into())),
		)
		.child(PillGroup(
			"Case sections".into(),
			vec![
				PillOption::new("claims", &format!("Claims {}", document.claims.len())),
				PillOption::new("explanations", "Other explanations"),
				PillOption::new("unknowns", &format!("Unknowns {}", document.unknowns.len())),
			],
			tab.id().into(),
			move |id| open_tab(Tab::parse(Some(id))),
		))
}

#[component]
fn Unknowns<F, Open>(document: &CaseDocument, open: Open) -> Element
where
	F: Fn() + Send + Sync + 'static,
	Open: Fn(String) -> F,
{
	if document.unknowns.is_empty() {
		return Body(vec![CopyText(
			"No outstanding questions are recorded for this case.".into(),
		)]);
	}
	let mut cards = vec![CopyText(
		"What can't be verified from what's public, and what would settle each one.".into(),
	)];
	for unknown in &document.unknowns {
		let mut items = vec![
			Section(unknown.question.clone(), vec![]),
			Section(
				"Would settle it".into(),
				vec![CopyText(unknown.would_settle.clone())],
			),
		];
		if !unknown.held_by.is_empty() {
			items.push(Section(
				"Who might have it".into(),
				vec![CopyText(unknown.held_by.join(", "))],
			));
		}
		for id in &unknown.claim_ids {
			if let Some(index) = document.claims.iter().position(|claim| &claim.id == id) {
				items.push(ActionButton(
					format!("Claim {}", index + 1),
					ButtonKind::Quiet,
					true,
					open(id.clone()),
				));
			}
		}
		cards.push(Inset(items));
	}
	Body(cards)
}

fn source_names(document: &CaseDocument, ids: &[String]) -> String {
	ids.iter()
		.filter_map(|id| document.sources.iter().find(|source| &source.id == id))
		.map(|source| source.title.as_str())
		.collect::<Vec<_>>()
		.join(" · ")
}

#[component]
pub(super) fn Sources(document: &CaseDocument, ids: Vec<String>) -> Element {
	let rows = document
		.sources
		.iter()
		.filter(|source| ids.contains(&source.id))
		.map(|source| {
			let title = source.url.as_ref().map_or_else(
				|| CopyText(source.title.clone()),
				|url| {
					Pressable(source.title.clone())
						.href(url.clone())
						.child(CopyText(source.title.clone()))
				},
			);
			View()
				.class("gap-1")
				.child(title)
				.children(source.site.as_ref().map(|site| Caption(site.clone())))
		})
		.collect();
	Section("Sources".into(), rows)
}

#[cfg(test)]
mod tests {
	use leptoskit_testing::Finder;
	use leptoskit_testing::Queries;
	use leptoskit_testing::WidgetTester;

	use super::*;

	#[test]
	fn the_case_opens_evidence_claims_matrix_and_unknowns() {
		let _owner = crate::ui::testing::owner();
		let document = data::fixture();
		let navigation = Navigation::new(CaseRoute {
			slug: document.document.slug.clone(),
			tab: None,
		});
		let state = leptoskit::native::remember::ScreenState::new();
		state.provide();
		let screen_nav = navigation.clone();
		let mut tester = WidgetTester::new(
			move || {
				state.build(|| {
					let (tab, claim) = match screen_nav.current() {
						Route::CaseRoute(route) => (Tab::parse(route.tab.as_deref()), None),
						Route::ClaimRoute(route) => (Tab::Claims, Some(route.claim)),
						_ => (Tab::Claims, None),
					};
					CaseScreen(
						screen_nav.clone(),
						document.document.slug.clone(),
						tab,
						claim,
						Load::Offline(document.clone()),
						|| {},
					)
				})
			},
			1440.0,
			900.0,
		)
		.unwrap();
		let heading = |name| Finder::aria_role(leptoskit::native::Role::Heading, name);
		assert!(tester.find(&heading("A sound at the harbour")).is_ok());
		tester.tap(&Finder::test_id("claim-2")).unwrap();
		assert!(tester.find(&heading("What would settle it")).is_ok());
		assert!(tester.find(&heading("Try to break it")).is_err());
		tester
			.tap(&Finder::label("Compare the explanations"))
			.unwrap();
		assert!(tester.find(&heading("What the evidence separates")).is_ok());
		tester.tap(&Finder::test_id("pill-unknowns")).unwrap();
		assert!(tester.find(&heading("Which vessel signalled?")).is_ok());
		assert!(tester.get_by_text("Synchronized recording").is_ok());
	}

	#[test]
	fn a_dial_changes_the_verdict_and_the_sentence_then_presets_restore_the_run() {
		let _owner = crate::ui::testing::owner();
		let detail = data::fixture();
		let navigation = Navigation::new(Route::Home);
		let state = leptoskit::native::remember::ScreenState::new();
		state.provide();
		let mut tester = WidgetTester::new(
			move || {
				state.build(|| {
					CaseScreen(
						navigation.clone(),
						detail.document.slug.clone(),
						Tab::Claims,
						Some("sound-delay".into()),
						Load::Offline(detail.clone()),
						|| {},
					)
				})
			},
			1440.0,
			1800.0,
		)
		.unwrap();
		// The headless tester clips offscreen widgets and does not emulate a native scroll view.
		let sentence = Finder::test_id("readout-headline");
		assert!(
			tester.semantics().contains("Holds"),
			"{}",
			tester.semantics()
		);
		tester.tap(&Finder::test_id("dial-delay-seg-23")).unwrap();
		assert!(
			tester
				.get_by_text("You broke it, but only past the edge.")
				.is_ok(),
			"{:?}",
			tester.get_by_test_id("readout-headline")
		);
		assert!(tester.semantics().contains("Breaks"));
		tester
			.tap(&Finder::test_id("dial-delay-preset-limit"))
			.unwrap();
		assert!(
			tester
				.get_by_text("You broke it, but only past the edge.")
				.is_err()
		);
		tester
			.tap(&Finder::test_id("dial-delay-preset-reported"))
			.unwrap();
		assert_eq!(
			tester
				.find(&Finder::test_id("dial-delay-status"))
				.unwrap()
				.props
				.text
				.as_deref(),
			Some("As reported")
		);
		assert!(tester.find(&sentence).is_ok());
		assert!(tester.semantics().contains("Holds"));
	}

	#[test]
	fn a_bundled_case_remains_readable_without_its_physics_finding() {
		let _owner = crate::ui::testing::owner();
		let mut detail = data::fixture();
		detail.findings.clear();
		let full_prompt = "What caused the sound at the harbour, and how far could it have travelled before the recording ended?";
		detail.document.prompt = Prompt::Question {
			text: full_prompt.into(),
		};
		let navigation = Navigation::new(Route::Home);
		let current = navigation.clone();
		let state = leptoskit::native::remember::ScreenState::new();
		state.provide();
		let mut tester = WidgetTester::new(
			move || {
				state.build(|| {
					let claim = match current.current() {
						Route::ClaimRoute(route) => Some(route.claim),
						_ => None,
					};
					CaseScreen(
						current.clone(),
						detail.document.slug.clone(),
						Tab::Claims,
						claim,
						Load::Offline(detail.clone()),
						|| {},
					)
				})
			},
			1440.0,
			900.0,
		)
		.unwrap();
		assert!(tester.get_by_text("1 Can't tell").is_ok());
		assert!(tester.get_by_text("1 not yet computed").is_ok());
		assert!(tester.get_by_text("Sample data, illustrative").is_ok());
		for absent in ["0 Holds", "0 Strained", "0 Breaks"] {
			assert!(tester.query_by_text(absent).unwrap().is_none());
		}
		assert_eq!(
			tester
				.find(&Finder::test_id("case-prompt"))
				.unwrap()
				.props
				.text
				.as_deref(),
			Some(full_prompt)
		);
		assert_eq!(
			tester
				.find(&Finder::test_id("omnibox-title"))
				.unwrap()
				.props
				.text
				.as_deref(),
			Some("Case")
		);
		tester.tap(&Finder::test_id("claim-1")).unwrap();
		assert!(tester.get_by_text("Verdict not yet computed.").is_ok());
		assert!(matches!(navigation.current(), Route::ClaimRoute(_)));
	}

	#[test]
	fn missing_claim_and_case_loading_and_failures_stay_readable() {
		let _owner = crate::ui::testing::owner();
		let navigation = Navigation::new(Route::Home);
		let state = leptoskit::native::remember::ScreenState::new();
		state.provide();
		let load = RwSignal::new(Load::Loading);
		let claim = RwSignal::new(Some("unknown-claim".to_owned()));
		let mut tester = WidgetTester::new(
			move || {
				state.build(|| {
					CaseScreen(
						navigation.clone(),
						"harbour-sound".into(),
						Tab::Claims,
						claim.get(),
						load.get(),
						|| {},
					)
				})
			},
			1440.0,
			900.0,
		)
		.unwrap();
		assert!(tester.get_by_text("Loading claim…").is_ok());
		load.set(Load::Error);
		tester.pump();
		assert!(
			tester
				.get_by_text("This claim couldn't load. Your clips and dial settings are safe.")
				.is_ok()
		);
		load.set(Load::Ready(data::fixture()));
		tester.pump();
		assert!(tester.get_by_text("This claim couldn't be found.").is_ok());
		claim.set(None);
		load.set(Load::Error);
		tester.pump();
		assert!(
			tester
				.get_by_text("This case couldn't load. Your clips and dial settings are safe.")
				.is_ok()
		);
	}
}
