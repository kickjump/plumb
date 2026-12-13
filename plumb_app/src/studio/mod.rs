//! The browser investigation desk. Only validated snapshots reach the map or the library.
mod agent;
mod editor;
mod library;
mod panel;
mod world;

use leptos::prelude::*;
use plumb_shared::investigation::Investigation;
use plumb_shared::investigation::Kind;
use plumb_shared::investigation::Report;
use plumb_shared::investigation::evaluate;
use plumb_shared::investigation::examples;

use self::library::Key;

#[derive(Clone, Copy, PartialEq)]
enum Tab {
	Scenarios,
	Evidence,
	Method,
}

#[derive(Clone, Copy, PartialEq)]
enum Sheet {
	Library,
	New,
	Edit,
	Scenario(Option<usize>),
	Evidence(Option<usize>),
	Agent,
	Transfer,
}

/// Keep the slider stable during a drag, even after an edit outside its usual range.
#[derive(Clone, Copy)]
struct Observation {
	baseline: f64,
	min: f64,
	max: f64,
	precision: f64,
}

impl Observation {
	fn new(case: &Investigation, baseline: f64) -> Self {
		let scale = baseline.max(0.01);
		let (min, max) = if case.kind == Kind::Horizon {
			(0., scale * 10.)
		} else {
			((scale * 0.25).min(baseline), scale * 3.)
		};
		let precision = if baseline >= 300. {
			1.
		} else if baseline >= 1. {
			100.
		} else {
			1e9
		};
		Self {
			baseline,
			min: min.min(case.observed),
			max: max.min(1e9).max(case.observed),
			precision,
		}
	}
}

#[derive(Clone, Copy)]
struct Desk {
	case: RwSignal<Investigation>,
	report: Memo<Report>,
	observation: RwSignal<Observation>,
	original: RwSignal<Option<Investigation>>,
	key: RwSignal<Option<Key>>,
	dirty: Memo<bool>,
	selected: RwSignal<usize>,
	tab: RwSignal<Tab>,
	sheet: RwSignal<Option<Sheet>>,
	notice: RwSignal<String>,
	busy: RwSignal<bool>,
	player: world::Player,
	pair: RwSignal<Option<agent::Pair>>,
	signed_in: Signal<bool>,
}

impl Desk {
	fn new(signed_in: Signal<bool>) -> Self {
		let case = RwSignal::new(examples().remove(0));
		let original = RwSignal::new(Some(case.get_untracked()));
		Self {
			case,
			report: Memo::new(move |_| case.with(evaluate).expect("validated snapshot")),
			observation: RwSignal::new(case.with_untracked(|c| Observation::new(c, c.observed))),
			original,
			key: RwSignal::new(None),
			dirty: Memo::new(move |_| {
				original.with(|saved| case.with(|c| saved.as_ref() != Some(c)))
			}),
			selected: RwSignal::new(0),
			tab: RwSignal::new(Tab::Scenarios),
			sheet: RwSignal::new(None),
			notice: RwSignal::new(String::new()),
			busy: RwSignal::new(false),
			player: world::Player::new(),
			pair: RwSignal::new(None),
			signed_in,
		}
	}

	fn show(self, sheet: Sheet) {
		self.player.playing.set(false);
		self.notice.set(String::new());
		self.sheet.set(Some(sheet));
	}

	fn close(self) {
		self.sheet.set(None);
		self.notice.set(String::new());
	}

	fn replace(self, case: Investigation, key: Option<Key>, dirty: bool) {
		if let Err(error) = evaluate(&case) {
			self.notice.set(error);
			return;
		}
		if self.dirty.get_untracked() && !confirm("Discard unsaved changes to this case?") {
			return;
		}
		agent::disconnect(self);
		self.selected.set(0);
		self.tab.set(Tab::Scenarios);
		self.key.set(key);
		self.original.set((!dirty).then(|| case.clone()));
		// Saved cases and proposals carry the question but no separate example ID.
		let baseline = examples()
			.into_iter()
			.find(|example| example.kind == case.kind && example.question == case.question.trim())
			.map_or(case.observed, |example| example.observed);
		self.observation.set(Observation::new(&case, baseline));
		self.case.set(case);
		self.player.restart();
		self.close();
	}

	fn apply(self, case: Investigation, selected: usize) {
		if let Err(error) = evaluate(&case) {
			self.notice.set(error);
			return;
		}
		self.selected.set(selected);
		self.case.set(case);
		self.close();
	}

	fn change_time(self, observed: f64) {
		let mut case = self.case.get_untracked();
		case.observed = observed;
		if let Err(error) = evaluate(&case) {
			self.notice.set(error);
			return;
		}
		self.notice.set(String::new());
		self.case.set(case);
	}
}

fn confirm(message: &str) -> bool {
	window().confirm_with_message(message).unwrap_or(false)
}

#[component]
pub(super) fn Studio() -> impl IntoView {
	let signed_in = RwSignal::new(false);
	#[cfg(target_arch = "wasm32")]
	leptos::task::spawn_local(async move {
		let session = leptoskit::query::QueryClient::new()
			.fetch_query(&leptoskit::auth::client::session(), ())
			.await;
		signed_in.set(matches!(session, Ok(Some(_))));
	});
	let desk = Desk::new(signed_in.into());
	let dialog = NodeRef::<leptos::html::Dialog>::new();
	Effect::new(move |_| {
		if let Some(node) = dialog.get() {
			if desk.sheet.get().is_some() {
				if !node.open() && node.show_modal().is_err() {
					desk.sheet.set(None);
					desk.notice
						.set("This browser could not open the editor.".into());
				}
				node.set_scroll_top(0);
			} else if node.open() {
				node.close();
			}
		}
	});
	world::bind_playback(desk);
	agent::expire_links(desk);
	view! {
		<main id="studio">
			<header class="studio-bar">
				<div class="wordmark">
					<svg aria-hidden="true" viewBox="0 0 40 46" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round">
						<path d="M11 2.5Q20 1.6 29 2.5M20 3V14M16 41.5H24M20 39V44"/>
						<path d="M6 10A18 18 0 0 0 13 38M34 10A18 18 0 0 1 27 38M1 21H6M34 21H39"/>
						<path fill="currentColor" stroke="none" d="M16 12H24V16L29 18V22L20 37L11 22V18L16 16Z"/>
						<path stroke="var(--night)" stroke-width="1.35" d="M13 21H27M20 23V33L26 23M20 27L23 23"/>
					</svg>
					"Plumb"
				</div>
				<nav aria-label="Cases">
					<button on:click=move |_| desk.show(Sheet::Library) aria-label="Case library" title="Case library" aria-haspopup="dialog">
						{icon("library")}<span>"Library"</span>
					</button>
					<button class="new" on:click=move |_| desk.show(Sheet::New) aria-label="New case" title="New case" aria-haspopup="dialog">
						{icon("plus")}<span>"New"<span class="wide-label">" case"</span></span>
					</button>
				</nav>
				<nav aria-label="Workspace">
					<button class="save" on:click=move |_| library::save(desk, false) disabled=move || desk.busy.get()
						aria-label="Save case" title="Save case" class:changed=move || desk.dirty.get()>
						{icon("save")}<span>{move || if desk.key.get().is_some() && !desk.dirty.get() {"Saved"} else {"Save"}}</span>
					</button>
					<button class="connect" class:paired=move || desk.pair.with(Option::is_some)
						aria-label="Connect agent" title="Connect agent" aria-haspopup="dialog" on:click=move |_| desk.show(Sheet::Agent)>
						{icon("agent")}
						<span class="wide-label">{move || if desk.pair.with(Option::is_some) {"Agent link"} else {"Connect agent"}}</span>
						<span class="short-label">{move || if desk.pair.with(Option::is_some) {"Linked"} else {"Agent"}}</span>
					</button>
					<a class="account" href="/sign-in" aria-label="Account and sign in" title="Account and sign in"
						on:click=move |event| if desk.dirty.get_untracked() && !confirm("Leave this case without saving?") { event.prevent_default(); }>
						{icon("person")}<span>{move || if desk.signed_in.get() {"Account"} else {"Sign in"}}</span>
					</a>
				</nav>
			</header>
			{world::world(desk)}
			{panel::panel(desk)}
			{move || (desk.sheet.get().is_none() && !desk.notice.with(String::is_empty)).then(|| view! {
				<div class="toast" role="status">{move || desk.notice.get()}
					<button aria-label="Dismiss" on:click=move |_| desk.notice.set(String::new())>{icon("x")}</button>
				</div>
			})}
			<dialog node_ref=dialog aria-labelledby="sheet-title" on:cancel=move |_: web_sys::Event| desk.close()>
				{move || desk.sheet.get().map(|sheet| sheet_view(desk, sheet))}
				<p class="feedback" role="status">{move || desk.notice.get()}</p>
			</dialog>
		</main>
	}
}

fn sheet_view(desk: Desk, sheet: Sheet) -> impl IntoView {
	let title = match sheet {
		Sheet::Library => "Case library",
		Sheet::New => "New case",
		Sheet::Edit => "Edit case",
		Sheet::Scenario(None) => "Add scenario",
		Sheet::Scenario(Some(_)) => "Edit scenario",
		Sheet::Evidence(None) => "Add evidence",
		Sheet::Evidence(Some(_)) => "Edit evidence",
		Sheet::Agent => "Connect agent",
		Sheet::Transfer => "Import & export",
	};
	let contents = match sheet {
		Sheet::Library => library::library(desk).into_any(),
		Sheet::Transfer => library::transfer(desk).into_any(),
		Sheet::Agent => agent::connection(desk).into_any(),
		_ => editor::form(desk, sheet).into_any(),
	};
	view! {
		<section>
			<div class="sheet-head">
				<h2 id="sheet-title">{title}</h2>
				<button aria-label="Close" on:click=move |_| desk.close()>{icon("x")}</button>
			</div>
			{contents}
		</section>
	}
}

fn kind_name(kind: Kind) -> &'static str {
	match kind {
		Kind::Journey => "Journey",
		Kind::Sound => "Sound",
		Kind::Horizon => "Sightline",
	}
}

fn units(kind: Kind) -> &'static str {
	match kind {
		Kind::Journey => "km/h",
		Kind::Sound => "m/s",
		Kind::Horizon => "m",
	}
}

fn quantity(kind: Kind) -> &'static str {
	match kind {
		Kind::Journey => "Average ground speed",
		Kind::Sound => "Effective sound speed",
		Kind::Horizon => "Target height",
	}
}

fn number(value: f64) -> String {
	if value != 0. && value.abs() < 0.01 {
		format!("{value:.2e}")
	} else if value.abs() < 100. {
		format!("{value:.2}")
			.trim_end_matches('0')
			.trim_end_matches('.')
			.into()
	} else {
		let mut digits = format!("{value:.0}");
		for pos in (1..digits.len()).rev().skip(2).step_by(3) {
			digits.insert(pos, ',');
		}
		digits
	}
}

fn measure(kind: Kind, value: f64) -> String {
	match kind {
		Kind::Journey | Kind::Sound if value >= 60. => {
			let seconds = value.round() as u64;
			format!(
				"{:02}:{:02}:{:02}",
				seconds / 3600,
				seconds % 3600 / 60,
				seconds % 60
			)
		}
		Kind::Journey | Kind::Sound => format!("{} s", number(value)),
		Kind::Horizon => format!("{} m", number(value)),
	}
}

fn icon(name: &'static str) -> impl IntoView {
	let path = match name {
		"library" => "M3 5v14h18V8H11L9 5z M3 10h18",
		"save" => "M6 4h12v17l-6-4-6 4z",
		"agent" => {
			"M7 4h10a4 4 0 0 1 4 4v3a4 4 0 0 1-4 4H7a4 4 0 0 1-4-4V8a4 4 0 0 1 4-4z M9 9v1m6-1v1M12 15v5M8 20h8"
		}
		"person" => "M16 8a4 4 0 1 1-8 0 4 4 0 1 1 8 0ZM4 21a8 7 0 0 1 16 0",
		"down" => "m6 9 6 6 6-6",
		"plus" => "M12 5v14M5 12h14",
		"minus" => "M5 12h14",
		"reset" => "M3 12a9 9 0 1 0 3-6L3 9m0-6v6h6",
		"focus" => "M12 2v5m0 10v5M2 12h5m10 0h5M20 12a8 8 0 1 1-16 0 8 8 0 0 1 16 0Z",
		"rotate" => "M5 16c-6-3-3-9 7-9 12 0 14 10 0 10H8m3-3-3 3 3 3M12 3v8",
		"edit" => "m4 16 12-12 4 4-12 12H4z M13 7l4 4",
		"check" => "m5 12 5 5L20 7",
		"warn" => "M12 5v9m0 4v1",
		"x" => "M6 6l12 12M6 18 18 6",
		"play" => "M7 4v16l13-8z",
		"pause" => "M7 5h3v14H7zM14 5h3v14h-3z",
		"trash" => "M3 6h18M6 6l1 15h10l1-15M9 6V3h6v3m-5 4v7m4-7v7",
		"out" => "M6 18 18 6M7 6h11v11",
		"plane" => "m2 16 1-3 7-4 1-6 1-1 1 1 1 6 7 4 1 3-8-2-1 5 2 2v1l-3-1-3 1v-1l2-2-1-5z",
		"sound" => "M2 12h4l2-7 4 15 4-17 2 9h4",
		"sight" => "M2 12Q12-3 22 12 12 27 2 12ZM15 12a3 3 0 1 1-6 0 3 3 0 1 1 6 0Z",
		_ => unreachable!(),
	};
	view! {
		<svg class="glyph" aria-hidden="true" viewBox="0 0 24 24" fill="none" stroke="currentColor"
			stroke-linecap="round" stroke-linejoin="round" stroke-width="1.7"><path d=path/></svg>
	}
}

#[cfg(all(test, feature = "ssr"))]
mod tests {
	use plumb_shared::investigation::Verdict;

	use super::*;

	#[test]
	fn opening_html_contains_the_playable_crossing() {
		let owner = Owner::new();
		owner.set();
		let desk = Desk::new(Signal::stored(false));
		let world = world::world(desk).to_html();
		let panel = panel::panel(desk).to_html();
		assert!(world.contains("<plumb-orbit"));
		assert!(world.contains("case-json=") && world.contains("report-json="));
		assert!(world.contains("New York JFK") && world.contains("London Heathrow"));
		assert!(world.contains("02:52:59") && world.contains("5,540"));
		assert!(world.contains("aria-label=\"1× · Change replay speed\""));
		let masthead = world.split_once("<plumb-orbit").unwrap().0;
		let (selected, other) = masthead
			.split_once("aria-label=\"Other scenario\"")
			.unwrap();
		assert!(selected.contains("Showing Concorde") && selected.contains("Fits"));
		assert!(other.contains("Subsonic jet") && other.contains("Conflicts"));
		assert!(world.contains("Shortest route") && !masthead.contains("What if"));
		assert!(panel.contains("Observed time") && panel.contains("tolerance window"));
		assert!(panel.contains("Subsonic jet") && panel.contains("Conflicts"));
		assert!(panel.contains("Concorde") && panel.contains("Fits"));
		assert!(!panel.contains("What if") && !panel.contains("Try 04:06:15"));
		assert!(!panel.contains("Bearer"));
	}

	#[test]
	fn retiming_changes_the_finding_and_reset_clears_unsaved_state() {
		let owner = Owner::new();
		owner.set();
		let desk = Desk::new(Signal::stored(false));
		desk.change_time(18_000.);
		assert_eq!(
			desk.report.get_untracked().findings[1].verdict,
			Verdict::Fits
		);
		assert!(desk.dirty.get_untracked());
		let panel = panel::panel(desk).to_html();
		assert!(panel.contains("What if") && panel.contains("Original 02:52:59"));
		assert!(panel.contains("Test time") && !panel.contains("Observed time"));
		assert!(world::world(desk).to_html().contains("What if"));
		desk.change_time(desk.observation.get_untracked().baseline);
		assert_eq!(
			desk.report.get_untracked().findings[1].verdict,
			Verdict::Conflicts
		);
		assert!(!desk.dirty.get_untracked());
		let reset = panel::panel(desk).to_html();
		assert!(reset.contains("Observed time") && !reset.contains("What if"));
	}

	#[test]
	fn only_time_models_relabel_the_marker_after_a_slider_change() {
		let owner = Owner::new();
		owner.set();
		for case in examples().into_iter().skip(1) {
			let desk = Desk::new(Signal::stored(false));
			let kind = case.kind;
			let trial = case.observed * 1.1;
			desk.replace(case, None, false);
			desk.change_time(trial);
			let world = world::world(desk).to_html();
			let panel = panel::panel(desk).to_html();
			assert!(world.contains("Sphere model") && world.contains("What if"));
			assert_eq!(panel.contains("Test time"), kind == Kind::Sound);
			assert_eq!(panel.contains("km apart"), kind == Kind::Horizon);
		}
	}

	#[test]
	fn reopened_examples_and_proposals_keep_the_original_measurement() {
		let owner = Owner::new();
		owner.set();
		for mut case in examples() {
			let baseline = case.observed;
			case.observed *= 12.;
			case.title.push_str(" revised");
			for dirty in [false, true] {
				let desk = Desk::new(Signal::stored(false));
				desk.replace(case.clone(), None, dirty);
				let observation = desk.observation.get_untracked();
				assert_eq!(observation.baseline, baseline);
				assert!(observation.max >= case.observed);
				assert_eq!(desk.dirty.get_untracked(), dirty);
				desk.change_time(observation.baseline);
				assert_eq!(desk.case.get_untracked().observed, baseline);
				assert!(desk.dirty.get_untracked());
			}
		}
	}

	#[test]
	fn custom_case_starts_from_its_opening_observation() {
		let owner = Owner::new();
		owner.set();
		let desk = Desk::new(Signal::stored(false));
		let mut case = examples().remove(0);
		case.question = "How long could another crossing take?".into();
		case.observed = 18_000.;
		desk.replace(case.clone(), None, false);
		assert!(!panel::panel(desk).to_html().contains("What if"));
		case.observed = 15_000.;
		desk.apply(case, 0);
		assert!(panel::panel(desk).to_html().contains("Original 05:00:00"));
	}

	#[test]
	fn selected_conflict_offers_a_verified_time_in_either_direction() {
		let owner = Owner::new();
		owner.set();
		let desk = Desk::new(Signal::stored(false));
		desk.selected.set(1);
		let before = desk.case.get_untracked();
		assert!(
			world::world(desk)
				.to_html()
				.contains("Showing Subsonic jet")
		);
		let panel = panel::panel(desk).to_html();
		assert!(panel.contains("Try 04:06:15 to fit Subsonic jet"));
		assert_eq!(desk.case.get_untracked(), before);
		desk.change_time(14_775.);
		assert_eq!(
			desk.report.get_untracked().findings[1].verdict,
			Verdict::Fits
		);
		assert!(!panel::panel(desk).to_html().contains("longer to fit"));
		desk.selected.set(0);
		assert!(panel::panel(desk).to_html().contains("shorter to fit"));
		assert_eq!(desk.case.get_untracked().tolerance, before.tolerance);
	}

	#[test]
	fn suggestions_respect_tolerance_slider_limits_and_tiny_intervals() {
		let suggest = |case: &Investigation| {
			let report = evaluate(case).unwrap();
			assert_eq!(report.findings[1].verdict, Verdict::Conflicts);
			panel::fitting_time(
				case,
				1,
				&report.findings[1],
				Observation::new(case, case.observed),
			)
		};
		let mut case = examples().remove(0);
		case.scenarios[1].low = 1_350.;
		assert_eq!(suggest(&case), None);
		case.tolerance = 0.;
		assert_eq!(suggest(&case), None);
		case.scenarios[1].low = 10.;
		case.scenarios[1].high = 20.;
		assert_eq!(suggest(&case), None);
		assert_eq!(suggest(&examples()[2]), None);

		let mut sound = examples().remove(1);
		sound.origin.lat = 0.;
		sound.origin.lon = 0.;
		sound.destination.lat = 0.;
		sound.destination.lon = 0.000004;
		sound.observed = 0.001;
		sound.tolerance = 0.000001;
		sound.observed = suggest(&sound).unwrap();
		assert_eq!(evaluate(&sound).unwrap().findings[1].verdict, Verdict::Fits);
	}

	#[test]
	fn invalid_replacement_preserves_the_open_document_and_selection() {
		let owner = Owner::new();
		owner.set();
		let desk = Desk::new(Signal::stored(false));
		desk.selected.set(1);
		let old = desk.case.get_untracked();
		let mut invalid = old.clone();
		invalid.scenarios.clear();
		desk.replace(invalid, None, true);
		assert_eq!(desk.case.get_untracked(), old);
		assert_eq!(desk.selected.get_untracked(), 1);
		assert!(!desk.notice.get_untracked().is_empty());
	}
}
