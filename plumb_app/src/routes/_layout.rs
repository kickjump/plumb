//! The frame the home and account screens share.

use leptoskit::prelude::Children;
use leptoskit::prelude::Element;
use leptoskit::prelude::View;
use leptoskit::prelude::component;

use crate::ui::theme::classes;
use crate::ui::theme::color;

/// Fills the available viewport behind the active route.
#[component]
pub fn Layout(children: Children) -> Element {
	View()
		.id("plumb-layout")
		.class(classes(&["min-h-screen flex-1", color::PAPER.bg]))
		.children(children)
}
