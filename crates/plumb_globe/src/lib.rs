//! A draw-on-demand WGS84 globe for a host-owned wgpu device.

mod camera;
mod earth;

pub use camera::Camera;
pub use camera::Input;
pub use camera::Viewpoint;
pub use earth::EQUATORIAL_RADIUS;
pub use earth::POLAR_RADIUS;
pub use earth::Position;
pub use earth::sun_direction;

mod atmosphere;
mod render;
mod stars;

pub use render::Globe;
pub use render::Quality;
pub use render::RgbaImage;
pub use render::TextureSet;

#[cfg(all(feature = "web", target_arch = "wasm32"))]
pub mod web;
