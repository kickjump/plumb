use std::error::Error;
use std::sync::mpsc;

pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

pub struct Gpu {
	pub device: wgpu::Device,
	pub queue: wgpu::Queue,
	pub info: wgpu::AdapterInfo,
}

impl Gpu {
	pub async fn request() -> Result<Option<Self>, wgpu::RequestDeviceError> {
		let instance =
			wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
		let Ok(adapter) = instance
			.request_adapter(&wgpu::RequestAdapterOptions::default())
			.await
		else {
			return Ok(None);
		};
		let info = adapter.get_info();
		let limits = wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits());
		let (device, queue) = adapter
			.request_device(&wgpu::DeviceDescriptor {
				required_limits: limits,
				..wgpu::DeviceDescriptor::default()
			})
			.await?;
		Ok(Some(Self {
			device,
			queue,
			info,
		}))
	}
}

pub struct Target {
	texture: wgpu::Texture,
	pub view: wgpu::TextureView,
}

impl Target {
	pub fn new(device: &wgpu::Device, width: u32, height: u32) -> Self {
		let texture = device.create_texture(&wgpu::TextureDescriptor {
			label: Some("native globe snapshot"),
			size: wgpu::Extent3d {
				width,
				height,
				depth_or_array_layers: 1,
			},
			mip_level_count: 1,
			sample_count: 1,
			dimension: wgpu::TextureDimension::D2,
			format: FORMAT,
			usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
			view_formats: &[],
		});
		let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
		Self { texture, view }
	}

	pub fn read(&self, gpu: &Gpu) -> Result<image::RgbaImage, Box<dyn Error>> {
		let size = self.texture.size();
		let row_bytes = size.width * 4;
		let alignment = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
		let padded = row_bytes.next_multiple_of(alignment);
		let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
			label: Some("globe readback"),
			size: u64::from(padded) * u64::from(size.height),
			usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
			mapped_at_creation: false,
		});
		let mut encoder = gpu
			.device
			.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
		encoder.copy_texture_to_buffer(
			self.texture.as_image_copy(),
			wgpu::TexelCopyBufferInfo {
				buffer: &buffer,
				layout: wgpu::TexelCopyBufferLayout {
					offset: 0,
					bytes_per_row: Some(padded),
					rows_per_image: Some(size.height),
				},
			},
			size,
		);
		gpu.queue.submit([encoder.finish()]);

		let slice = buffer.slice(..);
		let (sender, receiver) = mpsc::channel();
		slice.map_async(wgpu::MapMode::Read, move |result| {
			let _ = sender.send(result);
		});
		gpu.device.poll(wgpu::PollType::wait_indefinitely())?;
		receiver.recv()??;

		let mapped = slice.get_mapped_range()?;
		let bytes = mapped
			.chunks_exact(padded as usize)
			.flat_map(|row| row[..row_bytes as usize].iter().copied())
			.collect();
		image::RgbaImage::from_raw(size.width, size.height, bytes)
			.ok_or_else(|| "invalid GPU readback dimensions".into())
	}
}
