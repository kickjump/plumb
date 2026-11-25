use leptoskit::prelude::*;
use leptoskit_router::Route;

use crate::routes::Navigation;
use crate::screens::case::CasePage;

#[derive(Route, Clone, Debug, PartialEq)]
pub struct ClaimRoute {
	pub slug: String,
	pub claim: String,
}

#[component]
pub fn Page(route: &ClaimRoute, navigation: &Navigation) -> Element {
	CasePage(route.slug.clone(), None, Some(route.claim.clone()), navigation.clone())
}
