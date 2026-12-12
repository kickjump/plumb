//! Unmatched URLs.

use leptoskit::prelude::Element;
use leptoskit::prelude::Text;
use leptoskit::prelude::View;
use leptoskit::prelude::component;

use crate::ui::theme::Step;
use crate::ui::theme::classes;
use crate::ui::theme::color;

/// Anything the router does not match.
#[component]
pub fn Page() -> Element {
	View()
		.class(classes(&[
			"flex-1 items-center justify-center gap-2 p-6",
			color::PAPER.bg,
		]))
		.child(Text("Not found").class(classes(&[
			Step::X2l.class(),
			"font-semibold",
			color::INK.text,
		])))
		.child(Text("That screen is not in this app.").class(classes(&[
			Step::Base.class(),
			"text-center",
			color::INK_2.text,
		])))
}
