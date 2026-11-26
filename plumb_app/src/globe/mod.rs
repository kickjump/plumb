//! The shared globe viewport and the controls available to screens.

use leptoskit::leptos::prelude::provide_context;
use leptoskit::leptos::prelude::use_context;
use leptoskit::prelude::*;

pub mod geometry;

#[cfg(all(target_arch = "wasm32", feature = "web", not(feature = "extension")))]
mod imagery_label;
#[cfg(all(target_arch = "wasm32", feature = "web", not(feature = "extension")))]
mod web;

const CANVAS_ID: &str = "plumb-globe";
const HAS_VIEWPORT: bool = cfg!(all(feature = "web", not(feature = "extension")));

/// Whether the viewport can draw the globe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Availability {
	/// The browser is attaching the renderer.
	Loading,
	/// The renderer can accept commands.
	Ready,
	/// The browser could not provide a WebGPU device.
	NoWebGpu,
	/// The renderer or its initial imagery failed to load.
	Unavailable,
	/// This platform draws the shared screen without a renderer.
	Placeholder,
}

impl Availability {
	pub(crate) fn message(self) -> &'static str {
		match self {
			Self::NoWebGpu => "This browser needs WebGPU to show the globe.",
			Self::Unavailable => "The globe imagery could not be loaded.",
			Self::Loading | Self::Ready | Self::Placeholder => "",
		}
	}
}

/// A WGS84 position in degrees and metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Position {
	pub latitude: f64,
	pub longitude: f64,
	pub altitude: f64,
}

impl Position {
	pub const fn new(latitude: f64, longitude: f64, altitude: f64) -> Self {
		Self {
			latitude,
			longitude,
			altitude,
		}
	}
}

/// Padding from the viewport edges, in logical pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Insets {
	pub left: f64,
	pub top: f64,
	pub right: f64,
	pub bottom: f64,
}

/// The globe's lit-on-dark palette.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
	Holds,
	Strained,
	Breaks,
	PushedHolds,
	PushedStrained,
	PushedBreaks,
	Unknown,
	Reported,
	Context,
	WalkthroughEstimate,
}

/// A path vertex and its optional time in seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vertex {
	pub position: Position,
	pub time: Option<f64>,
}

/// The shapes drawn on the globe. The same ID can be reused to update a shape.
#[derive(Clone, Debug, PartialEq)]
pub enum Overlay {
	Path {
		points: Vec<Vertex>,
		tone: Tone,
		altitude_scale: f64,
	},
	Ring {
		centre: Position,
		radius_m: f64,
		tone: Tone,
	},
	Dot {
		position: Position,
		tone: Tone,
	},
}

/// How to place an app-rendered element relative to its projected position.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Anchor {
	/// Put the bottom centre of the element at the point. Defaults to centring.
	pub above: bool,
	/// Logical-pixel offset, positive right and down.
	pub offset: [f64; 2],
}

/// A tap on the viewport and the overlay ID, if it hit one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tap {
	pub pixel: [f64; 2],
	pub overlay: Option<u32>,
}

/// Controls for one route's globe. Commands only have an effect while it is ready.
#[derive(Clone, Copy)]
pub struct GlobeHandle {
	availability: RwSignal<Availability>,
	tap: RwSignal<Option<Tap>>,
	imagery: RwSignal<Option<ImageryLabel>>,
	#[cfg(all(target_arch = "wasm32", feature = "web", not(feature = "extension")))]
	renderer: web::Renderer,
}

/// Source and date information for the image visible at the viewport focus.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageryLabel {
	/// Human-readable image provenance, including any fallback.
	pub caption: String,
	pub(crate) photograph: Option<PhotoReadout>,
	pub(crate) missing: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PhotoReadout {
	pub gap: String,
	pub relation: String,
	pub date: String,
	pub source: String,
	pub sharpness: String,
	pub cloud: String,
	pub credit: String,
	pub moment: String,
	pub shadow_time: String,
	pub solar_position: String,
	pub shadows: bool,
	pub earlier: Option<String>,
	pub later: Option<String>,
	pub timeline: CaptureStrip,
	pub mixed: Option<MixedImages>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CaptureStrip {
	pub marks: Vec<(u16, u16, u16)>,
	pub moment: u16,
	pub photo: u16,
	pub start: String,
	pub end: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MixedImages {
	pub inside: String,
	pub outside: String,
}

#[cfg_attr(
	not(all(target_arch = "wasm32", feature = "web", not(feature = "extension"))),
	allow(unused_variables, reason = "globe commands are no-ops on these hosts")
)]
impl GlobeHandle {
	/// Provides controls to the current viewport and its sibling panels.
	fn provide() {
		let initial = if HAS_VIEWPORT {
			Availability::Loading
		} else {
			Availability::Placeholder
		};
		let handle = Self {
			availability: RwSignal::new(initial),
			tap: RwSignal::new(None),
			imagery: RwSignal::new(None),
			#[cfg(all(target_arch = "wasm32", feature = "web", not(feature = "extension")))]
			renderer: web::Renderer::new(),
		};
		provide_context(handle);
	}

	/// Looks up the viewport controls in the current reactive scope.
	pub fn current() -> Option<Self> {
		use_context()
	}

	/// Reads and subscribes to renderer availability.
	pub fn availability(self) -> Availability {
		self.availability.get()
	}

	/// Reads and subscribes to the most recent viewport tap.
	pub fn last_tap(self) -> Option<Tap> {
		self.tap.get()
	}

	/// Reads and subscribes to the imagery actually drawn by the viewport.
	pub fn imagery(self) -> Option<ImageryLabel> {
		self.imagery.get()
	}

	/// Steps local photography while keeping the investigation time fixed.
	pub fn step_ground_photo(self, later: bool) {
		#[cfg(all(target_arch = "wasm32", feature = "web", not(feature = "extension")))]
		self.renderer.step_ground_photo(later);
	}

	/// Shows or hides the computed hatch over the photograph, preserving its light.
	pub fn set_ground_shadows(self, visible: bool) {
		#[cfg(all(target_arch = "wasm32", feature = "web", not(feature = "extension")))]
		self.renderer.set_ground_shadows(visible);
	}

	/// Flies to a north-up viewpoint. The position's height sets the camera altitude.
	pub fn fly_to(self, position: Position, seconds: f64) {
		#[cfg(all(target_arch = "wasm32", feature = "web", not(feature = "extension")))]
		self.renderer.fly_to(position, seconds);
	}

	/// Fits displayed positions inside the padded viewport.
	pub fn frame(self, positions: &[Position], padding: Insets, seconds: f64) {
		#[cfg(all(target_arch = "wasm32", feature = "web", not(feature = "extension")))]
		self.renderer.frame(positions, padding, seconds);
	}

	/// Sets lighting time in Unix seconds.
	pub fn set_time(self, unix_seconds: f64) {
		#[cfg(all(target_arch = "wasm32", feature = "web", not(feature = "extension")))]
		self.renderer.set_time(unix_seconds);
	}

	/// Adds or replaces a path, ring or dot.
	pub fn set_overlay(self, id: u32, overlay: &Overlay) {
		#[cfg(all(target_arch = "wasm32", feature = "web", not(feature = "extension")))]
		self.renderer.set_overlay(id, overlay);
	}

	/// Removes a path, ring or dot.
	pub fn remove_overlay(self, id: u32) {
		#[cfg(all(target_arch = "wasm32", feature = "web", not(feature = "extension")))]
		self.renderer.remove_overlay(id);
	}

	/// Reveals a path over the given duration. A zero duration displays it immediately.
	pub fn reveal_path(self, id: u32, seconds: f64) {
		#[cfg(all(target_arch = "wasm32", feature = "web", not(feature = "extension")))]
		self.renderer.reveal_path(id, seconds);
	}

	/// Anchors a shared element by its ID. Position it at the viewport origin
	/// with `absolute left-0 top-0` so the renderer can translate it.
	pub fn set_anchor(self, id: u32, element_id: &str, position: Position, anchor: Anchor) {
		#[cfg(all(target_arch = "wasm32", feature = "web", not(feature = "extension")))]
		self.renderer.set_anchor(id, element_id, position, anchor);
	}

	/// Detaches an app-rendered element.
	pub fn remove_anchor(self, id: u32) {
		#[cfg(all(target_arch = "wasm32", feature = "web", not(feature = "extension")))]
		self.renderer.remove_anchor(id);
	}
}

pub(crate) fn provide() {
	GlobeHandle::provide();
}

#[cfg(all(target_arch = "wasm32", feature = "web", not(feature = "extension")))]
pub(crate) fn bind_viewport(visible: impl Fn() -> bool + Send + Sync + 'static) {
	use leptos::prelude::Effect;
	use leptos::prelude::Memo;

	let Some(globe) = GlobeHandle::current() else {
		return;
	};

	// The shared web renderer can rebuild the tree when its text bindings change.
	// Attachment follows route changes so those rebuilds keep the same GPU session.
	let visible = Memo::new(move |_| visible());
	Effect::new(move |_| {
		if visible.get() {
			web::mount(globe);
		}
	});
}

/// Fills its positioned parent. Sibling panels should follow it in tree order.
#[component]
pub fn GlobeViewport() -> Element {
	if !HAS_VIEWPORT {
		return View().class("absolute inset-0 bg-[#06080A]");
	}

	View()
		.id("plumb-globe-viewport")
		.class("absolute inset-0 bg-[#06080A]")
		.child(
			// The typed Scene3d constructor imports the SDK's renderer crate.
			// Its public element kind and scene ID render the same canvas without it.
			Element::new(NativeKind::Scene3d)
				.with_props(|props| props.scene3d = Some(1))
				.id(CANVAS_ID)
				.accessibility_label("Interactive Earth globe")
				.class("absolute inset-0 h-full w-full"),
		)
}

/// A complete scene from the current screen. The framing key only changes when
/// navigating or resizing the panel, so moving a dial leaves the camera alone.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Scene {
	pub key: String,
	pub time: Option<f64>,
	pub pins: Vec<Position>,
	pub positions: Vec<Position>,
	pub overlays: Vec<Overlay>,
	pub wide_panel: bool,
	pub detent: crate::ui::sheet::Detent,
	pub world: bool,
	pub shot: Option<WalkthroughShot>,
}

/// The camera pose of the current walkthrough stop.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct WalkthroughShot {
	pub position: Position,
	pub heading: f64,
	pub tilt: f64,
}

#[cfg(any(
	test,
	all(target_arch = "wasm32", feature = "web", not(feature = "extension"))
))]
pub(crate) fn move_seconds(walkthrough: bool, reduced_motion: bool) -> f64 {
	match (walkthrough, reduced_motion) {
		(_, true) => 0.0,
		(true, false) => 2.4,
		(false, false) => 0.5,
	}
}

impl GlobeHandle {
	pub(crate) fn present(self, scene: Scene) {
		#[cfg(all(target_arch = "wasm32", feature = "web", not(feature = "extension")))]
		self.renderer.present(self, scene);
		#[cfg(not(all(target_arch = "wasm32", feature = "web", not(feature = "extension"))))]
		let _ = scene;
	}
}
