//! Plumb's placeholder home screen.

use leptoskit::prelude::Element;
use leptoskit::prelude::Text;
use leptoskit::prelude::View;
use leptoskit::prelude::component;
use leptoskit_router::Route;

/// The root route.
#[derive(Route, Clone, Debug, PartialEq)]
pub struct Home;

/// Shows the name and tagline on every host.
#[component]
pub fn Page() -> Element {
	View()
		.class("min-h-screen flex-1 items-center justify-center gap-3 bg-slate-950 p-6")
		.child(Text("Plumb").class("text-4xl font-semibold text-white"))
		.child(Text("Is the story plumb?").class("text-lg text-slate-300"))
}
