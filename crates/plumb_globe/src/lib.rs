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
mod imagery;
mod imagery_atlas;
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
