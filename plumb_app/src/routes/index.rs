//! Plumb's home screen.

use leptoskit::prelude::*;
use leptoskit_router::Route;

use crate::routes::Navigation;
use crate::screens::home::HomePage;

/// The root route.
#[derive(Route, Clone, Debug, PartialEq)]
pub struct Home;

#[component]
pub fn Page(navigation: &Navigation) -> Element {
	HomePage(navigation.clone())
}
