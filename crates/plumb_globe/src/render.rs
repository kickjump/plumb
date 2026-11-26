use bytemuck::Pod;
use bytemuck::Zeroable;

use crate::Camera;
use crate::GroundCapture;
use crate::GroundLighting;
use crate::ImageryRequests;
use crate::ImagerySource;
use crate::Observation;
use crate::Position;
use crate::TileAddress;
use crate::TileRequest;
use crate::Viewpoint;
use crate::atmosphere::HEIGHT;
use crate::atmosphere::optical_columns;
use crate::camera::Frame;
use crate::earth::EQUATORIAL_RADIUS;
use crate::earth::SCALE;
use crate::ground::GroundPhoto;
use crate::imagery::Decoded;
use crate::imagery::Stream;
use crate::imagery::ViewLevels;
use crate::imagery::{self};
use crate::imagery_atlas::Atlas;
use crate::overlay_render::OverlayRenderer;
use crate::place::Place;
use crate::place_render::PlaceRenderer;
use crate::stars::Stars;
use crate::stars::earth_rotation;
use crate::sun_direction;

/// Runtime quality setting. Both settings use the same Earth and Sun geometry.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Quality {
	/// Optical column lookup with one lighting sample per segment away from sunrise and sunset.
	Low,
	/// Fourteen view-path samples for direct and multiple atmospheric scattering.
	#[default]
	High,
}

/// North-up equirectangular textures with Greenwich at the horizontal midpoint.
#[derive(Clone)]
pub struct TextureSet {
	/// sRGB day imagery.
	pub day: wgpu::TextureView,
	/// Linear UNORM city light intensity in the red channel.
	pub night: wgpu::TextureView,
	/// Linear UNORM surface data. RG encodes tangent normal (east, north) around
	/// byte value 128. Blue is water coverage.
	pub surface: wgpu::TextureView,
}

/// A tightly packed RGBA8 image in row-major order.
#[derive(Clone, Copy)]
pub struct RgbaImage<'a> {
	/// Width in texels.
	pub width: u32,
	/// Height in texels.
	pub height: u32,
	/// Four bytes per pixel, starting with the northwestern texel.
	pub bytes: &'a [u8],
}

impl TextureSet {
	/// Uploads a set of north-up equirectangular RGBA8 images.
	///
	/// # Errors
	///
	/// Returns an error if a dimension is zero or exceeds the device limit, or if
	/// the byte count does not match the dimensions.
	pub fn from_rgba8(
		device: &wgpu::Device,
		queue: &wgpu::Queue,
		day: RgbaImage<'_>,
		night: RgbaImage<'_>,
		surface: RgbaImage<'_>,
	) -> Result<Self, &'static str> {
		let max_size = device.limits().max_texture_dimension_2d;

		for image in [day, night, surface] {
			if image.width == 0
				|| image.height == 0
				|| image.width > max_size
				|| image.height > max_size
				|| u64::from(image.width) * u64::from(image.height) * 4 != image.bytes.len() as u64
			{
				return Err("invalid RGBA8 image dimensions or byte count");
			}
		}

		let upload = |image: RgbaImage<'_>, srgb| {
			upload_rgba(device, queue, image.width, image.height, srgb, image.bytes)
		};

		Ok(Self {
			day: upload(day, true),
			night: upload(night, false),
			surface: upload(surface, false),
		})
	}
}

/// Earth and overlay renderer on a host-owned device.
pub struct Globe {
	device: wgpu::Device,
	queue: wgpu::Queue,
	pipeline: wgpu::RenderPipeline,
	bindings: wgpu::BindGroup,
	uniform: wgpu::Buffer,
	earth_sampler: wgpu::Sampler,
	column_sampler: wgpu::Sampler,
	columns: wgpu::TextureView,
	textures: TextureSet,
	imagery: Option<(Stream, Atlas)>,
	ground: Option<GroundPhoto>,
	bundled_metres: Option<f64>,
	ground_lighting: GroundLighting,
	paper_ground: bool,
	date: Option<time::Date>,
	unix_seconds: f64,
	places: Option<Place>,
	place_style: crate::PlaceStyle,
	place_comparison: Option<i64>,
	place_renderer: Option<PlaceRenderer>,
	pub(crate) camera: Camera,
	pub(crate) overlays: OverlayRenderer,
	quality: Quality,
	sun: glam::DVec3,
	format: wgpu::TextureFormat,
	stars: Option<Stars>,
	sky_rotation: glam::DQuat,
}

#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct Uniform {
	eye: [f32; 4],
	sun: [f32; 4],
	forward: [f32; 4],
	right: [f32; 4],
	up: [f32; 4],
	imagery: [f32; 4],
	photo: [[f32; 4]; 3],
}

impl Globe {
	/// Creates a renderer for a single-sampled sRGB or UNORM target format.
	///
	/// UNORM targets receive sRGB-encoded values. Pass the format of the actual
	/// view used for rendering, which can differ from the backing texture format.
	pub fn new(
		device: &wgpu::Device,
		queue: &wgpu::Queue,
		format: wgpu::TextureFormat,
		camera: Camera,
		unix_seconds: f64,
		textures: &TextureSet,
	) -> Self {
		let pipeline = pipeline(device, format);
		let uniform = device.create_buffer(&wgpu::BufferDescriptor {
			label: Some("globe frame"),
			size: size_of::<Uniform>() as u64,
			usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
			mapped_at_creation: false,
		});
		let earth_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
			label: Some("longitude wrap"),
			address_mode_u: wgpu::AddressMode::Repeat,
			min_filter: wgpu::FilterMode::Linear,
			mag_filter: wgpu::FilterMode::Linear,
			..Default::default()
		});
		let column_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
			label: Some("optical column interpolation"),
			min_filter: wgpu::FilterMode::Linear,
			mag_filter: wgpu::FilterMode::Linear,
			..Default::default()
		});
		let columns = optical_columns(device, queue);
		let bindings = bind_group(
			device,
			&pipeline,
			&uniform,
			[&earth_sampler, &column_sampler],
			textures,
			&columns,
			[
				&textures.day,
				&textures.surface,
				&textures.day,
				&textures.day,
			],
		);

		Self {
			device: device.clone(),
			queue: queue.clone(),
			pipeline,
			bindings,
			uniform,
			earth_sampler,
			column_sampler,
			columns,
			textures: textures.clone(),
			imagery: None,
			ground: None,
			bundled_metres: None,
			ground_lighting: GroundLighting::Photograph,
			paper_ground: false,
			date: imagery::utc_date(unix_seconds),
			unix_seconds,
			places: None,
			place_style: crate::PlaceStyle::default(),
			place_comparison: None,
			place_renderer: None,
			camera,
			overlays: OverlayRenderer::new(device, format),
			quality: Quality::default(),
			sun: sun_direction(unix_seconds),
			format,
			stars: None,
			sky_rotation: earth_rotation(unix_seconds),
		}
	}

	/// Returns the camera for coordinate mapping.
	pub const fn camera(&self) -> &Camera {
		&self.camera
	}

	/// Returns the camera for feeding input, updating time-based motion or resizing.
	pub const fn camera_mut(&mut self) -> &mut Camera {
		&mut self.camera
	}

	/// Changes the camera viewpoint and requests a new frame.
	pub fn set_viewpoint(&mut self, viewpoint: Viewpoint) {
		self.camera.set_viewpoint(viewpoint);
	}

	/// Changes the UTC time, in Unix seconds, and requests a new frame.
	pub fn set_time(&mut self, unix_seconds: f64) {
		if unix_seconds.is_finite() {
			let sun = sun_direction(unix_seconds);
			let rotation = earth_rotation(unix_seconds);
			self.date = imagery::utc_date(unix_seconds);
			self.unix_seconds = unix_seconds;
			if let Some(places) = &mut self.places {
				places.set_time(unix_seconds.floor() as i64);
			}

			if self.sun != sun || self.sky_rotation != rotation {
				self.sun = sun;
				self.sky_rotation = rotation;
				self.camera.invalidate();
			}
		}
	}

	/// Enables near-field terrain and dated map features. The host serves
	/// requests from [`Self::place_requests`] and supplies [`crate::PlaceTileData`].
	pub fn enable_places(&mut self) {
		if self.places.is_none() {
			let mut place = Place::new(self.unix_seconds.floor() as i64);
			place.style = self.place_style;
			place.set_comparison(self.place_comparison);
			self.places = Some(place);
			self.camera.invalidate();
		}
	}

	/// Takes newly needed tile addresses for the current camera.
	pub fn place_requests(&mut self) -> Vec<crate::PlaceTile> {
		let probe = self.probes_place();
		self.places
			.as_mut()
			.map_or_else(Vec::new, |places| places.requests(&self.camera, probe))
	}

	/// Whether a pending place download is still needed after updating the request queue.
	pub fn wants_place_tile(&self, tile: crate::PlaceTile) -> bool {
		(Place::opacity(&self.camera) > 0.0 || self.probes_place())
			&& self.places.as_ref().is_some_and(|place| place.wants(tile))
	}

	fn probes_place(&self) -> bool {
		self.bundled_metres.is_some()
			&& self.camera.position().altitude < crate::ground::MAX_GROUND_ALTITUDE
	}

	#[cfg(all(feature = "web", target_arch = "wasm32"))]
	pub(crate) fn reset_atlas(&mut self) {
		self.clear_ground_photo();
		self.places = None;
		self.imagery = None;
		self.place_renderer = None;
		self.rebind_textures();
	}

	/// Allows failed downloads to be requested again by [`Self::place_requests`].
	pub fn retry_failed_place_tiles(&mut self) {
		if let Some(places) = &mut self.places {
			places.retry_failed();
			self.camera.invalidate();
		}
	}

	/// Installs a tile if the current camera still requests it.
	pub fn finish_place_tile(&mut self, tile: crate::PlaceTile, data: crate::PlaceTileData<'_>) {
		if let Some(places) = &mut self.places
			&& places.finish(tile, data)
		{
			self.camera.invalidate();
		}
	}

	/// Changes the material style of the near-field place model.
	pub fn set_place_style(&mut self, style: crate::PlaceStyle) {
		self.place_style = style;
		if let Some(places) = &mut self.places {
			places.style = style;
			self.camera.invalidate();
		}
	}

	/// Highlights versions added since a reference UTC second in green and
	/// versions present only at the reference time in orange. Pass `None` to clear.
	pub fn set_place_comparison(&mut self, reference_unix_second: Option<i64>) {
		self.place_comparison = reference_unix_second;
		if let Some(places) = &mut self.places {
			places.set_comparison(reference_unix_second);
			self.camera.invalidate();
		}
	}

	/// Advances near-field temporal transitions by elapsed real seconds.
	pub fn advance_places(&mut self, seconds: f64) {
		if let Some(places) = &mut self.places
			&& places.animate(seconds)
		{
			self.camera.invalidate();
		}
	}

	/// Describes near-field data and survey coverage at a surface position.
	pub fn place_coverage_at(&self, position: Position) -> crate::PlaceCoverage {
		self.places
			.as_ref()
			.map_or_else(crate::PlaceCoverage::default, |places| {
				places.coverage(&self.camera, position)
			})
	}

	/// Returns the tallest active building extrusion containing the map point.
	pub fn place_height_at(&self, position: Position) -> Option<crate::PlaceHeight> {
		self.places
			.as_ref()
			.filter(|_| Place::opacity(&self.camera) > 0.0)?
			.height_at(position)
	}

	/// Loads the J2000 bright stars written by `cargo xtask assets` and requests a frame.
	///
	/// Each six-byte record stores little-endian RA and declination as fractions
	/// of [0°, 360°] and [−90°, 90°], then magnitude (−2 to 8) and B−V (−0.5 to 2.5)
	/// as one-byte fractions. The payload has no header.
	///
	/// # Errors
	///
	/// Returns an error for incomplete records, an empty payload or over 60,000 bytes.
	pub fn set_star_catalogue(&mut self, bytes: &[u8]) -> Result<(), &'static str> {
		self.stars = Some(Stars::new(&self.device, self.format, bytes)?);
		self.camera.invalidate();
		Ok(())
	}

	/// Changes the shader quality without rebuilding the pipeline.
	pub fn set_quality(&mut self, quality: Quality) {
		if quality != self.quality {
			self.quality = quality;
			self.camera.invalidate();
		}
	}

	/// Uploads one capture and its optional overview. A later capture replaces both images together.
	///
	/// # Errors
	/// Returns an error if the images do not match the bounded manifest or the device limits.
	pub fn set_ground_photo(
		&mut self,
		capture: GroundCapture,
		detail: RgbaImage<'_>,
		overview: Option<RgbaImage<'_>>,
	) -> Result<(), &'static str> {
		let matches = |expected: &crate::GroundImage, image: RgbaImage<'_>| {
			expected.size == [image.width, image.height]
				&& image.width.max(image.height) <= self.device.limits().max_texture_dimension_2d
				&& u64::from(image.width) * u64::from(image.height) * 4 == image.bytes.len() as u64
		};
		let overview_matches = match (&capture.overview, overview) {
			(Some(expected), Some(image)) => matches(expected, image),
			(None, None) => true,
			_ => false,
		};
		if !capture.valid() || !matches(&capture.detail, detail) || !overview_matches {
			return Err("invalid ground photograph dimensions or byte count");
		}
		self.clear_ground_photo();
		let upload = |image: RgbaImage<'_>| {
			upload_rgba(
				&self.device,
				&self.queue,
				image.width,
				image.height,
				true,
				image.bytes,
			)
		};
		let detailed = upload(detail);
		let regional = overview.map_or_else(|| detailed.clone(), upload);
		self.ground = Some(GroundPhoto {
			meta: capture,
			views: [detailed, regional],
		});
		self.update_ground_zoom_limit();
		self.rebind_textures();
		Ok(())
	}

	/// Removes the dated ground photograph and releases its two textures.
	pub fn clear_ground_photo(&mut self) {
		if self.ground.take().is_some() {
			self.update_ground_zoom_limit();
			self.rebind_textures();
		}
	}

	/// Returns the local photograph's metadata, when loaded in Plain style.
	pub fn ground_photo(&self) -> Option<&GroundCapture> {
		self.ground
			.as_ref()
			.filter(|_| self.place_style == crate::PlaceStyle::Plain)
			.map(|photo| &photo.meta)
	}

	#[cfg(all(feature = "web", target_arch = "wasm32"))]
	pub(crate) fn selected_seconds(&self) -> i64 {
		self.unix_seconds.floor() as i64
	}

	/// Changes whether calculated shadow markings are shown on top of the photograph.
	pub fn set_ground_lighting(&mut self, lighting: GroundLighting) {
		self.ground_lighting = lighting;
		self.camera.invalidate();
	}

	#[cfg(all(feature = "web", target_arch = "wasm32"))]
	pub(crate) fn ground_lighting(&self) -> GroundLighting {
		self.ground_lighting
	}

	#[cfg(all(feature = "web", target_arch = "wasm32"))]
	pub(crate) fn use_paper_ground(&mut self) {
		self.paper_ground = true;
		self.camera.invalidate();
	}

	#[cfg(all(feature = "web", target_arch = "wasm32"))]
	pub(crate) fn set_bundled_metres(&mut self, metres: f64) {
		self.bundled_metres = metres.is_finite().then_some(metres.max(1.0));
		self.update_ground_zoom_limit();
		self.camera.invalidate();
	}

	fn update_ground_zoom_limit(&mut self) {
		let position = self.camera.position();
		let floor = self
			.ground
			.as_ref()
			.filter(|ground| {
				self.place_style == crate::PlaceStyle::Plain
					&& ground
						.meta
						.footprint()
						.contains(position.latitude, crate::ground::wrap(position.longitude))
			})
			.map_or_else(
				|| self.context_zoom_limit(position),
				|ground| {
					let Some(place) = self
						.places
						.as_ref()
						.filter(|_| position.altitude < 16_000.0)
					else {
						return ground.clearance();
					};
					let elevation = place.terrain_elevation(position).unwrap_or(0.0);
					let (crest, relief) = place.terrain_envelope(Place::focus(&self.camera));
					// Flat sites use the photo resolution. Strong relief also needs room
					// for the coarser DEM and the foreshortening of the orthophoto.
					let roughness = ((relief - 80.0) / 300.0).clamp(0.0, 1.0);
					let clearance = ground.clearance().max(2_560.0 * roughness);
					elevation.max(crest) + clearance
				},
			);
		self.camera.set_minimum_altitude(floor);
	}

	fn context_zoom_limit(&self, position: Position) -> f64 {
		let Some(bundled_metres) = self.bundled_metres else {
			return 0.0;
		};
		let fallback = (bundled_metres * 10.0).min(144_000.0);
		if position.altitude >= crate::ground::MAX_GROUND_ALTITUDE {
			return fallback;
		}
		let focus = Place::focus(&self.camera);
		if let Some(place) = &self.places
			&& let Some(elevation) = place.terrain_elevation(focus)
		{
			let (crest, relief) = place.terrain_envelope(focus);
			let roughness = ((relief - 80.0) / 300.0).clamp(0.0, 1.0);
			// GLO-30 samples at nominal 30 m. Use the same 64-sample
			// clearance convention as the ground photograph.
			return elevation.max(crest) + 1_920.0_f64.max(2_560.0 * roughness);
		}
		// Leave room to request the one near-field probe while keeping the
		// coarse fallback in view. A finer loaded GIBS level relaxes the limit.
		match self.imagery_at(focus) {
			ImagerySource::Daily { level, .. } | ImagerySource::BlackMarble { level, .. } => {
				let metres = (0.8 * std::f64::consts::TAU * crate::EQUATORIAL_RADIUS)
					/ (512.0 * f64::from(1_u32 << level));
				fallback.min(metres * 64.0)
			}
			ImagerySource::BlueMarble | ImagerySource::NightComposite => fallback,
		}
	}

	/// Replaces the surface imagery and requests a new frame.
	pub fn set_textures(&mut self, textures: &TextureSet) {
		self.textures = textures.clone();
		self.rebind_textures();
	}

	fn rebind_textures(&mut self) {
		let tile_views = self.imagery.as_ref().map_or(
			[&self.textures.day, &self.textures.surface],
			|(_, atlas)| [&atlas.tiles_view, &atlas.page_view],
		);
		let photo_views = self
			.ground
			.as_ref()
			.map_or([&self.textures.day; 2], |ground| {
				[&ground.views[0], &ground.views[1]]
			});
		self.bindings = bind_group(
			&self.device,
			&self.pipeline,
			&self.uniform,
			[&self.earth_sampler, &self.column_sampler],
			&self.textures,
			&self.columns,
			[tile_views[0], tile_views[1], photo_views[0], photo_views[1]],
		);
		self.camera.invalidate();
	}

	/// Enables dated GIBS imagery. The host takes requests with `imagery_requests`,
	/// downloads and decodes each tile, then returns it with `finish_tile`.
	/// Requires a device with at least 4096 × 4096 textures.
	/// Returns false when the device cannot hold the atlas.
	pub fn enable_imagery(&mut self) -> bool {
		self.enable_imagery_layout(false)
	}

	/// Enables a 16-tile, 16 MiB GIBS cache for renderers with a local photo budget.
	pub fn enable_compact_imagery(&mut self) -> bool {
		self.enable_imagery_layout(true)
	}

	fn enable_imagery_layout(&mut self, compact: bool) -> bool {
		if self.device.limits().max_texture_dimension_2d < 4096 {
			return false;
		}

		if self.imagery.is_none() {
			self.imagery = Some((
				Stream::new(if compact {
					16
				} else {
					imagery::capacity(Quality::High)
				}),
				Atlas::new(&self.device, compact),
			));
			self.rebind_textures();
		}

		true
	}

	/// Updates the request queue to match the current camera and UTC time.
	/// It also queues at most one finished tile upload for the next submission.
	pub fn imagery_requests(&mut self) -> ImageryRequests {
		self.update_imagery(false)
	}

	pub(crate) fn update_imagery(&mut self, fade_in: bool) -> ImageryRequests {
		let photo = self.context_photo();
		let date = photo
			.filter(|capture| !self.paper_ground && capture.capture_through.is_none())
			.and_then(|capture| imagery::utc_date(capture.captured as f64))
			.or(self.date);
		// The local context uses daylight imagery even when the modeled scene is dark.
		let imagery_sun = if photo.is_some() {
			self.camera.position().to_ecef().normalize()
		} else {
			self.sun
		};
		let Some((stream, atlas)) = self.imagery.as_mut() else {
			return ImageryRequests::default();
		};
		let Some(date) = date else {
			return ImageryRequests::default();
		};
		let (levels, requests) = stream.update(
			&self.camera,
			date,
			imagery_sun,
			imagery::capacity(self.quality).min(atlas.capacity()),
			|tile| atlas.contains(tile),
		);

		if atlas.levels != levels {
			atlas.levels = levels;
			self.camera.invalidate();
		}

		atlas.update(|tile| stream.wants(tile));

		if let Some(tile) = stream.take() {
			atlas.upload(&self.queue, tile, fade_in);
			self.camera.invalidate();
		}

		if atlas.flush(&self.queue) {
			self.camera.invalidate();
		}

		requests
	}

	pub(crate) fn context_photo(&self) -> Option<&crate::GroundCapture> {
		(self.place_style == crate::PlaceStyle::Plain
			&& self.camera.position().altitude < crate::ground::MAX_GROUND_ALTITUDE)
			.then(|| self.ground_photo())
			.flatten()
	}

	/// Supplies decoded 512 × 512 RGBA8 texels and the actual GIBS response metadata.
	/// Pass `None` for unavailable, failed or unusable downloads.
	pub fn finish_tile(&mut self, request: TileRequest, result: Option<(Observation, Vec<u8>)>) {
		if let Some((stream, _)) = self.imagery.as_mut() {
			stream.finish(
				request,
				result.map(|(observation, pixels)| {
					Decoded {
						observation,
						pixels,
					}
				}),
			);
			self.camera.invalidate();
		}
	}

	/// Returns the main imagery source at a geodetic point after the last request
	/// update. At filtered boundaries neighbouring texels may also contribute.
	#[must_use]
	pub fn imagery_at(&self, position: Position) -> ImagerySource {
		let sun_cosine =
			crate::earth::direction(position.latitude, position.longitude).dot(self.sun);
		let night = sun_cosine <= 0.0 && self.context_photo().is_none();
		let fallback = if night {
			ImagerySource::NightComposite
		} else {
			ImagerySource::BlueMarble
		};
		let Some((_, atlas)) = &self.imagery else {
			return fallback;
		};
		let ViewLevels {
			base,
			day,
			night: night_level,
		} = atlas.levels;
		let levels = if night {
			[night_level; 4]
		} else {
			[day, base, 2, 0]
		};

		for level in levels {
			if night && level == 0 {
				break;
			}

			if let Some((address, uv)) = TileAddress::locate(level, position)
				&& let Some((observation, previous_day)) = atlas
					.coverage(address, night)
					.and_then(|c| c.observation(uv))
			{
				let observation = observation.clone();
				return if night {
					ImagerySource::BlackMarble { observation, level }
				} else {
					ImagerySource::Daily {
						observation,
						level,
						previous_day,
					}
				};
			}
		}

		fallback
	}

	/// Returns whether the host should draw another frame.
	pub fn needs_frame(&self) -> bool {
		self.camera.needs_frame()
			|| self.has_pending_imagery_uploads()
			|| self
				.places
				.as_ref()
				.is_some_and(|places| places.fading() && Place::opacity(&self.camera) > 0.0)
			|| self
				.imagery
				.as_ref()
				.is_some_and(|(_, atlas)| atlas.fading())
	}

	/// Reports whether completed downloads still need to be queued for upload.
	pub fn has_pending_imagery_uploads(&self) -> bool {
		self.imagery
			.as_ref()
			.is_some_and(|(stream, _)| stream.has_uploads())
	}

	/// Draws a complete frame into the supplied view.
	pub fn draw(&mut self, target: &wgpu::TextureView) -> wgpu::SubmissionIndex {
		if self.ground.is_some() || self.bundled_metres.is_some() {
			self.update_ground_zoom_limit();
		}
		let camera_frame = self.camera.frame();
		let stars = self.stars.as_ref().filter(|stars| {
			stars.prepare(
				&self.queue,
				&camera_frame,
				self.camera.viewport(),
				self.sun,
				self.sky_rotation,
				self.format.is_srgb(),
			)
		});
		let uniform = self.earth_uniform(camera_frame);
		self.queue
			.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&uniform));
		self.overlays
			.prepare(&self.device, &self.queue, camera_frame);
		let mut encoder = self
			.device
			.create_command_encoder(&wgpu::CommandEncoderDescriptor {
				label: Some("globe"),
			});
		let places = self.places.as_mut().and_then(|place| {
			if Place::opacity(&self.camera) <= 0.0 {
				place.evict();
				return None;
			}
			place.has_geometry().then_some(place)
		});
		if places.is_none() {
			self.place_renderer = None;
		}
		let covered = places
			.as_ref()
			.is_some_and(|place| place.covers_view(&self.camera));

		if !covered {
			let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
				label: Some("globe"),
				color_attachments: &[Some(wgpu::RenderPassColorAttachment {
					view: target,
					depth_slice: None,
					resolve_target: None,
					ops: wgpu::Operations {
						load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
						store: wgpu::StoreOp::Store,
					},
				})],
				..Default::default()
			});
			pass.set_pipeline(&self.pipeline);
			pass.set_bind_group(0, &self.bindings, &[]);
			pass.draw(0..3, 0..1);
			if let Some(stars) = stars {
				stars.draw(&mut pass);
			}

			if places.is_none() {
				self.overlays.draw(&mut pass);
			}
		}

		if let Some(places) = places {
			let renderer = self.place_renderer.get_or_insert_with(|| {
				PlaceRenderer::new(
					&self.device,
					self.format,
					&self.pipeline.get_bind_group_layout(0),
				)
			});
			renderer.prepare(&self.device, places, &self.camera, self.quality);
			renderer.draw(
				&self.queue,
				&mut encoder,
				&self.bindings,
				target,
				places,
				&self.camera,
				self.sun,
				covered,
			);
			self.overlays.draw_over(&mut encoder, target);
		}

		let submitted = self.queue.submit([encoder.finish()]);
		self.camera.mark_drawn();
		submitted
	}

	fn earth_uniform(&self, camera_frame: Frame) -> Uniform {
		let Frame {
			eye,
			right,
			up,
			forward,
			tangent,
			offset,
			..
		} = camera_frame;
		let forward = forward - offset.x * tangent.x * right - offset.y * tangent.y * up;
		let imagery = self.imagery.as_ref().map_or([0.0; 4], |(_, atlas)| {
			let ViewLevels { base, day, night } = atlas.levels;
			[f32::from(base), f32::from(day), f32::from(night), 1.0]
		});
		Uniform {
			eye: eye.extend(eye.length_squared() - 1.0).as_vec4().to_array(),
			sun: self
				.sun
				.extend(f64::from(self.format.is_srgb()))
				.as_vec4()
				.to_array(),
			forward: forward
				.extend(1.0 + HEIGHT / EQUATORIAL_RADIUS)
				.as_vec4()
				.to_array(),
			right: (right * tangent.x).extend(SCALE.z).as_vec4().to_array(),
			up: (up * tangent.y)
				.extend(if self.quality == Quality::High {
					14.0
				} else {
					4.0
				})
				.as_vec4()
				.to_array(),
			imagery,
			photo: self
				.ground
				.as_ref()
				.filter(|_| self.place_style != crate::PlaceStyle::Sketch)
				.map_or([[0.0; 4], [0.0; 4], [0.0, -1.0, 0.0, 0.0]], |ground| {
					ground.uniform(
						self.camera.position().altitude,
						self.ground_lighting,
						self.paper_ground,
					)
				}),
		}
	}
}

fn pipeline(device: &wgpu::Device, format: wgpu::TextureFormat) -> wgpu::RenderPipeline {
	let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
		label: Some("Earth and atmosphere"),
		source: wgpu::ShaderSource::Wgsl(include_str!("earth.wgsl").into()),
	});
	let group = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
		label: Some("Earth frame and images"),
		entries: &std::array::from_fn::<_, 11, _>(|binding| {
			wgpu::BindGroupLayoutEntry {
				binding: binding as u32,
				visibility: wgpu::ShaderStages::FRAGMENT,
				ty: match binding {
					0 => {
						wgpu::BindingType::Buffer {
							ty: wgpu::BufferBindingType::Uniform,
							has_dynamic_offset: false,
							min_binding_size: wgpu::BufferSize::new(size_of::<Uniform>() as u64),
						}
					}
					1 | 5 => wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
					_ => {
						wgpu::BindingType::Texture {
							sample_type: wgpu::TextureSampleType::Float { filterable: true },
							view_dimension: wgpu::TextureViewDimension::D2,
							multisampled: false,
						}
					}
				},
				count: None,
			}
		}),
	});
	let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
		label: Some("Earth pipeline layout"),
		bind_group_layouts: &[Some(&group)],
		immediate_size: 0,
	});
	device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
		label: Some("Earth and atmosphere"),
		layout: Some(&layout),
		vertex: wgpu::VertexState {
			module: &shader,
			entry_point: Some("vertex"),
			compilation_options: wgpu::PipelineCompilationOptions::default(),
			buffers: &[],
		},
		primitive: wgpu::PrimitiveState::default(),
		depth_stencil: None,
		multisample: wgpu::MultisampleState::default(),
		fragment: Some(wgpu::FragmentState {
			module: &shader,
			entry_point: Some("fragment"),
			compilation_options: wgpu::PipelineCompilationOptions::default(),
			targets: &[Some(format.into())],
		}),
		multiview_mask: None,
		cache: None,
	})
}

fn bind_group(
	device: &wgpu::Device,
	pipeline: &wgpu::RenderPipeline,
	uniform: &wgpu::Buffer,
	samplers: [&wgpu::Sampler; 2],
	textures: &TextureSet,
	columns: &wgpu::TextureView,
	tile_views: [&wgpu::TextureView; 4],
) -> wgpu::BindGroup {
	use wgpu::BindingResource::Sampler;
	use wgpu::BindingResource::TextureView;

	device.create_bind_group(&wgpu::BindGroupDescriptor {
		label: Some("globe images and frame"),
		layout: &pipeline.get_bind_group_layout(0),
		entries: &[
			wgpu::BindGroupEntry {
				binding: 0,
				resource: uniform.as_entire_binding(),
			},
			wgpu::BindGroupEntry {
				binding: 1,
				resource: Sampler(samplers[0]),
			},
			wgpu::BindGroupEntry {
				binding: 2,
				resource: TextureView(&textures.day),
			},
			wgpu::BindGroupEntry {
				binding: 3,
				resource: TextureView(&textures.night),
			},
			wgpu::BindGroupEntry {
				binding: 4,
				resource: TextureView(&textures.surface),
			},
			wgpu::BindGroupEntry {
				binding: 5,
				resource: Sampler(samplers[1]),
			},
			wgpu::BindGroupEntry {
				binding: 6,
				resource: TextureView(columns),
			},
			wgpu::BindGroupEntry {
				binding: 7,
				resource: TextureView(tile_views[0]),
			},
			wgpu::BindGroupEntry {
				binding: 8,
				resource: TextureView(tile_views[1]),
			},
			wgpu::BindGroupEntry {
				binding: 9,
				resource: TextureView(tile_views[2]),
			},
			wgpu::BindGroupEntry {
				binding: 10,
				resource: TextureView(tile_views[3]),
			},
		],
	})
}

pub(crate) fn image_texture(
	device: &wgpu::Device,
	width: u32,
	height: u32,
	srgb: bool,
) -> wgpu::Texture {
	device.create_texture(&wgpu::TextureDescriptor {
		label: Some("globe image"),
		size: wgpu::Extent3d {
			width,
			height,
			depth_or_array_layers: 1,
		},
		mip_level_count: 1,
		sample_count: 1,
		dimension: wgpu::TextureDimension::D2,
		format: if srgb {
			wgpu::TextureFormat::Rgba8UnormSrgb
		} else {
			wgpu::TextureFormat::Rgba8Unorm
		},
		usage: wgpu::TextureUsages::COPY_DST
			| wgpu::TextureUsages::TEXTURE_BINDING
			| wgpu::TextureUsages::RENDER_ATTACHMENT,
		view_formats: &[],
	})
}

pub(crate) fn upload_rgba(
	device: &wgpu::Device,
	queue: &wgpu::Queue,
	width: u32,
	height: u32,
	srgb: bool,
	data: &[u8],
) -> wgpu::TextureView {
	let texture = image_texture(device, width, height, srgb);
	queue.write_texture(
		texture.as_image_copy(),
		data,
		wgpu::TexelCopyBufferLayout {
			offset: 0,
			bytes_per_row: Some(width * 4),
			rows_per_image: Some(height),
		},
		texture.size(),
	);
	texture.create_view(&wgpu::TextureViewDescriptor::default())
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "render_imagery_test.rs"]
mod imagery_test;
