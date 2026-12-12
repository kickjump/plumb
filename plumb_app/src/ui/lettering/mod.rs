//! System type shared by native and browser renderers.

use leptoskit::native::Role;
use leptoskit::prelude::*;

use super::theme::Token;
use super::theme::color;

pub(super) fn lettering(text: String, size: u32, colour: Token) -> Element {
	Text(text.clone()).aria_label(text).class(format!(
		"text-[{size}px] font-semibold max-w-full {}",
		colour.text
	))
}

pub(super) fn heading(text: String, size: u32, level: u32) -> Element {
	View()
		.role(Role::Heading)
		.aria_level(level)
		.aria_label(text.clone())
		.child(lettering(text, size, color::INK).aria_hidden(true))
}
