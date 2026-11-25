use leptoskit::prelude::*;
use leptoskit_router::Route;

use crate::routes::Navigation;
use crate::screens::case::CasePage;

#[derive(Route, Clone, Debug, PartialEq)]
pub struct CaseRoute {
	pub slug: String,
	pub tab: Option<String>,
}

#[component]
pub fn Page(route: &CaseRoute, navigation: &Navigation) -> Element {
	CasePage(route.slug.clone(), route.tab.clone(), None, navigation.clone())
}
