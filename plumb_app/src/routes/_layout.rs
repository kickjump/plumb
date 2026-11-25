//! The frame the home and account screens share.

use leptoskit::prelude::Children;
use leptoskit::prelude::Element;
use leptoskit::prelude::View;
use leptoskit::prelude::component;

/// Fills the available viewport behind the active route.
#[component]
pub fn Layout(children: Children) -> Element {
	View().id("plumb-layout").class("min-h-screen flex-1 bg-slate-950").children(children)
}
