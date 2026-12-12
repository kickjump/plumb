//! Binds a mounted LeptosKit canvas to the browser's draw-on-demand renderer.

use std::cell::Cell;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use futures::future::AbortHandle;
use futures::future::Abortable;
use leptoskit::reactive::Set;
use leptoskit::reactive::StoredValue;
use leptoskit::reactive::UpdateValue;
use leptoskit::reactive::WithUntracked;
use leptoskit::reactive::WithValue;
use leptoskit::reactive::on_cleanup;
use plumb_globe::Camera;
use plumb_globe::Dash;
use plumb_globe::Dot;
use plumb_globe::EQUATORIAL_RADIUS;
use plumb_globe::GroundLighting;
use plumb_globe::ImagerySource;
use plumb_globe::Path;
use plumb_globe::PathPoint;
use plumb_globe::Ring;
use plumb_globe::StrokeStyle;
use plumb_globe::Viewpoint;
use plumb_globe::web::AnchorAlignment;
use plumb_globe::web::AnchorOptions;
use plumb_globe::web::GroundReadout;
use plumb_globe::web::TextureUrls;
use plumb_globe::web::WebGlobe;
use wasm_bindgen::JsCast;
use wasm_bindgen::JsValue;
use wasm_bindgen::closure::Closure;
use web_sys::HtmlCanvasElement;
use web_sys::HtmlElement;
use web_sys::PointerEvent;

use super::Anchor;
use super::Availability;
use super::CANVAS_ID;
use super::GlobeHandle;
use super::Insets;
use super::Overlay;
use super::Position;
use super::Scene;
use super::Tap;
use super::Tone;
use super::imagery_label::format_imagery;

const INSTANT: TextureUrls<'_> = TextureUrls {
	day: "/assets/generated/globe/instant/day.jpg",
	night: "/assets/generated/globe/instant/night.jpg",
	surface: "/assets/generated/globe/instant/surface.png",
};

const STANDARD: TextureUrls<'_> = TextureUrls {
	day: "/assets/generated/globe/standard/day.jpg",
	night: "/assets/generated/globe/standard/night.jpg",
	surface: "/assets/generated/globe/standard/surface.png",
};

const STARS: &str = "/assets/generated/globe/stars.bin";
const ATLAS_BASE: &str = "/_leptoskit/services/atlas";
const INSTANT_WIDTH: f64 = 768.0;
const STANDARD_WIDTH: f64 = 4096.0;
const CASE_APPROACH: f64 = 3_500.0;
const GROUND_MARK: u32 = u32::MAX;
const GROUND_MARK_STYLE: StrokeStyle = StrokeStyle {
	core: [0xff, 0xfa, 0xf0, 0xff],
	casing: [0x1b, 0x16, 0x22, 0xe6],
	width: 1.9,
	casing_width: 1.4,
};

#[wasm_bindgen::prelude::wasm_bindgen(inline_js = r##"
export function layoutSceneLabels() {
	const frame = document.getElementById("plumb-investigation");
	const layer = frame?.querySelector(":scope > #plumb-map-leaders");
	if (!layer) return;
	const viewport = frame.getBoundingClientRect();
	const controls = [...frame.querySelectorAll('[data-testid="panel"], [data-testid="sheet-layer"], [data-testid="sheet-omnibox"], [data-testid="walkthrough-stops"], [data-testid="walkthrough-caption"], [data-testid="walkthrough-top"], [data-testid="walkthrough-transport"]')];
	const bounds = controls.map(node => node.getBoundingClientRect());
	const moment = frame.querySelector("#plumb-map-moment");
	if (moment) {
		const omnibox = bounds[controls.findIndex(node => node.dataset.testid === "sheet-omnibox")];
		const top = omnibox?.width ? `${omnibox.bottom - viewport.top + 8}px` : "";
		if (moment.style.top !== top) moment.style.top = top;
		bounds.push(moment.getBoundingClientRect());
	}
	const occupied = bounds
		.filter(rect => rect.width && rect.height)
		.map(rect => ({
			x: rect.left - viewport.left,
			y: rect.top - viewport.top,
			w: rect.width,
			h: rect.height
		}));
	const pins = [];
	for (const node of frame.querySelectorAll('[data-testid="map-pin"]')) {
		if (node.style.visibility !== "visible") continue;
		// The globe host keeps this inline transform at the geographic anchor.
		const anchor = /^translate3d\(([-\d.]+)px,\s*([-\d.]+)px,/.exec(node.style.transform);
		if (!anchor) continue;
		pins.push({node, x:+anchor[1], y:+anchor[2], w:node.offsetWidth, h:node.offsetHeight});
	}

	const gap = 8;
	const overlaps = (a, b) => a.x < b.x+b.w+gap && a.x+a.w+gap > b.x
		&& a.y < b.y+b.h+gap && a.y+a.h+gap > b.y;
	let leaders = "";
	for (const {node, x, y, w, h} of pins) {
		const base = {x:x-w/2, y:y-h, w, h};
		const candidates = [[0,-14], [w/2+14,-14], [-w/2-14,-14], [0,h+14]];
		for (let row=1; row<=3; row++) {
			const up = -14-row*(h+gap);
			candidates.push([0,up], [w+gap,up], [-w-gap,up], [0,h+14+row*(h+gap)]);
		}
		const box = candidates.map(([dx,dy])=>({...base,x:base.x+dx,y:base.y+dy})).find(rect =>
			rect.x >= gap && rect.y >= gap && rect.x+rect.w <= viewport.width-gap
				&& rect.y+rect.h <= viewport.height-gap && !occupied.some(other=>overlaps(rect,other))
		);
		const translate = box ? `${box.x-base.x}px ${box.y-base.y}px` : "";
		if (node.style.translate !== translate) node.style.translate = translate;
		node.toggleAttribute("data-pin-crowded", !box);
		if (!box) continue;
		occupied.push(box);
		const endX = Math.max(box.x+7, Math.min(x, box.x+w-7));
		const endY = box.y < y ? box.y+h-3 : box.y+3;
		leaders += `M${x} ${y}Q${x} ${(y+endY)/2} ${endX} ${endY}M${x-4} ${y}h8M${x} ${y-4}v8`;
	}
	// The renderer can reuse this element on another route. Leave its children to LeptosKit.
	const drawingKey = `${viewport.width}x${viewport.height}:${leaders}`;
	if (layer.dataset.leaders !== drawingKey || !layer.style.getPropertyValue("--plumb-leader-ink")) {
		layer.dataset.leaders = drawingKey;
		const drawing = `<svg xmlns="http://www.w3.org/2000/svg" width="${viewport.width}" height="${viewport.height}" fill="none" stroke-linecap="round">
			<path d="${leaders}" stroke="#1b1622" stroke-width="4.2"/>
			<path d="${leaders}" stroke="#fffaf0" stroke-width="1.2"/>
		</svg>`;
		layer.style.setProperty("--plumb-leader-ink", leaders
			? `url("data:image/svg+xml,${encodeURIComponent(drawing)}")`
			: "none");
	}
}
export function recordGlobeFrame(submit, interval, altitude) {
	const samples = globalThis.__plumbGlobeFrames;
	if (Array.isArray(samples) && samples.length < 2048) samples.push([submit, interval, altitude]);
}
"##)]
extern "C" {
	#[wasm_bindgen::prelude::wasm_bindgen(js_name = layoutSceneLabels)]
	fn layout_scene_labels();
	#[wasm_bindgen::prelude::wasm_bindgen(js_name = recordGlobeFrame)]
	fn record_globe_frame(submit: f64, interval: f64, altitude: f64);
}

#[derive(Clone, Copy)]
pub(super) struct Renderer(StoredValue<Option<send_wrapper::SendWrapper<Session>>>);

struct Session {
	_host_taps: TapListener,
	_resize: Option<ResizeListener>,
	host: Rc<WebGlobe>,
	reveals: RefCell<BTreeMap<u32, Reveal>>,
	presented: RefCell<Option<Scene>>,
	queued: RefCell<Option<Scene>>,
	frame_size: Cell<[f64; 2]>,
	approach: Cell<Option<(Viewpoint, f64)>>,
	readout: RefCell<Option<(GroundReadout, Option<ImagerySource>)>>,
	ground_mark: Cell<GroundMark>,
}

#[derive(Clone, Copy, Default, PartialEq)]
enum GroundMark {
	#[default]
	None,
	Footprint([f64; 4], f64),
	Missing(i32, i32, f64),
}

#[derive(Clone, Copy)]
struct Reveal {
	start: f64,
	duration_ms: f64,
}

impl Renderer {
	pub(super) fn new() -> Self {
		Self(StoredValue::new(None))
	}

	fn with(self, draw: impl FnOnce(&Session)) {
		self.0.try_with_value(|session| {
			if let Some(session) = session {
				draw(session);
			}
		});
	}

	pub(super) fn fly_to(self, position: Position, seconds: f64) {
		self.with(|session| {
			session.approach.set(None);
			session
				.host
				.fly_to(Viewpoint::nadir(position.into()), seconds)
		});
	}

	pub(super) fn frame(self, positions: &[Position], padding: Insets, seconds: f64) {
		self.with(|session| {
			let positions: Vec<_> = positions.iter().copied().map(Into::into).collect();

			if !positions.is_empty() {
				session.approach.set(None);
				session.host.set_insets(plumb_globe::Insets {
					left: padding.left,
					top: padding.top,
					right: padding.right,
					bottom: padding.bottom,
				});
				session.host.frame_positions(&positions, seconds);
			}
		});
	}

	pub(super) fn set_time(self, unix_seconds: f64) {
		self.with(|session| session.host.set_time(unix_seconds));
	}

	pub(super) fn step_ground_photo(self, later: bool) {
		self.with(|session| {
			session.host.step_ground_photo(later);
		});
	}

	pub(super) fn set_ground_shadows(self, visible: bool) {
		self.with(|session| {
			session.host.set_ground_lighting(if visible {
				GroundLighting::ComputedShadows
			} else {
				GroundLighting::Photograph
			});
		});
	}

	fn cancel_approach(self) {
		self.with(|session| session.approach.set(None));
	}

	fn after_frame(self, globe: GlobeHandle, timing: plumb_globe::web::FrameTiming) {
		self.with(|session| {
			let camera = session.host.camera_position();
			record_globe_frame(
				timing.submit_ms,
				timing.interval_ms.unwrap_or(0.0),
				camera.altitude,
			);
			if let Some((destination, previous_floor)) = session.approach.get() {
				let floor = session
					.host
					.minimum_altitude()
					.max(destination.position.altitude);
				let longitude = (camera.longitude - destination.position.longitude + 180.0)
					.rem_euclid(360.0)
					- 180.0;
				let near =
					(camera.latitude - destination.position.latitude).hypot(longitude) < 0.02;
				if floor > previous_floor {
					session.approach.set(Some((destination, floor)));
				} else if near && floor + 1.0 < previous_floor {
					session.approach.set(
						(floor > destination.position.altitude).then_some((destination, floor)),
					);
					let seconds = if web_sys::window()
						.as_ref()
						.is_some_and(prefers_reduced_motion)
					{
						0.0
					} else {
						0.45
					};
					session.host.fly_to(destination, seconds);
				}
			}

			let ground = session.host.ground_readout();
			let satellite = session.host.centre_imagery();
			let mut cache = session.readout.borrow_mut();
			if cache
				.as_ref()
				.is_some_and(|(previous, source)| *previous == ground && *source == satellite)
			{
				globe.imagery.with_untracked(|label| {
					if let Some(label) = label {
						session.annotate_ground(&ground, label, camera.altitude);
					}
				});
				return;
			}
			let label = format_imagery(
				&ground,
				satellite.as_ref(),
				session.host.ground_focus_position(),
			);
			session.annotate_ground(&ground, &label, camera.altitude);
			*cache = Some((ground, satellite));
			if globe
				.imagery
				.with_untracked(|old| old.as_ref() != Some(&label))
			{
				globe.imagery.set(Some(label));
			}
		});
	}

	pub(super) fn set_overlay(self, id: u32, overlay: &Overlay) {
		self.with(|session| {
			session.reveals.borrow_mut().remove(&id);

			match overlay {
				Overlay::Path {
					points,
					tone,
					altitude_scale,
				} => {
					let points: Vec<_> = points
						.iter()
						.map(|point| {
							PathPoint {
								position: point.position.into(),
								time: point.time,
							}
						})
						.collect();
					session.host.set_path(
						id,
						Path {
							points: &points,
							style: stroke(*tone, if *tone == Tone::Reported { 1.8 } else { 4.0 }),
							dash: match tone {
								Tone::PushedHolds
								| Tone::PushedStrained
								| Tone::PushedBreaks
								| Tone::WalkthroughEstimate => Some(path_dash(points.as_slice())),
								Tone::Unknown | Tone::Context => Some(dash(120_000.0)),
								_ => None,
							},
							reveal: 1.0,
							head: (!matches!(tone, Tone::Reported | Tone::WalkthroughEstimate))
								.then_some(stroke(*tone, 7.0)),
							altitude_exaggeration: *altitude_scale,
						},
					);
				}
				Overlay::Ring {
					centre,
					radius_m,
					tone,
				} => {
					session.host.set_ring(
						id,
						Ring {
							centre: (*centre).into(),
							radius: *radius_m,
							style: stroke(*tone, 2.5),
							dash: Some(dash(radius_m * 0.08)),
						},
					);
				}
				Overlay::Dot { position, tone } => {
					session.host.set_dot(
						id,
						Dot {
							position: (*position).into(),
							style: stroke(*tone, 7.0),
						},
					);
				}
			}
		});
	}

	pub(super) fn remove_overlay(self, id: u32) {
		self.with(|session| {
			session.reveals.borrow_mut().remove(&id);
			session.host.remove_overlay(id);
		});
	}

	pub(super) fn reveal_path(self, id: u32, seconds: f64) {
		let Some(window) = web_sys::window() else {
			return;
		};
		let Some(clock) = window.performance() else {
			return;
		};
		let reduced_motion = prefers_reduced_motion(&window);

		self.with(|session| {
			let mut reveals = session.reveals.borrow_mut();
			reveals.remove(&id);

			if reduced_motion || !seconds.is_finite() || seconds <= 0.0 {
				session.host.set_path_reveal(id, 1.0);
			} else if session.host.set_path_reveal(id, 0.0) {
				reveals.insert(
					id,
					Reveal {
						start: clock.now(),
						duration_ms: seconds * 1000.0,
					},
				);
			}
		});
	}

	fn advance_reveals(self, now: f64) {
		self.with(|session| {
			session.reveals.borrow_mut().retain(|id, reveal| {
				let progress = ((now - reveal.start) / reveal.duration_ms).clamp(0.0, 1.0);
				session.host.set_path_reveal(*id, progress) && progress < 1.0
			});
		});
	}

	pub(super) fn set_anchor(self, id: u32, element_id: &str, position: Position, anchor: Anchor) {
		self.with(|session| {
			let element = web_sys::window()
				.and_then(|window| window.document())
				.and_then(|document| document.get_element_by_id(element_id))
				.and_then(|element| element.dyn_into::<HtmlElement>().ok());

			if let Some(element) = element {
				session.host.set_anchor(
					id,
					&element,
					position.into(),
					AnchorOptions {
						alignment: if anchor.above {
							AnchorAlignment::Above
						} else {
							AnchorAlignment::Centre
						},
						offset: anchor.offset,
					},
				);
			}
		});
	}

	pub(super) fn remove_anchor(self, id: u32) {
		self.with(|session| {
			session.host.remove_anchor(id);
		});
	}
}

impl Session {
	fn annotate_ground(&self, ground: &GroundReadout, label: &super::ImageryLabel, altitude: f64) {
		let mark = if label
			.photograph
			.as_ref()
			.is_some_and(|photo| photo.mixed.is_some())
			&& let Some(photo) = &ground.photograph
		{
			GroundMark::Footprint(
				photo.footprint().bounds,
				(altitude / 2_000.0).round() * 2_000.0,
			)
		} else if label.missing {
			let centre = self.host.ground_focus_position();
			GroundMark::Missing(
				(centre.latitude * 10_000.0).round() as i32,
				(centre.longitude * 10_000.0).round() as i32,
				(altitude * 0.18 / 10.0).round() * 10.0,
			)
		} else {
			GroundMark::None
		};
		if self.ground_mark.replace(mark) == mark {
			return;
		}
		match mark {
			GroundMark::None => {
				self.host.remove_overlay(GROUND_MARK);
			}
			GroundMark::Missing(lat, lon, radius) => {
				self.host.set_ring(
					GROUND_MARK,
					Ring {
						centre: plumb_globe::Position::new(
							f64::from(lat) * 0.0001,
							f64::from(lon) * 0.0001,
							0.0,
						),
						radius: radius.max(5.0),
						style: GROUND_MARK_STYLE,
						dash: Some(dash(radius.max(5.0) * 0.08)),
					},
				)
			}
			GroundMark::Footprint([west, south, east, north], altitude) => {
				let corners = [
					(south, west),
					(north, west),
					(north, east),
					(south, east),
					(south, west),
				];
				let points: Vec<_> = corners
					.windows(2)
					.flat_map(|edge| {
						(0..8).map(move |segment| {
							let t = f64::from(segment) / 8.0;
							PathPoint {
								position: plumb_globe::Position::new(
									edge[0].0 + (edge[1].0 - edge[0].0) * t,
									edge[0].1 + (edge[1].1 - edge[0].1) * t,
									3.0,
								),
								time: None,
							}
						})
					})
					.chain(std::iter::once(PathPoint {
						position: plumb_globe::Position::new(south, west, 3.0),
						time: None,
					}))
					.collect();
				self.host.set_path(
					GROUND_MARK,
					Path {
						points: &points,
						style: GROUND_MARK_STYLE,
						dash: Some(dash(altitude.max(1_000.0) * 0.012)),
						reveal: 1.0,
						head: None,
						altitude_exaggeration: 1.0,
					},
				);
			}
		}
	}
}

impl Renderer {
	pub(super) fn present(self, globe: GlobeHandle, scene: Scene) {
		self.with(|session| {
			let queued = session.queued.replace(Some(scene));
			if queued.is_none() {
				// Apply the scene after the DOM patch. The renderer schedules its own frame.
				// A callback owned by the rebuilding screen can be cancelled between dial updates.
				wasm_bindgen_futures::spawn_local(async move {
					self.with(|session| {
						if let Some(scene) = session.queued.take() {
							draw_scene(globe, session, scene);
						}
					});
				});
			}
		});
	}
}

fn prefers_reduced_motion(window: &web_sys::Window) -> bool {
	window
		.match_media("(prefers-reduced-motion: reduce)")
		.ok()
		.flatten()
		.is_some_and(|query| query.matches())
}

fn scene_viewpoint(scene: &Scene, [width, height]: [f64; 2], padding: Insets) -> Viewpoint {
	if let Some(shot) = scene.shot {
		return Viewpoint {
			heading: shot.heading,
			tilt: shot.tilt,
			..Viewpoint::nadir(shot.position.into())
		};
	}
	let centre = scene
		.positions
		.first()
		.copied()
		.unwrap_or(Position::new(26.0, -90.0, 0.0));
	let mut view = Viewpoint::nadir(centre.into());
	// A case overview opens at the case place. Its cross-regional claim pins
	// remain on the map, while claim routes frame their own evidence geometry.
	if scene
		.key
		.split_once(':')
		.is_some_and(|(_, tab)| matches!(tab, "claims" | "explanations" | "unknowns"))
	{
		view.position.altitude = CASE_APPROACH;
		return view;
	}
	let focal_length = height / (2.0 * (view.field_of_view.to_radians() / 2.0).tan());
	let free_width = width - padding.left - padding.right;
	let free_height = height - padding.top - padding.bottom;
	let narrow = width < f64::from(crate::ui::sheet::PANEL_FROM);
	let radius = 0.5
		* if narrow {
			free_width.max(free_height)
		} else {
			free_width.min(free_height)
		};
	let compose = (EQUATORIAL_RADIUS * focal_length / radius.max(1.0)).hypot(EQUATORIAL_RADIUS)
		- EQUATORIAL_RADIUS;
	let positions: Vec<_> = scene.positions.iter().copied().map(Into::into).collect();
	let mut camera = Camera::new(view, width.max(1.0) as u32, height.max(1.0) as u32);
	camera.set_insets(globe_insets(padding));
	let fit = if camera.frame_positions(&positions, 0.0) {
		view.position = camera.position();
		view.position.altitude
	} else {
		0.0
	};
	view.position.altitude = fit.max(if scene.world { compose } else { CASE_APPROACH });
	view
}

fn globe_insets(padding: Insets) -> plumb_globe::Insets {
	plumb_globe::Insets {
		left: padding.left,
		top: padding.top,
		right: padding.right,
		bottom: padding.bottom,
	}
}

fn draw_scene(globe: GlobeHandle, session: &Session, scene: Scene) {
	let mut last = session.presented.borrow_mut();
	let old = last.as_ref();
	if old.is_none_or(|old| old.time != scene.time) {
		globe.set_time(scene.time.unwrap_or_else(|| js_sys::Date::now() / 1000.0));
	}
	for (index, overlay) in scene.overlays.iter().enumerate() {
		if old.and_then(|old| old.overlays.get(index)) != Some(overlay) {
			globe.set_overlay(index as u32, overlay);
		}
	}
	if let Some(old) = old {
		for index in scene.overlays.len()..old.overlays.len() {
			globe.remove_overlay(index as u32);
		}
		for index in scene.pins.len()..old.pins.len() {
			globe.remove_anchor(index as u32);
		}
	}
	for (index, pin) in scene.pins.iter().enumerate() {
		globe.set_anchor(
			index as u32,
			&format!("plumb-map-pin-{index}"),
			*pin,
			Anchor {
				above: true,
				offset: [0.0, 0.0],
			},
		);
	}

	let window = web_sys::window();
	let size = window.as_ref().map_or([0.0; 2], |window| {
		[
			window
				.inner_width()
				.ok()
				.and_then(|size| size.as_f64())
				.unwrap_or_default(),
			window
				.inner_height()
				.ok()
				.and_then(|size| size.as_f64())
				.unwrap_or_default(),
		]
	});
	let resized = session.frame_size.replace(size) != size;
	let reframe = resized
		|| old.is_none_or(|old| {
			old.key != scene.key
				|| old.detent != scene.detent
				|| old.wide_panel != scene.wide_panel
				|| (scene.world && old.positions != scene.positions)
		});
	if reframe {
		let seconds = super::move_seconds(
			scene.shot.is_some(),
			window.as_ref().is_some_and(prefers_reduced_motion),
		);
		let mut padding =
			super::super::ui::sheet::globe_insets(size, scene.detent, scene.wide_panel);
		let narrow = size[0] < f64::from(crate::ui::sheet::PANEL_FROM);
		if scene.shot.is_some() {
			padding = if size[0] < 1000.0 {
				Insets {
					top: 264.0,
					bottom: size[1] * 0.48,
					..Insets::default()
				}
			} else {
				Insets {
					left: 506.0,
					bottom: size[1] * 0.16,
					..Insets::default()
				}
			};
		}
		if scene.world && narrow {
			padding.top = 84.0;
		}
		session.host.set_insets(globe_insets(padding));
		let destination = scene_viewpoint(&scene, size, padding);
		session.approach.set(
			(destination.position.altitude < 144_000.0).then_some((
				destination,
				session
					.host
					.minimum_altitude()
					.max(destination.position.altitude),
			)),
		);
		session.host.fly_to(destination, seconds);
	}

	*last = Some(scene);
}

impl From<Position> for plumb_globe::Position {
	fn from(position: Position) -> Self {
		Self::new(position.latitude, position.longitude, position.altitude)
	}
}

fn stroke(tone: Tone, width: f32) -> StrokeStyle {
	let core = match tone {
		Tone::Holds | Tone::PushedHolds => [0x7f, 0xa8, 0xd1, 0xff],
		Tone::Strained | Tone::PushedStrained => [0xf2, 0xc9, 0x4c, 0xff],
		Tone::Breaks | Tone::PushedBreaks => [0xf0, 0x85, 0x66, 0xff],
		Tone::Unknown => [0xd2, 0xce, 0xc3, 0xff],
		Tone::Reported => [0xff, 0xfa, 0xf0, 0xff],
		Tone::Context | Tone::WalkthroughEstimate => [0xc9, 0xcd, 0xd0, 0xff],
	};
	StrokeStyle {
		core,
		casing: [0x1b, 0x16, 0x22, 0xe6],
		width,
		casing_width: 1.75,
	}
}

fn path_dash(points: &[PathPoint]) -> Dash {
	let length: f64 = points
		.windows(2)
		.map(|pair| {
			pair[0]
				.position
				.to_ecef()
				.distance(pair[1].position.to_ecef())
		})
		.sum();
	dash((length / 14.0).max(1.0))
}

fn dash(length: f64) -> Dash {
	Dash {
		on: length,
		off: length * 0.55,
	}
}

pub(super) fn mount(globe: GlobeHandle) {
	let (abort, registration) = AbortHandle::new_pair();
	on_cleanup(move || {
		abort.abort();
		globe.renderer.0.try_update_value(|value| value.take());
		globe.availability.try_set(Availability::Loading);
		globe.tap.try_set(None);
		globe.imagery.try_set(None);
	});

	// spawn_local polls on a microtask after the shared tree has hydrated or mounted.
	wasm_bindgen_futures::spawn_local(async move {
		let _ = Abortable::new(start(globe), registration).await;
	});
}

async fn start(globe: GlobeHandle) {
	let renderer = globe.renderer;
	let (canvas, host) = match attach(globe).await {
		Ok(viewport) => viewport,
		Err(status) => {
			globe.availability.set(status);
			return;
		}
	};
	let host = Rc::new(host);
	host.enable_atlas(ATLAS_BASE);
	host.use_ground_capture_timeline();
	host.limit_zoom_to_resolution(std::f64::consts::TAU * EQUATORIAL_RADIUS / INSTANT_WIDTH);
	let taps = match TapListener::new(canvas, &host, globe) {
		Ok(listener) => listener,
		Err(error) => {
			web_sys::console::warn_1(&error);
			globe.availability.set(Availability::Unavailable);
			return;
		}
	};
	renderer.0.update_value(|session| {
		*session = Some(send_wrapper::SendWrapper::new(Session {
			_host_taps: taps,
			_resize: ResizeListener::new(renderer, globe),
			host: Rc::clone(&host),
			reveals: RefCell::default(),
			presented: RefCell::default(),
			queued: RefCell::default(),
			frame_size: Cell::default(),
			approach: Cell::default(),
			readout: RefCell::default(),
			ground_mark: Cell::default(),
		}))
	});
	globe.availability.set(Availability::Ready);

	let (textures, stars) = futures::join!(host.load_textures(STANDARD), host.load_stars(STARS));

	if textures.is_ok() {
		host.limit_zoom_to_resolution(std::f64::consts::TAU * EQUATORIAL_RADIUS / STANDARD_WIDTH);
	}

	for error in [textures, stars].into_iter().filter_map(Result::err) {
		web_sys::console::warn_1(&error);
	}
}

async fn attach(globe: GlobeHandle) -> Result<(HtmlCanvasElement, WebGlobe), Availability> {
	let renderer = globe.renderer;
	let window = web_sys::window().ok_or(Availability::Unavailable)?;
	let gpu = js_sys::Reflect::get(window.navigator().as_ref(), &JsValue::from_str("gpu"))
		.map_err(|_| Availability::NoWebGpu)?;

	if gpu.is_null() || gpu.is_undefined() {
		return Err(Availability::NoWebGpu);
	}

	let canvas = window
		.document()
		.and_then(|document| document.get_element_by_id(CANVAS_ID))
		.and_then(|element| element.dyn_into::<HtmlCanvasElement>().ok())
		.ok_or(Availability::Unavailable)?;
	let clock = window.performance().ok_or(Availability::Unavailable)?;
	let host = WebGlobe::attach(
		canvas.clone(),
		INSTANT,
		Viewpoint::nadir(plumb_globe::Position::new(26.0, -90.0, 24_000_000.0)),
		js_sys::Date::now() / 1000.0,
		move |timing| {
			renderer.advance_reveals(clock.now());
			layout_scene_labels();
			renderer.after_frame(globe, timing);
		},
	)
	.await
	.map_err(|error| {
		// The pinned web host reports a missing adapter or device as this JS Error.
		if error
			.dyn_ref::<js_sys::Error>()
			.is_some_and(|error| error.message() == "WebGPU is unavailable")
		{
			Availability::NoWebGpu
		} else {
			web_sys::console::warn_1(&error);
			Availability::Unavailable
		}
	})?;

	Ok((canvas, host))
}

type PointerListener = Closure<dyn FnMut(PointerEvent)>;

struct TapListener {
	canvas: HtmlCanvasElement,
	listener: PointerListener,
	wheel: Closure<dyn FnMut()>,
}

impl TapListener {
	const EVENTS: [&str; 4] = ["pointerdown", "pointermove", "pointerup", "pointercancel"];

	fn new(
		canvas: HtmlCanvasElement,
		host: &Rc<WebGlobe>,
		globe: GlobeHandle,
	) -> Result<Self, JsValue> {
		let start = Cell::new(None);
		let target = canvas.clone();
		let host = Rc::downgrade(host);
		let listener: PointerListener = Closure::new(move |event: PointerEvent| {
			let pixel = [f64::from(event.client_x()), f64::from(event.client_y())];

			if event.type_() == "pointerdown" {
				globe.renderer.cancel_approach();
				start.set(
					(event.is_primary() && event.button() == 0)
						.then_some((event.pointer_id(), pixel)),
				);
				return;
			}

			let Some((id, [x, y])) = start.get() else {
				return;
			};

			if id != event.pointer_id() {
				return;
			}

			let kind = event.type_();
			if kind == "pointercancel" || (pixel[0] - x).hypot(pixel[1] - y) > 6.0 {
				start.set(None);
				return;
			}

			if kind == "pointerup" {
				start.set(None);
				let Some(host) = host.upgrade() else { return };
				let bounds = target.get_bounding_client_rect();
				let pixel = [pixel[0] - bounds.left(), pixel[1] - bounds.top()];
				let overlay = host.pick_overlay(pixel, 8.0).map(|hit| hit.id);
				globe.tap.set(Some(Tap { pixel, overlay }));
			}
		});
		let wheel = Closure::new(move || globe.renderer.cancel_approach());
		let subscription = Self {
			canvas,
			listener,
			wheel,
		};

		for event in Self::EVENTS {
			subscription
				.canvas
				.add_event_listener_with_callback_and_bool(
					event,
					subscription.listener.as_ref().unchecked_ref(),
					true,
				)?;
		}
		subscription
			.canvas
			.add_event_listener_with_callback_and_bool(
				"wheel",
				subscription.wheel.as_ref().unchecked_ref(),
				true,
			)?;

		Ok(subscription)
	}
}

impl Drop for TapListener {
	fn drop(&mut self) {
		for event in Self::EVENTS {
			let _ = self.canvas.remove_event_listener_with_callback_and_bool(
				event,
				self.listener.as_ref().unchecked_ref(),
				true,
			);
		}
		let _ = self.canvas.remove_event_listener_with_callback_and_bool(
			"wheel",
			self.wheel.as_ref().unchecked_ref(),
			true,
		);
	}
}

struct ResizeListener {
	window: web_sys::Window,
	callback: Closure<dyn FnMut()>,
}

impl ResizeListener {
	fn new(renderer: Renderer, globe: GlobeHandle) -> Option<Self> {
		let window = web_sys::window()?;
		let callback: Closure<dyn FnMut()> = Closure::new(move || {
			renderer.with(|session| {
				let scene = session.presented.borrow().clone();
				if let Some(scene) = scene {
					renderer.present(globe, scene);
				}
			});
		});
		window
			.add_event_listener_with_callback("resize", callback.as_ref().unchecked_ref())
			.ok()?;
		Some(Self { window, callback })
	}
}

impl Drop for ResizeListener {
	fn drop(&mut self) {
		let _ = self
			.window
			.remove_event_listener_with_callback("resize", self.callback.as_ref().unchecked_ref());
	}
}
