//! Catalogue photometry and the J2000-to-Earth-fixed sky rotation.

use bytemuck::Pod;
use bytemuck::Zeroable;
use glam::DQuat;
use glam::DVec2;
use glam::DVec3;

use crate::camera::Frame;
use crate::earth::SCALE;

#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct Star {
	direction: [f32; 3],
	light: [f32; 3],
}

#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct Sky {
	eye: [f32; 4],
	forward: [f32; 4],
	right: [f32; 4],
	up: [f32; 4],
	rotation: [f32; 4],
	pixel: [f32; 4],
	offset: [f32; 4],
}

pub(crate) struct Stars {
	pipeline: wgpu::RenderPipeline,
	bindings: wgpu::BindGroup,
	uniform: wgpu::Buffer,
	instances: wgpu::Buffer,
	count: u32,
}

impl Stars {
	pub(crate) fn new(
		device: &wgpu::Device,
		format: wgpu::TextureFormat,
		catalogue: &[u8],
	) -> Result<Self, &'static str> {
		use wgpu::util::DeviceExt;

		let (records, remainder) = catalogue.as_chunks::<6>();

		if records.is_empty() || !remainder.is_empty() || catalogue.len() > 60_000 {
			return Err("invalid bright star catalogue size");
		}

		let stars = records.iter().copied().map(decode).collect::<Vec<_>>();
		let instances = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
			label: Some("bright star directions and flux"),
			contents: bytemuck::cast_slice(&stars),
			usage: wgpu::BufferUsages::VERTEX,
		});
		let uniform = device.create_buffer(&wgpu::BufferDescriptor {
			label: Some("celestial frame"),
			size: size_of::<Sky>() as u64,
			usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
			mapped_at_creation: false,
		});
		let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
			label: Some("bright stars"),
			source: wgpu::ShaderSource::Wgsl(include_str!("stars.wgsl").into()),
		});
		let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
			label: Some("bright stars"),
			layout: None,
			vertex: wgpu::VertexState {
				module: &shader,
				entry_point: Some("vertex"),
				compilation_options: wgpu::PipelineCompilationOptions::default(),
				buffers: &[Some(wgpu::VertexBufferLayout {
					array_stride: size_of::<Star>() as u64,
					step_mode: wgpu::VertexStepMode::Instance,
					attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3],
				})],
			},
			primitive: wgpu::PrimitiveState::default(),
			depth_stencil: None,
			multisample: wgpu::MultisampleState::default(),
			fragment: Some(wgpu::FragmentState {
				module: &shader,
				entry_point: Some("fragment"),
				compilation_options: wgpu::PipelineCompilationOptions::default(),
				targets: &[Some(wgpu::ColorTargetState {
					format,
					blend: Some(wgpu::BlendState {
						color: wgpu::BlendComponent {
							src_factor: wgpu::BlendFactor::One,
							dst_factor: wgpu::BlendFactor::One,
							operation: wgpu::BlendOperation::Add,
						},
						alpha: wgpu::BlendComponent::REPLACE,
					}),
					write_mask: wgpu::ColorWrites::COLOR,
				})],
			}),
			multiview_mask: None,
			cache: None,
		});
		let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
			label: Some("celestial frame"),
			layout: &pipeline.get_bind_group_layout(0),
			entries: &[wgpu::BindGroupEntry {
				binding: 0,
				resource: uniform.as_entire_binding(),
			}],
		});

		Ok(Self {
			pipeline,
			bindings,
			uniform,
			instances,
			count: stars.len() as u32,
		})
	}

	pub(crate) fn prepare(
		&self,
		queue: &wgpu::Queue,
		frame: &Frame,
		viewport: DVec2,
		sun: DVec3,
		rotation: DQuat,
		srgb: bool,
	) -> bool {
		let nadir = -frame.eye.normalize();
		let earth_radius = frame.eye.length().recip().asin();
		let view_radius = frame.tangent.length().atan();
		let earth_in_frame = 1.0
			- smoothstep(
				earth_radius,
				earth_radius + view_radius,
				frame.forward.angle_between(nadir),
			);
		let scaled_sun = (sun / SCALE).normalize();
		let sun_blocked =
			frame.eye.dot(scaled_sun) < 0.0 && frame.eye.cross(scaled_sun).length_squared() < 1.0;
		let sun_in_frame = f64::from(!sun_blocked)
			* (1.0
				- smoothstep(
					view_radius,
					view_radius + 0.035,
					(frame.forward * SCALE).angle_between(sun),
				));
		let daylight = earth_in_frame * smoothstep(-0.38, 0.18, -nadir.dot(sun));
		let exposure = (1.0 - daylight) * (1.0 - sun_in_frame);

		if exposure <= 0.004 {
			return false;
		}

		let sky = Sky {
			eye: frame.eye.extend(SCALE.z).as_vec4().to_array(),
			forward: frame.forward.extend(exposure).as_vec4().to_array(),
			right: (frame.right * frame.tangent.x)
				.extend(0.0)
				.as_vec4()
				.to_array(),
			up: (frame.up * frame.tangent.y)
				.extend(0.0)
				.as_vec4()
				.to_array(),
			rotation: rotation.as_quat().to_array(),
			pixel: (2.0 / viewport)
				.extend(f64::from(srgb))
				.extend(0.0)
				.as_vec4()
				.to_array(),
			offset: frame.offset.extend(0.0).extend(0.0).as_vec4().to_array(),
		};
		queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&sky));
		true
	}

	pub(crate) fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
		pass.set_pipeline(&self.pipeline);
		pass.set_bind_group(0, &self.bindings, &[]);
		pass.set_vertex_buffer(0, self.instances.slice(..));
		pass.draw(0..6, 0..self.count);
	}
}

fn decode([ra_lo, ra_hi, dec_lo, dec_hi, magnitude, colour]: [u8; 6]) -> Star {
	let ra = f64::from(u16::from_le_bytes([ra_lo, ra_hi])) * (360.0 / 65535.0);
	let dec = f64::from(u16::from_le_bytes([dec_lo, dec_hi])) * (180.0 / 65535.0) - 90.0;
	let magnitude = f32::from(magnitude) * (10.0 / 255.0) - 2.0;
	let bv = f32::from(colour) * (3.0 / 255.0) - 0.5;
	let tint = (bv / 1.6).clamp(-0.25, 1.0);
	let flux = 0.78 * 10.0_f32.powf(-0.4 * (magnitude + 1.46));

	Star {
		direction: crate::earth::direction(dec, ra).as_vec3().to_array(),
		light: [
			flux * (0.91 + 0.09 * tint),
			flux * (1.0 - 0.18 * tint),
			flux * (1.0 - 0.45 * tint),
		],
	}
}

pub(crate) fn earth_rotation(unix_seconds: f64) -> DQuat {
	let days = unix_seconds / 86_400.0 - 10_957.5;
	let t = days / 36_525.0;
	let gmst =
		(280.460_618_37 + 360.985_647_366_29 * days + t * t * (0.000_387_933 - t / 38_710_000.0))
			.rem_euclid(360.0)
			.to_radians();
	// IAU 1976 precession from J2000 to mean equator and equinox of date.
	let radians = |arcseconds: f64| (arcseconds / 3600.0).to_radians();
	let zeta = radians(t * (2306.2181 + t * (0.30188 + t * 0.017_998)));
	let z = radians(t * (2306.2181 + t * (1.09468 + t * 0.018_203)));
	let theta = radians(t * (2004.3109 - t * (0.42665 + t * 0.041_833)));

	DQuat::from_rotation_z(z - gmst) * DQuat::from_rotation_y(-theta) * DQuat::from_rotation_z(zeta)
}

fn smoothstep(min: f64, max: f64, value: f64) -> f64 {
	let t = ((value - min) / (max - min)).clamp(0.0, 1.0);
	t * t * (3.0 - 2.0 * t)
}
