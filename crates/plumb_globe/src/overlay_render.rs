use crate::camera::Frame;
use crate::overlay::Scene;
use crate::overlay_screen::Stroke;

pub(crate) struct OverlayRenderer {
	pub(crate) scene: Scene,
	pub(crate) pixel_scale: f64,
	pipeline: wgpu::RenderPipeline,
	uniform: wgpu::Buffer,
	bindings: wgpu::BindGroup,
	instances: wgpu::Buffer,
	strokes: Vec<Stroke>,
	view: [f32; 4],
	output_srgb: bool,
}

impl OverlayRenderer {
	pub(crate) fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
		let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
			label: Some("globe overlays"),
			source: wgpu::ShaderSource::Wgsl(include_str!("overlay.wgsl").into()),
		});
		let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
			label: Some("globe overlays"),
			layout: None,
			vertex: wgpu::VertexState {
				module: &shader,
				entry_point: Some("vertex"),
				compilation_options: wgpu::PipelineCompilationOptions::default(),
				buffers: &[Some(wgpu::VertexBufferLayout {
					array_stride: size_of::<Stroke>() as u64,
					step_mode: wgpu::VertexStepMode::Instance,
					attributes: &Stroke::ATTRIBUTES,
				})],
			},
			primitive: wgpu::PrimitiveState {
				topology: wgpu::PrimitiveTopology::TriangleStrip,
				..Default::default()
			},
			depth_stencil: None,
			multisample: wgpu::MultisampleState::default(),
			fragment: Some(wgpu::FragmentState {
				module: &shader,
				entry_point: Some("fragment"),
				compilation_options: wgpu::PipelineCompilationOptions::default(),
				targets: &[Some(wgpu::ColorTargetState {
					format,
					blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
					write_mask: wgpu::ColorWrites::ALL,
				})],
			}),
			multiview_mask: None,
			cache: None,
		});
		let uniform = device.create_buffer(&wgpu::BufferDescriptor {
			label: Some("globe overlay viewport"),
			size: 16,
			usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
			mapped_at_creation: false,
		});
		let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
			label: Some("globe overlay viewport"),
			layout: &pipeline.get_bind_group_layout(0),
			entries: &[wgpu::BindGroupEntry {
				binding: 0,
				resource: uniform.as_entire_binding(),
			}],
		});
		Self {
			scene: Scene::default(),
			pixel_scale: 1.0,
			pipeline,
			uniform,
			bindings,
			instances: instance_buffer(device, 256),
			strokes: Vec::new(),
			view: [0.0; 4],
			output_srgb: format.is_srgb(),
		}
	}

	pub(crate) fn prepare(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, frame: Frame) {
		self.scene.project(frame, self.pixel_scale);
		if self.scene.collect(&mut self.strokes) && !self.strokes.is_empty() {
			let bytes = bytemuck::cast_slice(&self.strokes);
			if bytes.len() as u64 > self.instances.size() {
				self.instances = instance_buffer(device, bytes.len().next_power_of_two() as u64);
			}
			queue.write_buffer(&self.instances, 0, bytes);
		}
		let view = [
			frame.viewport.x as f32,
			frame.viewport.y as f32,
			f32::from(self.output_srgb),
			0.0,
		];
		if !self.strokes.is_empty() && self.view.map(f32::to_bits) != view.map(f32::to_bits) {
			queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&view));
			self.view = view;
		}
	}

	pub(crate) fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
		if !self.strokes.is_empty() {
			pass.set_pipeline(&self.pipeline);
			pass.set_bind_group(0, &self.bindings, &[]);
			pass.set_vertex_buffer(0, self.instances.slice(..));
			pass.draw(0..4, 0..self.strokes.len() as u32);
		}
	}

	pub(crate) fn draw_over(&self, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView) {
		if self.strokes.is_empty() {
			return;
		}
		let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
			label: Some("overlays above place"),
			color_attachments: &[Some(wgpu::RenderPassColorAttachment {
				view: target,
				depth_slice: None,
				resolve_target: None,
				ops: wgpu::Operations {
					load: wgpu::LoadOp::Load,
					store: wgpu::StoreOp::Store,
				},
			})],
			..Default::default()
		});
		self.draw(&mut pass);
	}
}

fn instance_buffer(device: &wgpu::Device, size: u64) -> wgpu::Buffer {
	device.create_buffer(&wgpu::BufferDescriptor {
		label: Some("globe overlay strokes"),
		size,
		usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
		mapped_at_creation: false,
	})
}
