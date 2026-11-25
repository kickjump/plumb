//! The home screen's worked example, using the same handle as future findings.

use leptoskit::prelude::*;
use plumb_engine::Verdict;

use super::geometry;

const SITE_LABEL: &str = "plumb-launch-site";

#[derive(Clone, Copy)]
struct SampleVerdict(RwSignal<Option<Verdict>>);

pub(super) fn provide() {
	leptoskit::leptos::prelude::provide_context(SampleVerdict(RwSignal::new(None)));
}

pub(super) fn verdict() -> Option<RwSignal<Option<Verdict>>> {
	leptoskit::leptos::prelude::use_context::<SampleVerdict>().map(|verdict| verdict.0)
}

/// Names the altitude exaggeration and gives the verdict in words.
#[component]
pub fn SampleCaption() -> Element {
	let verdict = verdict();
	Text(move || {
		let scale = geometry::FLIGHT_ALTITUDE_SCALE;
		match verdict.and_then(|verdict| verdict.get()) {
			Some(verdict) => format!("{} · Altitude shown ×{scale}", verdict.label()),
			None => format!("Altitude shown ×{scale}"),
		}
	})
	.class("text-xs text-[#B9B9B4]")
}

/// The app-owned label projected onto the sample's launch site.
#[component]
pub fn SampleLaunchSite() -> Element {
	let label = Text("Launch site").class(
		"rounded-md border border-[#42484B] bg-[#101315] px-2 py-1 text-xs font-semibold text-[#EEEAE0]",
	);

	if super::HAS_VIEWPORT {
		label.id(SITE_LABEL).class("absolute left-0 top-0")
	} else {
		label.class("hidden")
	}
}

/// Draws the engine's Starship ascent and returns the model verdict.
#[cfg(all(target_arch = "wasm32", feature = "web", not(feature = "extension")))]
pub(super) fn show_starship(globe: super::GlobeHandle) -> Option<Verdict> {
	use plumb_engine::InstrumentId;
	use plumb_engine::evaluate;
	use plumb_engine::geo::GeometryRole;
	use plumb_engine::vehicles;

	use super::Anchor;
	use super::Insets;
	use super::Overlay;

	const PATH: u32 = 1;
	const SITE: u32 = 2;

	let id = InstrumentId::LaunchAscent;
	let finding = evaluate(id, &vehicles::starship_v3().inputs_for(id)).ok()?;

	for item in geometry::overlays(&finding.geometry, finding.verdict) {
		match &item.overlay {
			Overlay::Path {
				points,
				altitude_scale,
				..
			} if item.role == GeometryRole::Ascent => {
				let frame: Vec<_> = points
					.iter()
					.map(|vertex| {
						let mut position = vertex.position;
						position.altitude *= altitude_scale;
						position
					})
					.collect();
				globe.set_overlay(PATH, &item.overlay);
				globe.frame(
					&frame,
					Insets {
						top: 190.0,
						left: 78.0,
						right: 40.0,
						bottom: 92.0,
					},
					0.0,
				);
				globe.reveal_path(PATH, 3.2);
			}
			Overlay::Dot { position, .. } if item.role == GeometryRole::Place => {
				globe.set_overlay(SITE, &item.overlay);
				globe.set_anchor(
					SITE,
					SITE_LABEL,
					*position,
					Anchor {
						above: true,
						offset: [0.0, -9.0],
					},
				);
			}
			_ => {}
		}
	}

	Some(finding.verdict)
}
