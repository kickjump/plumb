//! `/kit`: every component of the UI kit in every state.

use leptoskit::prelude::Element;
use leptoskit::prelude::component;
use leptoskit_router::Route;

/// The kit gallery route.
#[derive(Route, Clone, Debug, PartialEq)]
pub struct Kit;

/// The living reference for the kit, and the page reviewers open.
#[component]
pub fn Page() -> Element {
	crate::ui::gallery::Gallery()
}
