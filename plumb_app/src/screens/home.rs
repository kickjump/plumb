use std::collections::BTreeMap;

use leptoskit::prelude::*;
use plumb_backend::rpc::cases::ListPublicCases;
use plumb_engine::Verdict;
use plumb_shared::records::CaseSummary;
use plumb_shared::records::Page;
use plumb_shared::records::PageRequest;

use super::data::Load;
use super::data::{self};
use super::globe;
use crate::routes::CaseRoute;
use crate::routes::Navigation;
use crate::routes::Route;
use crate::ui::controls::ActionButton;
use crate::ui::controls::ButtonKind;
use crate::ui::investigation::Body;
use crate::ui::investigation::CaseCard;
use crate::ui::investigation::CatalogueNote;
use crate::ui::investigation::InvestigationFrame;
use crate::ui::investigation::Loading;
use crate::ui::investigation::MapPin;
use crate::ui::investigation::PaperSwitch;
use crate::ui::investigation::Problem;
use crate::ui::investigation::Title;
use crate::ui::omnibox::Omnibox;
use crate::ui::omnibox::OmniboxAction;
use crate::ui::omnibox::OmniboxMode;
use crate::ui::sheet::Detent;
use crate::ui::sheet::SurfaceContent;

#[component]
pub fn HomePage(navigation: Navigation) -> Element {
	let offset = remember(|| 0);
	let request = data::rpc_query(&(), move || {
		ListPublicCases {
			page: PageRequest {
				offset: offset.get(),
				limit: 50,
			},
		}
	});
	let mut uncomputed = BTreeMap::new();
	let state = data::load(request, || {
		let (page, counts) = data::offline_catalogue();
		uncomputed = counts;
		page
	});
	HomeScreen(navigation, state, uncomputed, offset, data::retry(request))
}

#[component]
fn HomeScreen(
	navigation: Navigation,
	state: Load<Page<CaseSummary>>,
	uncomputed: BTreeMap<String, usize>,
	offset: RwSignal<u32>,
	retry: impl Fn() + Send + Sync + 'static,
) -> Element {
	let filter = remember(String::new);
	let asked = remember(|| false);
	let detent = remember(|| Detent::Half);
	let query = filter.get();
	let needle = query.trim().to_lowercase();
	let omnibox = Omnibox(
		OmniboxMode::Filter {
			value: query,
			offline: matches!(&state, Load::Offline(_)),
		},
		true,
		true,
		"P".into(),
		{
			let navigation = navigation.clone();
			move |action| {
				match action {
					OmniboxAction::Change(value) => {
						filter.set(value);
						asked.set(false);
					}
					OmniboxAction::Submit => asked.set(true),
					OmniboxAction::Profile => navigation.navigate(Route::SignIn),
					_ => (),
				}
			}
		},
	);
	let open = |slug: String| {
		let navigation = navigation.clone();
		move || {
			navigation.navigate(CaseRoute {
				slug: slug.clone(),
				tab: None,
			})
		}
	};
	let mut map = globe::scene("home".into(), None, detent.get(), false, true);
	let globe_ready = globe::ready();
	let mut pins = Vec::new();
	let offline = matches!(state, Load::Offline(_));
	let body = match state {
		Load::Loading => Loading("Finding cases…".into()),
		Load::Error | Load::Missing => Problem("The cases couldn't load.".into(), retry),
		Load::Ready(page) | Load::Offline(page) => {
			let mut rows = Vec::new();
			#[cfg(all(feature = "web", not(feature = "extension")))]
			rows.push(
				Pressable("Open investigation studio")
					.href("/studio")
					.child(CatalogueNote("Open investigation studio →".into())),
			);
			if offline {
				rows.push(CatalogueNote(
					"Offline. You can browse bundled cases.".into(),
				));
			}
			if asked.get() {
				rows.push(CatalogueNote("Plumb can find existing cases. Answering new questions needs an analyst that isn't available yet.".into()));
			}
			let cases: Vec<_> = page
				.items
				.into_iter()
				.filter(|case| {
					[&case.title, &case.summary, &case.place.label]
						.iter()
						.any(|part| part.to_lowercase().contains(&needle))
				})
				.collect();
			if cases.is_empty() {
				rows.push(CatalogueNote(if needle.is_empty() {
					"No cases are available yet.".into()
				} else {
					"No cases match that search.".into()
				}));
			}
			for case in cases {
				if globe_ready {
					let index = pins.len();
					globe::add_pin(&mut map, &case.place);
					// Keep the full subtitle in the card and accessible name.
					let label = case
						.title
						.split_once(": ")
						.map_or(case.title.as_str(), |(title, _)| title);
					pins.push(MapPin(
						globe::pin_id(index),
						label.to_owned(),
						format!("Open {}", case.title),
						case_verdict(&case),
						open(case.slug.clone()),
					));
				}
				let slug = case.slug.clone();
				let count = uncomputed.get(&slug).copied().unwrap_or_default();
				rows.push(CaseCard(case, count, open(slug)));
			}
			if let Some(next) = page.next_offset {
				rows.push(ActionButton(
					"More cases".into(),
					ButtonKind::Secondary,
					true,
					move || offset.set(next),
				));
			}
			if offset.get() > 0 {
				rows.push(ActionButton(
					"Previous cases".into(),
					ButtonKind::Secondary,
					true,
					move || offset.update(|current| *current = current.saturating_sub(50)),
				));
			}
			rows.push(PaperSwitch());
			Body(rows)
		}
	};

	let current = map.positions.len();
	map.key = format!("home:{current}:{needle}");
	globe::present(map);
	InvestigationFrame(
		detent,
		SurfaceContent::new(body)
			.loose()
			.head(Title("Cases".into()))
			.omnibox(omnibox),
		false,
		None,
		pins,
	)
}

fn case_verdict(case: &CaseSummary) -> Verdict {
	let counts = case.verdicts;
	if counts.breaks > 0 {
		Verdict::Breaks
	} else if counts.strained > 0 {
		Verdict::Strained
	} else if counts.holds > 0 {
		Verdict::Holds
	} else {
		Verdict::CantTell
	}
}

#[cfg(test)]
mod tests {
	use leptoskit_testing::Finder;
	use leptoskit_testing::Queries;
	use leptoskit_testing::WidgetTester;

	use super::*;

	#[test]
	fn the_bundled_catalogue_opens_a_case_while_its_findings_are_uncomputed() {
		let _owner = crate::ui::testing::owner();
		let navigation = Navigation::new(Route::Home);
		let current = navigation.clone();
		let offset = RwSignal::new(0);
		let mut detail = data::fixture();
		detail.findings.clear();
		let missing = BTreeMap::from([(detail.document.slug.clone(), data::uncomputed(&detail))]);
		let page = Page {
			items: vec![data::local_summary(detail)],
			next_offset: None,
		};
		assert_eq!(page.items[0].verdicts.cant_tell, 1);
		let mut tester = WidgetTester::new(
			move || {
				HomeScreen(
					current.clone(),
					Load::Offline(page.clone()),
					missing.clone(),
					offset,
					|| {},
				)
			},
			1440.0,
			900.0,
		)
		.unwrap();
		assert!(tester.get_by_text("1 not yet computed").is_ok());
		assert!(tester.get_by_text("1 Can't tell").is_ok());
		tester
			.tap(&Finder::aria_role(
				leptoskit::native::Role::Button,
				"A sound at the harbour",
			))
			.unwrap();
		assert!(matches!(navigation.current(), Route::CaseRoute(_)));
	}

	#[test]
	fn the_catalogue_lists_cases_and_handles_empty_and_error_states() {
		let _owner = crate::ui::testing::owner();
		let navigation = Navigation::new(Route::Home);
		let screen_nav = navigation.clone();
		let offset = RwSignal::new(0);
		let initial = Load::Ready(Page {
			items: vec![data::local_summary(data::fixture())],
			next_offset: None,
		});
		let load = RwSignal::new(initial.clone());
		let state = leptoskit::native::remember::ScreenState::new();
		state.provide();
		let mut tester = WidgetTester::new(
			move || {
				state.build(|| {
					HomeScreen(
						screen_nav.clone(),
						load.get(),
						BTreeMap::new(),
						offset,
						move || load.set(Load::Loading),
					)
				})
			},
			1440.0,
			900.0,
		)
		.unwrap();
		tester
			.tap(&Finder::aria_role(
				leptoskit::native::Role::Button,
				"A sound at the harbour",
			))
			.unwrap();
		assert_eq!(
			navigation.current(),
			CaseRoute {
				slug: "harbour-sound".into(),
				tab: None
			}
			.into()
		);
		load.set(Load::Ready(Page {
			items: vec![],
			next_offset: None,
		}));
		tester.pump();
		assert!(tester.get_by_text("No cases are available yet.").is_ok());
		load.set(Load::Error);
		tester.pump();
		assert!(tester.get_by_text("The cases couldn't load.").is_ok());
		tester.tap(&Finder::label("Try again")).unwrap();
		assert!(tester.get_by_text("Finding cases…").is_ok());
	}
}
