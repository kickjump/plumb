use glam::DVec2;
use web_sys::CssStyleDeclaration;
use web_sys::HtmlElement;

use crate::Camera;
use crate::Position;
use crate::web::AnchorOptions;

#[derive(Default)]
pub(crate) struct Anchors(Vec<(u32, Anchor)>);

struct Anchor {
	position: Position,
	options: AnchorOptions,
	style: CssStyleDeclaration,
	original_transform: String,
	original_visibility: String,
	transform: Option<(DVec2, crate::web::AnchorAlignment)>,
	visible: Option<bool>,
}

impl Anchors {
	pub(crate) fn insert(
		&mut self,
		id: u32,
		element: &HtmlElement,
		position: Position,
		options: AnchorOptions,
	) {
		self.remove(id);
		let style = element.style();
		let mut anchor = Anchor {
			position,
			options,
			original_transform: style.get_property_value("transform").unwrap_or_default(),
			original_visibility: style.get_property_value("visibility").unwrap_or_default(),
			style,
			transform: None,
			visible: None,
		};
		anchor.show(false);
		self.0.push((id, anchor));
	}

	pub(crate) fn update(&mut self, id: u32, position: Position, options: AnchorOptions) -> bool {
		self.0
			.iter_mut()
			.find(|(key, _)| *key == id)
			.is_some_and(|(_, anchor)| {
				anchor.position = position;
				anchor.options = options;
				true
			})
	}

	pub(crate) fn remove(&mut self, id: u32) -> bool {
		let Some(index) = self.0.iter().position(|(key, _)| *key == id) else {
			return false;
		};
		self.0.swap_remove(index);
		true
	}

	pub(crate) fn project(&mut self, camera: &Camera, css_per_pixel: DVec2) {
		for (_, anchor) in &mut self.0 {
			let projected = camera.project(anchor.position);
			if let Some(pixel) = projected {
				let offset = DVec2::from_array(anchor.options.offset);
				let pixel = pixel * css_per_pixel
					+ if offset.is_finite() {
						offset
					} else {
						DVec2::ZERO
					};
				// Keep subpixel motion while avoiding writes for negligible changes.
				let pixel = (pixel * 64.0).round() / 64.0;
				let alignment = anchor.options.alignment;
				if anchor.transform != Some((pixel, alignment)) {
					let y = match alignment {
						crate::web::AnchorAlignment::Centre => "-50%",
						crate::web::AnchorAlignment::Above => "-100%",
					};
					let transform = format!(
						"translate3d({}px, {}px, 0) translate(-50%, {y})",
						pixel.x, pixel.y,
					);
					let _ = anchor.style.set_property("transform", &transform);
					anchor.transform = Some((pixel, alignment));
				}
			}
			anchor.show(projected.is_some());
		}
	}
}

impl Anchor {
	fn show(&mut self, visible: bool) {
		if self.visible != Some(visible) {
			let _ = self
				.style
				.set_property("visibility", if visible { "visible" } else { "hidden" });
			self.visible = Some(visible);
		}
	}
}

impl Drop for Anchor {
	fn drop(&mut self) {
		let _ = self
			.style
			.set_property("transform", &self.original_transform);
		let _ = self
			.style
			.set_property("visibility", &self.original_visibility);
	}
}
