//! Bounded GPU storage for the current imagery and recently used tiles.

use crate::imagery::Completed;
use crate::imagery::Coverage;
use crate::imagery::EDGE;
use crate::imagery::HEIGHTS;
use crate::imagery::ROWS;
use crate::imagery::Tile;
use crate::imagery::TileAddress;
use crate::imagery::ViewLevels;
use crate::imagery::WIDTHS;

const COLUMNS: u32 = 8;
const SLOTS: usize = 64;
const PAGE_WIDTH: u32 = WIDTHS[8];
const NIGHT_OFFSET: u32 = 321;
const PAGE_HEIGHT: u32 = NIGHT_OFFSET + 161;

struct Resident {
	tile: Tile,
	coverage: Coverage,
	last_use: u64,
	opacity: u8,
}

pub(crate) struct Atlas {
	pixels: wgpu::Texture,
	page: wgpu::Texture,
	pub tiles_view: wgpu::TextureView,
	pub page_view: wgpu::TextureView,
	residents: Vec<Option<Resident>>,
	visible: Vec<bool>,
	frame: u64,
	pages_dirty: bool,
	pub levels: ViewLevels,
}

impl Atlas {
	pub fn new(device: &wgpu::Device, compact: bool) -> Self {
		let slots = if compact { 16 } else { SLOTS };
		let pixels = texture(
			device,
			COLUMNS * EDGE,
			(slots as u32 / COLUMNS) * EDGE,
			true,
		);
		let page = texture(device, PAGE_WIDTH, PAGE_HEIGHT, false);
		let tiles_view = pixels.create_view(&wgpu::TextureViewDescriptor::default());
		let page_view = page.create_view(&wgpu::TextureViewDescriptor::default());

		Self {
			pixels,
			page,
			tiles_view,
			page_view,
			residents: (0..slots).map(|_| None).collect(),
			visible: vec![false; slots],
			frame: 0,
			pages_dirty: false,
			levels: ViewLevels::default(),
		}
	}

	pub fn capacity(&self) -> usize {
		self.residents.len()
	}

	pub fn contains(&self, tile: Tile) -> bool {
		self.residents
			.iter()
			.flatten()
			.any(|slot| slot.tile == tile)
	}

	#[cfg(test)]
	pub fn resident_count(&self) -> usize {
		self.residents.iter().flatten().count()
	}

	pub fn update(&mut self, wanted: impl Fn(Tile) -> bool) {
		self.frame += 1;

		for (index, slot) in self.residents.iter_mut().enumerate() {
			let visible = slot.as_mut().is_some_and(|slot| {
				if wanted(slot.tile) {
					slot.last_use = self.frame;
					let opacity = slot.opacity.saturating_add(32);
					self.pages_dirty |= std::mem::replace(&mut slot.opacity, opacity) != opacity;
					true
				} else {
					false
				}
			});
			self.pages_dirty |= std::mem::replace(&mut self.visible[index], visible) != visible;
		}
	}

	pub fn upload(&mut self, queue: &wgpu::Queue, tile: Completed, fade_in: bool) {
		let Some(index) = self.victim() else { return };
		let [column, row] = slot_position(index);
		let origin = wgpu::Origin3d {
			x: column * EDGE,
			y: row * EDGE,
			z: 0,
		};
		write(queue, &self.pixels, origin, EDGE, EDGE, &tile.rgba);
		self.residents[index] = Some(Resident {
			tile: tile.tile,
			coverage: tile.coverage,
			last_use: self.frame,
			opacity: if fade_in { 0 } else { 255 },
		});
		self.visible[index] = true;
		self.pages_dirty = true;
	}

	pub fn flush(&mut self, queue: &wgpu::Queue) -> bool {
		if !std::mem::take(&mut self.pages_dirty) {
			return false;
		}

		let mut table = vec![0; (PAGE_WIDTH * PAGE_HEIGHT * 4) as usize];

		for (index, slot) in self.active() {
			let address = slot.tile.address;
			let y = ROWS[usize::from(address.level())]
				+ address.row()
				+ if slot.tile.night { NIGHT_OFFSET } else { 0 };
			let offset = ((y * PAGE_WIDTH + address.column()) * 4) as usize;
			let [x, y] = slot_position(index);
			table[offset] = (x + 1) as u8;
			table[offset + 1] = y as u8;
			table[offset + 2] = self.edge_flags(slot.tile);
			table[offset + 3] = slot.opacity;
		}

		write(
			queue,
			&self.page,
			wgpu::Origin3d::ZERO,
			PAGE_WIDTH,
			PAGE_HEIGHT,
			&table,
		);
		true
	}

	pub fn coverage(&self, address: TileAddress, night: bool) -> Option<&Coverage> {
		self.active().find_map(|(_, slot)| {
			(slot.tile.address == address && slot.tile.night == night && slot.opacity >= 128)
				.then_some(&slot.coverage)
		})
	}

	/// Feather a resident tile towards the coarser source at an unloaded edge.
	fn edge_flags(&self, tile: Tile) -> u8 {
		let address = tile.address;
		let level = usize::from(address.level());
		let width = WIDTHS[level];
		let height = HEIGHTS[level];
		let x = address.column();
		let y = address.row();
		let absent = |x, y| {
			!self.active().any(|(_, slot)| {
				let other = slot.tile;
				other.night == tile.night
					&& other.address.level() == address.level()
					&& other.address.column() == x
					&& other.address.row() == y
			})
		};
		u8::from(absent((x + width - 1) % width, y))
			| (u8::from(absent((x + 1) % width, y)) << 1)
			| (u8::from(y > 0 && absent(x, y - 1)) << 2)
			| (u8::from(y + 1 < height && absent(x, y + 1)) << 3)
	}

	pub fn fading(&self) -> bool {
		self.active().any(|(_, slot)| slot.opacity < 255)
	}

	fn active(&self) -> impl Iterator<Item = (usize, &Resident)> {
		self.residents
			.iter()
			.enumerate()
			.filter_map(|(index, slot)| {
				slot.as_ref()
					.filter(|_| self.visible[index])
					.map(|slot| (index, slot))
			})
	}

	fn victim(&self) -> Option<usize> {
		eviction(
			self.residents
				.iter()
				.map(|slot| slot.as_ref().map(|resident| resident.last_use))
				.zip(self.visible.iter().copied()),
		)
	}
}

fn eviction(slots: impl IntoIterator<Item = (Option<u64>, bool)>) -> Option<usize> {
	slots
		.into_iter()
		.enumerate()
		.filter(|(_, (_, visible))| !visible)
		.min_by_key(|(_, (last_use, _))| *last_use)
		.map(|(index, _)| index)
}

#[test]
fn cache_uses_empty_slots_then_the_oldest_inactive_entry() {
	assert_eq!(
		eviction([(Some(1), false), (None, false), (Some(3), true)]),
		Some(1)
	);
	assert_eq!(
		eviction([(Some(1), true), (Some(4), false), (Some(3), false)]),
		Some(2)
	);
	assert_eq!(eviction([(Some(1), true), (Some(2), true)]), None);
}

fn slot_position(index: usize) -> [u32; 2] {
	let i = index as u32;
	[i % COLUMNS, i / COLUMNS]
}

fn texture(device: &wgpu::Device, width: u32, height: u32, srgb: bool) -> wgpu::Texture {
	device.create_texture(&wgpu::TextureDescriptor {
		label: Some(if srgb {
			"GIBS atlas"
		} else {
			"GIBS page table"
		}),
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
		usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
		view_formats: &[],
	})
}

fn write(
	queue: &wgpu::Queue,
	texture: &wgpu::Texture,
	origin: wgpu::Origin3d,
	width: u32,
	height: u32,
	bytes: &[u8],
) {
	queue.write_texture(
		wgpu::TexelCopyTextureInfo {
			texture,
			mip_level: 0,
			origin,
			aspect: wgpu::TextureAspect::All,
		},
		bytes,
		wgpu::TexelCopyBufferLayout {
			offset: 0,
			bytes_per_row: Some(width * 4),
			rows_per_image: None,
		},
		wgpu::Extent3d {
			width,
			height,
			depth_or_array_layers: 1,
		},
	);
}
