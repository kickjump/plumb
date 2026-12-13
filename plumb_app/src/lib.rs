//! One application shared by the browser, server, and native runners.

pub mod auth;
pub mod globe;
mod screens;
#[cfg(feature = "web")]
mod studio;
pub mod ui;
// The router plugin regenerates this module with its own formatter.
#[rustfmt::skip]
pub mod routes;
#[cfg(all(target_arch = "wasm32", feature = "extension"))]
mod extension;

/// Native builds accept an HTTPS origin via `PLUMB_SERVER_URL`. Browsers use
/// the page origin. The Android emulator reaches the host on 10.0.2.2.
#[cfg(all(target_arch = "wasm32", feature = "native"))]
pub const SERVER: &str = match plumb_http::SERVER_ORIGIN {
	Some(origin) => origin,
	None if cfg!(feature = "android") => "http://10.0.2.2:3000",
	None => "http://localhost:3000",
};

/// Starts the query cache and sign-in screens in the current reactive owner.
pub fn provide() {
	ui::theme::init();
	leptoskit::query::QueryClient::new().provide();
	auth::provide();
	globe::provide();
}

/// The browser and server adapter for the same application tree.
#[cfg(feature = "web")]
#[allow(non_snake_case)]
pub fn App() -> leptoskit::web::HtmlNode {
	// Async SSR can render twice, and the browser repeats this call on signal
	// changes. Keep one router, query cache and globe session per application.
	let navigation =
		leptoskit::reactive::use_context::<routes::Navigation>().unwrap_or_else(|| {
			provide();
			let navigation = web_navigation();
			#[cfg(all(target_arch = "wasm32", not(feature = "extension")))]
			globe::bind_viewport({
				let navigation = navigation.clone();
				move || {
					matches!(
						navigation.current(),
						routes::Route::Home
							| routes::Route::CaseRoute(_)
							| routes::Route::ClaimRoute(_)
							| routes::Route::WalkthroughRoute(_)
					)
				}
			});
			leptoskit::reactive::provide_context(navigation.clone());
			navigation
		});

	#[cfg(not(feature = "extension"))]
	{
		use leptoskit::web::html;
		let page = leptoskit::web::render(navigation.render());
		let content = if matches!(navigation.current(), routes::Route::SignIn) {
			html::main()
				.attr("id", "plumb-account")
				.child(
					html::header()
						.child(
							html::span()
								.child(
									html::img()
										.attr("src", BOB)
										.attr("alt", "")
										.attr("width", "40")
										.attr("height", "40"),
								)
								.child("Plumb"),
						)
						.child(html::a().attr("href", "/studio").text("Back to studio")),
				)
				.child(
					html::div()
						.attr("class", "account-desk")
						.child(html::div().attr("class", "account-paper").child(page))
						.child(html::div().raw_html(leptoskit::web::RawHtml::trusted(
							include_str!("../../assets/survey.svg"),
						))),
				)
				.into()
		} else {
			page
		};
		// A single hydration root keeps the canvas mounted across route changes.
		leptoskit::web::html::div()
			.attr("style", "display:contents")
			.child(globe::GlobeViewport())
			.child(content)
			.into()
	}
	#[cfg(feature = "extension")]
	leptoskit::web::render(navigation.render())
}

#[cfg(feature = "web")]
fn web_navigation() -> routes::Navigation {
	#[cfg(target_arch = "wasm32")]
	let route = routes::Navigation::from_browser();
	#[cfg(all(not(target_arch = "wasm32"), feature = "ssr"))]
	let route = leptoskit_router::ssr::navigation_from_request::<routes::Route>();
	#[cfg(any(target_arch = "wasm32", feature = "ssr"))]
	if let Ok(navigation) = route {
		return navigation;
	}
	routes::Navigation::new(routes::Route::Home)
}

#[cfg(feature = "web")]
const BOB: &str = concat!(
	"data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 40 40'%3E",
	"%3Crect width='40' height='40' rx='9' fill='%23060d17'/%3E",
	"%3Cpath stroke='%23ffc16a' stroke-width='2' d='M10 4H30M20 4V14M4 21H8M32 21H36'/%3E",
	"%3Cpath fill='%23ffc16a' d='M16 11H24V15L30 17V21L20 37L10 21V17L16 15Z'/%3E",
	"%3Cpath stroke='%23060d17' stroke-width='1.5' d='M12 20H28M20 22V32L26 22'/%3E%3C/svg%3E",
);

/// Render the standalone investigation desk in a LeptosKit document.
/// Its Leptos hydration boundary stays separate from the archive's native UI.
#[cfg(feature = "ssr")]
pub fn studio_shell() -> leptoskit::web::HtmlNode {
	use leptos::prelude::*;
	use leptoskit::web::html;
	if let Some(meta) = leptoskit::web::MetaContext::current() {
		meta.set_title("Plumb");
		meta.add_link(html::link().attr("rel", "icon").attr("href", BOB));
		meta.add_link(
			html::link()
				.attr("rel", "stylesheet")
				.attr("href", "/assets/studio.css"),
		);
		for src in ["/assets/orbit.js", "/assets/locator.js"] {
			meta.add_head_node(html::script().attr("type", "module").attr("src", src));
		}
	}
	let contents = Owner::new().with(|| studio::Studio().to_html());
	html::div()
		.attr("id", "studio-root")
		.raw_html(leptoskit::web::RawHtml::trusted(contents))
		.into()
}

/// Document `<head>` metadata and application body sent by the SSR server.
#[cfg(feature = "web")]
pub fn shell() -> leptoskit::web::HtmlNode {
	if let Some(meta) = leptoskit::web::MetaContext::current() {
		meta.set_title("Plumb");
		meta.add_link(
			leptoskit::web::html::link()
				.attr("rel", "stylesheet")
				.attr("href", "/assets/account.css"),
		);
		meta.set_html_attr("data-lk-appearance", "dark");
		meta.add_link(
			leptoskit::web::html::link()
				.attr("rel", "icon")
				.attr("href", BOB),
		);
		meta.add_head_node(leptoskit::web::html::style().raw_html(
			leptoskit::web::RawHtml::trusted(include_str!("../../assets/app.css")),
		));
	}

	App()
}

/// Hydrates server markup when the document's hydration script calls it.
#[cfg(all(target_arch = "wasm32", feature = "hydrate"))]
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn hydrate() {
	use wasm_bindgen::JsCast as _;
	if let Some(root) = leptos::prelude::document().get_element_by_id("studio-root") {
		leptoskit::auth::client::configure(leptoskit::auth::client::ClientConfig::new());
		leptos::mount::hydrate_from(root.unchecked_into(), studio::Studio).forget();
		return;
	}
	leptoskit::web::hydrate_html_body(browser_view(App)).forget();
}

/// Mounts the CSR application when the browser loads its Wasm module.
#[cfg(all(
	target_arch = "wasm32",
	feature = "web",
	not(feature = "hydrate"),
	not(feature = "extension")
))]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn start() {
	leptoskit::web::mount_html_to_body(browser_view(App)).forget();
}

#[cfg(all(target_arch = "wasm32", any(feature = "web", feature = "extension")))]
fn browser_view<T>(render: impl Fn() -> T) -> impl Fn() -> T {
	#[cfg(feature = "devtools")]
	leptoskit::devtools::install(env!("CARGO_PKG_NAME"));
	let root = std::sync::OnceLock::new();
	move || {
		let owner = root.get_or_init(|| {
			// Keep the renderer's remembered controls and hydration payload when
			// creating an owner that outlives the first render effect.
			let state = leptoskit::reactive::expect_context::<leptoskit::remember::ScreenState>();
			let owner = leptoskit::reactive::Owner::new_root(
				leptoskit::reactive::Owner::current_shared_context(),
			);
			owner.with(|| {
				state.provide();
				leptoskit::auth::client::configure(leptoskit::auth::client::ClientConfig::new());
			});
			owner
		});
		owner.with(&render)
	}
}

/// The native guest's executor for requests the query client starts itself.
#[cfg(any(test, all(target_arch = "wasm32", feature = "native")))]
mod tasks;

/// Mounts the same application in the native Wasm runtime.
#[cfg(all(target_arch = "wasm32", feature = "native"))]
#[unsafe(no_mangle)]
pub extern "C" fn leptoskit_main() {
	tasks::start();
	// A native app has to be told where its server is.
	leptoskit::auth::client::configure(leptoskit::auth::client::ClientConfig::new().origin(SERVER));
	let navigation = routes::Navigation::new(routes::Route::Home);
	navigation.bind_system_back();
	let initialized = std::cell::Cell::new(false);
	leptoskit::guest::mount(move || {
		// The guest owner also holds the SDK's remembered screen state.
		if !initialized.replace(true) {
			provide();
		}
		navigation.render()
	});
	tasks::poll();
}

/// Android system Back and similar host signals: 1 when the router popped a
/// route, 0 when the host should leave the app.
#[cfg(all(target_arch = "wasm32", feature = "native"))]
#[unsafe(no_mangle)]
pub extern "C" fn leptoskit_system_back() -> i32 {
	match leptoskit_router::dispatch_system_back() {
		leptoskit_router::SystemBack::Consumed => 1,
		leptoskit_router::SystemBack::Propagate => 0,
	}
}

/// Forwards platform-neutral events to the shared tree's handlers, then runs
/// the tasks they started.
#[cfg(all(target_arch = "wasm32", feature = "native"))]
#[unsafe(no_mangle)]
pub extern "C" fn leptoskit_event(node: i64, kind: i32, ptr: i32, len: i32) -> i32 {
	let handled = leptoskit::guest::dispatch(node, kind, ptr, len);
	tasks::poll();
	handled
}

/// Settles the values application state bound, after a turn.
#[cfg(all(target_arch = "wasm32", feature = "native"))]
#[unsafe(no_mangle)]
pub extern "C" fn leptoskit_flush() {
	leptoskit::guest::flush();
}

/// Runs the tasks a plugin reply woke, such as a sign-in request's answer.
#[cfg(all(target_arch = "wasm32", feature = "native"))]
#[unsafe(no_mangle)]
pub extern "C" fn leptoskit_poll() {
	tasks::poll();
}

/// Allocates the native runtime's event payload buffer.
#[cfg(all(target_arch = "wasm32", feature = "native"))]
#[unsafe(no_mangle)]
pub extern "C" fn leptoskit_alloc(len: i32) -> i32 {
	leptoskit::guest::alloc(len)
}

/// Reports the native UI bridge ABI implemented by this app.
#[cfg(all(target_arch = "wasm32", feature = "native"))]
#[unsafe(no_mangle)]
pub extern "C" fn leptoskit_abi_version() -> i32 {
	leptoskit::guest::ABI_VERSION as i32
}

// The browser extension's popup and background worker; see `extension.rs`.
#[cfg(all(target_arch = "wasm32", feature = "extension"))]
leptoskit::extension::entry!(main: extension::main, background: extension::background);
