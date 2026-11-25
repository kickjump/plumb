//! Hardware depth testing and directional shadows for the retained place mesh.

use bytemuck::Pod;
use bytemuck::Zeroable;
use glam::DMat4;
use glam::DVec3;
use glam::DVec4;
use wgpu::util::DeviceExt;

use crate::Camera;
use crate::Position;
use crate::Quality;
use crate::camera::Frame;
use crate::earth::EQUATORIAL_RADIUS;
use crate::earth::SCALE;
use crate::earth::direction;
use crate::place::COMPARISON_RECTS;
use crate::place::Place;
use crate::place::PlaceStyle;
use crate::place_mesh::Mesh;
use crate::place_mesh::Vertex;

const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const SHADOW_DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth16Unorm;

const SHADOW_EDGE: u32 = 2048;
const _: () = assert!(COMPARISON_RECTS == 864); // Mirrors the downlevel WGSL uniform array.
const ATTRIBUTES: [wgpu::VertexAttribute; 5] = wgpu::vertex_attr_array![0 => Float32x4, 1 => Uint32x4, 2 => Uint32, 3 => Float32, 4 => Snorm8x4];

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Uniform {
	origin: [f32; 4],
	clip: [[f32; 4]; 4],
	shadow_clip: [[f32; 4]; 4],
	local_eye: [f32; 4],
	parameters: [f32; 4],
	times: [[u32; 2]; 4],
	survey_limits: [u32; 4],
}

pub(crate) struct PlaceRenderer {
	main_pipeline: wgpu::RenderPipeline,
	shadow_pipeline: wgpu::RenderPipeline,
	uniform: wgpu::Buffer,
	surveys: wgpu::Buffer,
	depth: Option<(u32, u32, wgpu::TextureView)>,
	shadow: wgpu::TextureView,
	main_group: wgpu::BindGroup,
	shadow_group: wgpu::BindGroup,
	mesh: Option<BuiltMesh>,
	shadow_stamp: Option<ShadowStamp>,
}

struct BuiltMesh {
	anchor: Position,
	quality: Quality,
	vertices: wgpu::Buffer,
	indices: wgpu::Buffer,
	count: u32,
	ground_end: u32,
}

#[derive(Clone, Copy, PartialEq)]
struct ShadowStamp {
	matrix: DMat4,
	time: [u32; 2],
}

impl PlaceRenderer {
	pub(crate) fn new(
		device: &wgpu::Device,
		format: wgpu::TextureFormat,
		earth: &wgpu::BindGroupLayout,
	) -> Self {
		let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
			label: Some("near terrain and buildings"),
			source: wgpu::ShaderSource::Wgsl(
				concat!(include_str!("earth.wgsl"), "\n", include_str!("place.wgsl")).into(),
			),
		});
		let uniform = device.create_buffer(&wgpu::BufferDescriptor {
			label: Some("place frame"),
			size: size_of::<Uniform>() as u64,
			usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
			mapped_at_creation: false,
		});
		let surveys = device.create_buffer(&wgpu::BufferDescriptor {
			label: Some("comparison survey rectangles"),
			size: (COMPARISON_RECTS * size_of::<[f32; 4]>()) as u64,
			usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
			mapped_at_creation: false,
		});
		let shadow = depth(device, SHADOW_EDGE, SHADOW_EDGE, SHADOW_DEPTH, true);
		let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
			label: Some("shadow comparison"),
			min_filter: wgpu::FilterMode::Linear,
			mag_filter: wgpu::FilterMode::Linear,
			compare: Some(wgpu::CompareFunction::LessEqual),
			..Default::default()
		});

		let main_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
			label: Some("place shading bindings"),
			entries: &[
				uniform_binding(0, wgpu::ShaderStages::VERTEX_FRAGMENT),
				wgpu::BindGroupLayoutEntry {
					binding: 1,
					visibility: wgpu::ShaderStages::FRAGMENT,
					ty: wgpu::BindingType::Texture {
						sample_type: wgpu::TextureSampleType::Depth,
						view_dimension: wgpu::TextureViewDimension::D2,
						multisampled: false,
					},
					count: None,
				},
				wgpu::BindGroupLayoutEntry {
					binding: 2,
					visibility: wgpu::ShaderStages::FRAGMENT,
					ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
					count: None,
				},
				uniform_binding(3, wgpu::ShaderStages::FRAGMENT),
			],
		});
		let shadow_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
			label: Some("place shadow bindings"),
			entries: &[uniform_binding(0, wgpu::ShaderStages::VERTEX_FRAGMENT)],
		});
		let groups = |label, entries: &[wgpu::BindGroupEntry<'_>], layout| {
			device.create_bind_group(&wgpu::BindGroupDescriptor {
				label: Some(label),
				layout,
				entries,
			})
		};
		let frame_entry = wgpu::BindGroupEntry {
			binding: 0,
			resource: uniform.as_entire_binding(),
		};
		let main_group = groups(
			"place shading",
			&[
				frame_entry.clone(),
				wgpu::BindGroupEntry {
					binding: 1,
					resource: wgpu::BindingResource::TextureView(&shadow),
				},
				wgpu::BindGroupEntry {
					binding: 2,
					resource: wgpu::BindingResource::Sampler(&sampler),
				},
				wgpu::BindGroupEntry {
					binding: 3,
					resource: surveys.as_entire_binding(),
				},
			],
			&main_layout,
		);
		let shadow_group = groups("place shadows", &[frame_entry], &shadow_layout);

		Self {
			main_pipeline: pipeline(
				device,
				&shader,
				&[Some(earth), Some(&main_layout)],
				Some(format),
			),
			shadow_pipeline: pipeline(device, &shader, &[None, Some(&shadow_layout)], None),
			uniform,
			surveys,
			depth: None,
			shadow,
			main_group,
			shadow_group,
			mesh: None,
			shadow_stamp: None,
		}
	}

	pub(crate) fn prepare(
		&mut self,
		device: &wgpu::Device,
		place: &mut Place,
		camera: &Camera,
		quality: Quality,
	) {
		let focus = Place::focus(camera);
		let rebase = |old: Position| old.to_ecef().distance(focus.to_ecef()) > 16_000.0;
		if place.dirty
			|| self
				.mesh
				.as_ref()
				.is_none_or(|mesh| mesh.quality != quality || rebase(mesh.anchor))
		{
			let anchor = self.mesh.as_ref().map_or(focus, |mesh| {
				if rebase(mesh.anchor) {
					focus
				} else {
					mesh.anchor
				}
			});
			self.mesh = None;
			let mesh = place.mesh(anchor, quality == Quality::Low);
			self.mesh =
				(!mesh.indices.is_empty()).then(|| BuiltMesh::new(device, &mesh, anchor, quality));
			self.shadow_stamp = None;
			place.dirty = false;
		}
		let (w, h) = (camera.viewport().x as u32, camera.viewport().y as u32);
		if self
			.depth
			.as_ref()
			.is_none_or(|(width, height, _)| *width != w || *height != h)
		{
			self.depth = Some((w, h, depth(device, w, h, DEPTH, false)));
		}
	}

	fn upload_survey_bounds(&self, queue: &wgpu::Queue, place: &Place) -> [u32; 4] {
		let mut bounds = [[0.0; 4]; COMPARISON_RECTS];
		let [current, reference] = place.comparison_rects(&mut bounds);
		if reference > 0 {
			queue.write_buffer(
				&self.surveys,
				0,
				bytemuck::cast_slice(&bounds[..reference as usize]),
			);
		}
		[current, reference, 0, 0]
	}

	#[expect(
		clippy::too_many_arguments,
		reason = "render resources and inputs belong to the host globe"
	)]
	pub(crate) fn draw(
		&mut self,
		queue: &wgpu::Queue,
		encoder: &mut wgpu::CommandEncoder,
		earth: &wgpu::BindGroup,
		target: &wgpu::TextureView,
		place: &Place,
		camera: &Camera,
		sun: DVec3,
		clear: bool,
	) {
		let (Some(mesh), Some((_, _, depth))) = (&self.mesh, &self.depth) else {
			return;
		};
		let focus = Place::focus(camera);
		let anchor = mesh.anchor.to_ecef();
		let frame = camera.frame();
		let local_eye = frame.eye * SCALE * EQUATORIAL_RADIUS - anchor;
		let clip = camera_clip(frame, local_eye);
		let high = mesh.quality == Quality::High;
		let shadow_enabled = direction(focus.latitude, focus.longitude).dot(sun) > 0.0;
		let shadow_clip = shadow_clip(mesh.anchor, focus, camera.position().altitude, sun);
		let shadow_inverse_range = shadow_clip.row(2).truncate().length();
		let shadow_texel = 2.0 / (shadow_clip.row(0).truncate().length() * f64::from(SHADOW_EDGE));
		let (times, fade) = place.times();
		let survey_limits = if times[3][0] != 0 {
			self.upload_survey_bounds(queue, place)
		} else {
			[0; 4]
		};
		let uniform = Uniform {
			origin: anchor.extend(shadow_texel).as_vec4().to_array(),
			clip: clip.as_mat4().to_cols_array_2d(),
			shadow_clip: shadow_clip.as_mat4().to_cols_array_2d(),
			local_eye: local_eye.extend(shadow_inverse_range).as_vec4().to_array(),
			parameters: [
				Place::opacity(camera),
				fade,
				f32::from(place.style == PlaceStyle::Sketch),
				if shadow_enabled {
					if high { 2.0 } else { 1.0 }
				} else {
					0.0
				},
			],
			times,
			survey_limits,
		};
		queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&uniform));

		let stamp = ShadowStamp {
			matrix: shadow_clip,
			time: times[usize::from(fade < 0.5)],
		};
		if shadow_enabled && self.shadow_stamp != Some(stamp) {
			let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
				label: Some("place sunlight occlusion"),
				depth_stencil_attachment: Some(depth_attachment(
					&self.shadow,
					wgpu::StoreOp::Store,
					1.0,
				)),
				..Default::default()
			});
			pass.set_pipeline(&self.shadow_pipeline);
			pass.set_bind_group(1, &self.shadow_group, &[]);
			mesh.draw(&mut pass);
			self.shadow_stamp = Some(stamp);
		}

		let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
			label: Some("place terrain and streets"),
			color_attachments: &[Some(wgpu::RenderPassColorAttachment {
				view: target,
				depth_slice: None,
				resolve_target: None,
				ops: wgpu::Operations {
					load: if clear {
						wgpu::LoadOp::Clear(wgpu::Color::BLACK)
					} else {
						wgpu::LoadOp::Load
					},
					store: wgpu::StoreOp::Store,
				},
			})],
			depth_stencil_attachment: Some(depth_attachment(depth, wgpu::StoreOp::Discard, 0.0)),
			..Default::default()
		});
		pass.set_pipeline(&self.main_pipeline);
		pass.set_bind_group(0, earth, &[]);
		pass.set_bind_group(1, &self.main_group, &[]);
		if uniform.parameters[0] >= 1.0 && fade >= 1.0 && times[3][0] == 0 {
			mesh.bind(&mut pass);
			pass.draw_indexed(mesh.ground_end..mesh.count, 0, 0..1);
			pass.draw_indexed(0..mesh.ground_end, 0, 0..1);
		} else {
			mesh.draw(&mut pass);
		}
	}
}

impl BuiltMesh {
	fn new(device: &wgpu::Device, mesh: &Mesh, anchor: Position, quality: Quality) -> Self {
		Self {
			anchor,
			quality,
			vertices: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
				label: Some("place positions"),
				contents: bytemuck::cast_slice(&mesh.vertices),
				usage: wgpu::BufferUsages::VERTEX,
			}),
			indices: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
				label: Some("place triangles"),
				contents: bytemuck::cast_slice(&mesh.indices),
				usage: wgpu::BufferUsages::INDEX,
			}),
			count: mesh.indices.len() as u32,
			ground_end: mesh.ground_end,
		}
	}

	fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
		self.bind(pass);
		pass.draw_indexed(0..self.count, 0, 0..1);
	}

	fn bind(&self, pass: &mut wgpu::RenderPass<'_>) {
		pass.set_vertex_buffer(0, self.vertices.slice(..));
		pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint32);
	}
}

fn uniform_binding(binding: u32, visibility: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
	wgpu::BindGroupLayoutEntry {
		binding,
		visibility,
		ty: wgpu::BindingType::Buffer {
			ty: wgpu::BufferBindingType::Uniform,
			has_dynamic_offset: false,
			min_binding_size: None,
		},
		count: None,
	}
}

fn pipeline(
	device: &wgpu::Device,
	shader: &wgpu::ShaderModule,
	groups: &[Option<&wgpu::BindGroupLayout>],
	format: Option<wgpu::TextureFormat>,
) -> wgpu::RenderPipeline {
	let shadow = format.is_none();
	let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
		label: Some("place pipeline layout"),
		bind_group_layouts: groups,
		immediate_size: 0,
	});
	let vertex = if shadow {
		"shadow_vertex"
	} else {
		"place_vertex"
	};
	let fragment = if shadow {
		"shadow_fragment"
	} else {
		"place_fragment"
	};
	let target = format.map(|format| {
		wgpu::ColorTargetState {
			format,
			blend: Some(wgpu::BlendState::ALPHA_BLENDING),
			write_mask: wgpu::ColorWrites::ALL,
		}
	});
	let targets = [target];
	device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
		label: Some(vertex),
		layout: Some(&layout),
		vertex: wgpu::VertexState {
			module: shader,
			entry_point: Some(vertex),
			compilation_options: wgpu::PipelineCompilationOptions::default(),
			buffers: &[Some(wgpu::VertexBufferLayout {
				array_stride: size_of::<Vertex>() as u64,
				step_mode: wgpu::VertexStepMode::Vertex,
				attributes: &ATTRIBUTES,
			})],
		},
		primitive: wgpu::PrimitiveState::default(),
		depth_stencil: Some(wgpu::DepthStencilState {
			format: if shadow { SHADOW_DEPTH } else { DEPTH },
			depth_write_enabled: Some(true),
			depth_compare: Some(if shadow {
				wgpu::CompareFunction::Less
			} else {
				wgpu::CompareFunction::Greater
			}),
			stencil: wgpu::StencilState::default(),
			bias: if shadow {
				wgpu::DepthBiasState {
					constant: 1,
					slope_scale: 1.2,
					clamp: 0.0,
				}
			} else {
				wgpu::DepthBiasState::default()
			},
		}),
		multisample: wgpu::MultisampleState::default(),
		fragment: Some(wgpu::FragmentState {
			module: shader,
			entry_point: Some(fragment),
			compilation_options: wgpu::PipelineCompilationOptions::default(),
			targets: if shadow { &[] } else { &targets },
		}),
		multiview_mask: None,
		cache: None,
	})
}

fn depth(
	device: &wgpu::Device,
	width: u32,
	height: u32,
	format: wgpu::TextureFormat,
	sampled: bool,
) -> wgpu::TextureView {
	let usage = wgpu::TextureUsages::RENDER_ATTACHMENT;
	let texture = device.create_texture(&wgpu::TextureDescriptor {
		label: Some("place depth"),
		size: wgpu::Extent3d {
			width,
			height,
			depth_or_array_layers: 1,
		},
		mip_level_count: 1,
		sample_count: 1,
		dimension: wgpu::TextureDimension::D2,
		format,
		usage: if sampled {
			usage | wgpu::TextureUsages::TEXTURE_BINDING
		} else {
			usage
		},
		view_formats: &[],
	});
	texture.create_view(&wgpu::TextureViewDescriptor::default())
}

fn depth_attachment(
	view: &wgpu::TextureView,
	store: wgpu::StoreOp,
	clear: f32,
) -> wgpu::RenderPassDepthStencilAttachment<'_> {
	wgpu::RenderPassDepthStencilAttachment {
		view,
		depth_ops: Some(wgpu::Operations {
			load: wgpu::LoadOp::Clear(clear),
			store,
		}),
		stencil_ops: None,
	}
}

fn camera_clip(frame: Frame, eye: DVec3) -> DMat4 {
	const NEAR: f64 = 0.15;
	let forward = frame.forward / SCALE;
	let right = frame.right / frame.tangent.x / SCALE + forward * frame.offset.x;
	let up = frame.up / frame.tangent.y / SCALE + forward * frame.offset.y;
	let offset = |dir: DVec3| dir.extend(-dir.dot(eye));
	let w = offset(forward);

	// Infinite far plane. All subtraction from Earth-sized coordinates takes
	// place in f64 before these rows are narrowed and sent to the GPU.
	DMat4::from_cols(offset(right), offset(up), DVec4::W * NEAR, w).transpose()
}

fn shadow_clip(anchor: Position, focus: Position, altitude: f64, sun: DVec3) -> DMat4 {
	let up = direction(anchor.latitude, anchor.longitude);
	let right = up
		.cross(sun)
		.try_normalize()
		.unwrap_or_else(|| DVec3::Z.cross(up).normalize());
	let upper = sun.cross(right);
	let radius = (altitude * 1.3 + 900.0).clamp(900.0, 13_000.0);
	let depth_range = (2.0 * radius + 8000.0).max(24_000.0);
	let texel = 2.0 * radius / f64::from(SHADOW_EDGE);
	let center = focus.to_ecef() - anchor.to_ecef();
	let snapped = |dir: DVec3| ((dir.dot(center) / texel).round() * texel) / radius;

	DMat4::from_cols(
		(right / radius).extend(-snapped(right)),
		(upper / radius).extend(-snapped(upper)),
		(-sun / depth_range).extend(0.5 + sun.dot(center) / depth_range),
		DVec4::W,
	)
	.transpose()
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn shadow_projection_agrees_with_solar_bearing_and_length() {
		let position = Position::new(51.92, 4.48, 0.0);
		let sun = crate::sun_direction(1_795_507_200.0);
		let up = direction(position.latitude, position.longitude);
		let east = DVec3::Z.cross(up).normalize();
		let north = up.cross(east);
		let height = 24.0;
		let top = up * height;
		let shadow = top - sun * height / sun.dot(up);
		let elevation = sun.dot(up).asin();
		let bearing = (-sun.dot(east)).atan2(-sun.dot(north));
		let projected_bearing = shadow.dot(east).atan2(shadow.dot(north));
		assert!((shadow.length() - height / elevation.tan()).abs() < 1e-8);
		assert!((bearing - projected_bearing).abs() < 1e-8);
		let matrix = shadow_clip(position, position, 2000.0, sun);
		assert!(
			(matrix.transform_point3(top) - matrix.transform_point3(shadow))
				.truncate()
				.length()
				< 1e-12
		);
	}

	#[test]
	fn shadow_depth_includes_a_grazing_caster_at_the_edge_of_the_scene() {
		let focus = Position::new(0.0, 0.0, 0.0);
		let sun = DVec3::new(0.004, 1.0, 0.0).normalize();
		let caster = sun * 12_500.0;
		let old_depth = 0.5 - sun.dot(caster) / 24_000.0;
		assert!(old_depth < 0.0, "old projection clipped the caster");
		let clip = shadow_clip(focus, focus, 10_000.0, sun);
		let shadow = clip.transform_point3(DVec3::ZERO);
		let top = clip.transform_point3(caster);
		assert!((0.0..1.0).contains(&top.z));
		assert!((top.truncate() - shadow.truncate()).length() < 1e-12);
	}

	#[test]
	fn camera_depth_resolves_the_road_offset_at_long_range() {
		let camera = Camera::new(
			crate::Viewpoint::nadir(Position::new(0.0, 0.0, 32_000.0)),
			64,
			64,
		);
		let frame = camera.frame();
		let forward = frame.forward * SCALE;
		let matrix = camera_clip(frame, DVec3::ZERO).as_mat4();
		for distance in [5_000.0_f64, 32_000.0] {
			let road = matrix
				.project_point3((forward * (distance - 0.32)).as_vec3())
				.z;
			let soil = matrix.project_point3((forward * distance).as_vec3()).z;
			assert!(road > soil, "road lift vanished at {distance} m");
		}
	}
}
