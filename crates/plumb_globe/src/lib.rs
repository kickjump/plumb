//! A draw-on-demand WGS84 globe for a host-owned wgpu device.

mod camera;
mod earth;
mod framing;
mod overlay;
mod overlay_geometry;
mod overlay_render;
mod overlay_screen;

pub use camera::Camera;
pub use camera::Input;
pub use camera::Viewpoint;
pub use earth::EQUATORIAL_RADIUS;
pub use earth::POLAR_RADIUS;
pub use earth::Position;
pub use earth::sun_direction;
pub use framing::Insets;
pub use overlay::Dash;
pub use overlay::Dot;
pub use overlay::OverlayHit;
pub use overlay::OverlayId;
pub use overlay::OverlayKind;
pub use overlay::Path;
pub use overlay::PathPoint;
pub use overlay::Ring;
pub use overlay::StrokeStyle;

mod atmosphere;
#[path = "../../plumb_atlas/src/feature_wire.rs"]
mod feature_wire;
mod ground;
#[path = "../../plumb_atlas/src/ground_wire.rs"]
mod ground_wire;
pub use ground::GroundCapture;
pub use ground::GroundImage;
pub use ground::GroundLighting;
pub use ground::closest_ground_capture;
pub use ground::ground_catalogue_url;
pub use ground::ground_jpeg_size;
pub use ground::preferred_ground_capture;
pub use ground_wire::MAX_CAPTURES as MAX_GROUND_CAPTURES;
mod imagery;
mod imagery_atlas;
mod imagery_swath;
mod place;
mod place_mesh;
mod place_render;
pub use place::FeatureCoverage;
pub use place::PlaceCoverage;
pub use place::PlaceHeight;
pub use place::PlaceStyle;
pub use place::PlaceTile;
pub use place::PlaceTileData;
mod render;

pub use imagery::ImageryLayer;
pub use imagery::ImageryRequests;
pub use imagery::ImagerySource;
pub use imagery::Observation;
pub use imagery::TileAddress;
pub use imagery::TileRequest;
mod stars;

pub use render::Globe;
pub use render::Quality;
pub use render::RgbaImage;
pub use render::TextureSet;

#[cfg(all(feature = "web", target_arch = "wasm32"))]
pub mod web;

#[cfg(all(feature = "web", target_arch = "wasm32"))]
mod web_imagery;

#[cfg(all(feature = "web", target_arch = "wasm32"))]
mod web_anchors;

#[cfg(all(feature = "web", target_arch = "wasm32"))]
mod web_places;

#[cfg(all(feature = "web", target_arch = "wasm32"))]
mod web_ground;
