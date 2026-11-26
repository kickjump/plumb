use leptoskit::prelude::*;
use leptoskit_router::Route;

use crate::routes::Navigation;
use crate::screens::walkthrough::WalkthroughPage;

#[derive(Route, Clone, Debug, PartialEq)]
pub struct WalkthroughRoute {
	pub slug: String,
	pub stop: Option<String>,
}

#[component]
pub fn Page(route: &WalkthroughRoute, navigation: &Navigation) -> Element {
	WalkthroughPage(route.clone(), navigation.clone())
}
