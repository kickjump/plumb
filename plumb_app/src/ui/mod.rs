//! Plumb's UI kit: the design system as LeptosKit components.
//!
//! Every component here is a `#[component]` builder that renders the same tree on the web and as
//! native widgets, so each one sticks to what the generated native apps can draw (`View`, `Text`,
//! `Pressable`, `TextInput`, `ScrollView` and `Vector`) and to the Tailwind classes native
//! supports: no gradients, shadows, per-corner radii or per-edge borders. Layers come from tree
//! order, and every control works by tap alone.
//!
//! Start at [`theme`]. The `/kit` route renders every component in every state.

pub mod bob;
pub mod claim_row;
pub mod controls;
pub mod dial;
pub mod dial_state;
pub mod evidence_matrix;
pub mod gallery;
pub mod icon;
mod ink;
pub mod investigation;
mod lettering;
pub mod omnibox;
pub mod readout;
pub mod sheet;
pub mod theme;
pub mod verdict;
pub(crate) mod walkthrough;

#[cfg(test)]
mod tests {
	/// The generated native apps do not draw a box rounded with the full-radius class, so no
	/// component may use it. Pills name a real radius with `Radius::pill`.
	#[test]
	fn no_component_uses_the_full_radius_class() {
		let banned = ["rounded", "full"].join("-");
		let sources = [
			("bob", include_str!("bob.rs")),
			("claim_row", include_str!("claim_row.rs")),
			("controls", include_str!("controls.rs")),
			("dial", include_str!("dial.rs")),
			("gallery", include_str!("gallery.rs")),
			("icon", include_str!("icon.rs")),
			("omnibox", include_str!("omnibox.rs")),
			("readout", include_str!("readout.rs")),
			("sheet", include_str!("sheet.rs")),
			("theme", include_str!("theme.rs")),
			("verdict", include_str!("verdict.rs")),
		];
		for (name, source) in sources {
			assert!(
				!source.contains(&format!("{banned}\"")) && !source.contains(&format!("{banned} ")),
				"{name}.rs uses {banned}"
			);
		}
	}
}

/// Helpers for the widget tests.
#[cfg(test)]
pub(crate) mod testing {
	use reactive_graph::owner::Owner;

	/// Makes a reactive owner current on this thread and returns it. Hold the value for the
	/// whole test. A signal needs an owner when the workspace's feature unification turns on
	/// `sandboxed-arenas`, as it does when every workspace crate is tested together.
	pub(crate) fn owner() -> Owner {
		let owner = Owner::new();
		owner.set();
		owner
	}
}
