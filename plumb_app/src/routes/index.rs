//! Plumb's home screen.

use leptoskit::prelude::{Element, Text, View, component};
use leptoskit_router::Route;

use crate::globe::{GlobeViewport, SampleCaption, SampleLaunchSite};

/// The root route.
#[derive(Route, Clone, Debug, PartialEq)]
pub struct Home;

/// Floats the home card over the globe.
#[component]
pub fn Page() -> Element {
	View()
		.id("plumb-home")
		.class("relative flex-1 overflow-hidden bg-[#06080A]")
		.child(GlobeViewport())
		.child(SampleLaunchSite())
		.child(
			View()
				.id("plumb-home-card")
				.class("absolute left-4 top-4 w-60 gap-2 rounded-2xl border border-[#42484B] bg-[#101315] px-5 py-4 md:left-6 md:top-6")
				.child(Text("Plumb").class("text-3xl font-semibold text-[#EEEAE0]"))
				.child(Text("Is the story plumb?").class("text-base text-[#EEEAE0]"))
				.child(Text("Sample · Starship ascent").class("text-xs font-semibold text-[#EEEAE0]"))
				.child(SampleCaption()),
		)
}
