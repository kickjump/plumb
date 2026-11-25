use bytemuck::Pod;
use bytemuck::Zeroable;
use glam::DVec2;
use glam::DVec3;

use crate::Dash;
use crate::StrokeStyle;
use crate::camera::Frame;
use crate::overlay_geometry::Sample;

const NEAR: f64 = 1e-9;

#[derive(Clone, Copy)]
pub(crate) struct Knot {
	pixel: DVec2,
	depth: f64,
	distance: f64,
	cut: bool,
}

impl Knot {
	fn at(self, other: Self, t: f64) -> Self {
		let world = self.depth * t / (other.depth * (1.0 - t) + self.depth * t);
		Self {
			pixel: self.pixel.lerp(other.pixel, t),
			depth: self.depth + world * (other.depth - self.depth),
			distance: self.distance + world * (other.distance - self.distance),
			cut: false,
		}
	}
}

#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
pub(crate) struct Stroke {
	line: [f32; 4],
	neighbours: [f32; 4],
	metrics: [f32; 4],
	style: [f32; 4],
	adjacent: [f32; 4],
	core: [u8; 4],
	casing: [u8; 4],
}

impl Stroke {
	pub(crate) const ATTRIBUTES: [wgpu::VertexAttribute; 7] = wgpu::vertex_attr_array![
		0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Float32x4,
		4 => Float32x4, 5 => Unorm8x4, 6 => Unorm8x4
	];

	fn new(a: Knot, b: Knot, prev: Knot, next: Knot, paint: Paint) -> Self {
		let [on, cycle] = paint.dash;
		let phase = if cycle > 0.0 {
			a.distance.rem_euclid(cycle)
		} else {
			0.0
		};
		let flags = u8::from(a.cut) + 2 * u8::from(b.cut);
		Self {
			line: pack(a.pixel, b.pixel),
			neighbours: pack(prev.pixel, next.pixel),
			adjacent: [
				(a.distance - prev.distance) as f32,
				(prev.depth / a.depth) as f32,
				(next.distance - b.distance) as f32,
				(b.depth / next.depth) as f32,
			],
			metrics: [
				phase as f32,
				(b.distance - a.distance) as f32,
				(a.depth / b.depth) as f32,
				f32::from(flags),
			],
			style: [
				paint.core_radius,
				paint.outer_radius,
				on as f32,
				cycle as f32,
			],
			core: paint.style.core,
			casing: paint.style.casing,
		}
	}

	pub(crate) fn distance(self, pixel: DVec2) -> f64 {
		let [ax, ay, bx, by] = self.line.map(f64::from);
		let a = DVec2::new(ax, ay);
		let b = DVec2::new(bx, by);
		let vector = b - a;
		let length2 = vector.length_squared();
		let t = ((pixel - a).dot(vector) / length2.max(1e-12)).clamp(0.0, 1.0);
		let [phase, metres, ratio, flags] = self.metrics.map(f64::from);
		let [_, radius, on, cycle] = self.style.map(f64::from);
		let dash_t = dash_parameter(t, phase, metres, ratio, on, cycle);
		if !(0.0..=1.0).contains(&dash_t) {
			return f64::INFINITY;
		}
		let distance = pixel.distance(a + vector * dash_t) - radius;
		let along = (pixel - a).dot(vector) / length2.max(1e-12).sqrt();
		let start = if flags as u8 & 1 == 0 { 0.0 } else { -along };
		let end = if flags as u8 & 2 == 0 {
			0.0
		} else {
			along - length2.sqrt()
		};
		distance.max(start).max(end)
	}
}

fn dash_parameter(t: f64, phase: f64, metres: f64, ratio: f64, on: f64, cycle: f64) -> f64 {
	if cycle == 0.0 || metres <= 0.0 {
		return t;
	}
	let to_screen = |s: f64| {
		let f = (s - phase) / metres;
		f / (ratio + f * (1.0 - ratio))
	};
	let s = phase + metres * t * ratio / (1.0 + t * (ratio - 1.0));
	let pattern = s.rem_euclid(cycle);
	if pattern <= on {
		return t;
	}
	let lo = s - (pattern - on);
	let hi = s + (cycle - pattern);
	let lo = if lo >= phase {
		to_screen(lo)
	} else {
		f64::NEG_INFINITY
	};
	let hi = if hi <= phase + metres {
		to_screen(hi)
	} else {
		f64::INFINITY
	};
	if (t - lo) <= (hi - t) { lo } else { hi }
}

fn pack(a: DVec2, b: DVec2) -> [f32; 4] {
	[a.x as f32, a.y as f32, b.x as f32, b.y as f32]
}

#[derive(Clone, Copy)]
struct Paint {
	style: StrokeStyle,
	core_radius: f32,
	outer_radius: f32,
	dash: [f64; 2],
}

impl Paint {
	fn new(style: StrokeStyle, dash: Option<Dash>, scale: f64) -> Option<Self> {
		let core_radius = (style.width * 0.5).max(0.0) * scale as f32;
		let outer_radius = core_radius + style.casing_width.max(0.0) * scale as f32;
		if !outer_radius.is_finite()
			|| outer_radius == 0.0
			|| (style.core[3] == 0 && style.casing[3] == 0)
		{
			return None;
		}
		let dash = dash
			.filter(|dash| {
				dash.on > 0.0 && dash.off > 0.0 && ((dash.on + dash.off) as f32).is_finite()
			})
			.map_or([0.0, 0.0], |dash| [dash.on, dash.on + dash.off]);
		Some(Self {
			style,
			core_radius,
			outer_radius,
			dash,
		})
	}
}

pub(crate) struct Projection<'a> {
	frame: Frame,
	origin: DVec2,
	focal: DVec2,
	scale: f64,
	run: &'a mut Vec<Knot>,
}

#[derive(Clone, Copy)]
struct Projected {
	sample: Sample,
	relative: DVec3,
	depth: f64,
	visibility: f64,
}

impl<'a> Projection<'a> {
	pub(crate) fn new(frame: Frame, scale: f64, run: &'a mut Vec<Knot>) -> Self {
		let flip = DVec2::new(1.0, -1.0);
		Self {
			frame,
			origin: 0.5 * frame.viewport * (DVec2::ONE + flip * frame.offset),
			focal: 0.5 * frame.viewport / frame.tangent * flip,
			scale,
			run,
		}
	}

	fn relative(&self, sample: Sample) -> Projected {
		let relative = sample.point - self.frame.eye;
		let visibility = if sample.horizon == 0.0 {
			-relative.dot(sample.point)
		} else if sample.horizon.is_sign_negative() {
			-1.0
		} else {
			sample.horizon * relative.length() - relative.dot(sample.point)
		};
		Projected {
			sample,
			relative,
			depth: relative.dot(self.frame.forward),
			visibility,
		}
	}

	fn knot(&self, projected: Projected, cut: bool) -> Knot {
		let xy = DVec2::new(
			projected.relative.dot(self.frame.right),
			projected.relative.dot(self.frame.up),
		);
		Knot {
			pixel: self.origin + self.focal * (xy / projected.depth),
			depth: projected.depth,
			distance: projected.sample.distance,
			cut,
		}
	}

	fn clip_horizon(&self, outside: Projected, inside: Projected) -> Projected {
		let mut lo = 0.0_f64;
		let mut hi = 1.0;
		let mut result = inside;
		for _ in 0..16 {
			let t = lo.midpoint(hi);
			let midpoint = self.relative(interpolate(outside.sample, inside.sample, t));
			if midpoint.visibility >= 0.0 {
				hi = t;
				result = midpoint;
			} else {
				lo = t;
			}
		}
		result
	}

	fn visible_segment(
		&self,
		mut a: Projected,
		mut b: Projected,
		margin: f64,
	) -> Option<(Knot, Knot)> {
		let cut_a = a.visibility < 0.0;
		let cut_b = b.visibility < 0.0;
		match (cut_a, cut_b) {
			(true, true) => return None,
			(true, false) => a = self.clip_horizon(a, b),
			(false, true) => b = self.clip_horizon(b, a),
			(false, false) => {}
		}
		if a.depth < NEAR && b.depth < NEAR {
			return None;
		}
		let at_near = |outside: Projected, inside: Projected| {
			let t = (NEAR - outside.depth) / (inside.depth - outside.depth);
			Projected {
				relative: outside.relative.lerp(inside.relative, t),
				depth: NEAR,
				sample: Sample {
					distance: outside.sample.distance
						+ t * (inside.sample.distance - outside.sample.distance),
					..outside.sample
				},
				..outside
			}
		};
		if a.depth < NEAR {
			a = at_near(a, b);
		}
		if b.depth < NEAR {
			b = at_near(b, a);
		}
		let a = self.knot(a, cut_a);
		let b = self.knot(b, cut_b);
		clip_screen(a, b, DVec2::splat(-margin), self.frame.viewport + margin)
	}

	pub(crate) fn path(
		&mut self,
		samples: &[Sample],
		reveal: f64,
		closed: bool,
		style: StrokeStyle,
		dash: Option<Dash>,
		strokes: &mut Vec<Stroke>,
	) {
		let Some(paint) = Paint::new(style, dash, self.scale) else {
			return;
		};
		let Some(first) = samples.first() else { return };
		if reveal <= 0.0 {
			return;
		}

		self.run.clear();
		let mut previous = self.relative(*first);
		let margin = f64::from(paint.outer_radius) + 2.0;
		let mut runs = 0;
		for &sample in &samples[1..] {
			let last = sample.progress > reveal;
			let sample = if last {
				let a = previous.sample;
				interpolate(
					a,
					sample,
					(reveal - a.progress) / (sample.progress - a.progress),
				)
			} else {
				sample
			};
			let current = self.relative(sample);
			if let Some((a, b)) = self.visible_segment(previous, current, margin) {
				if self
					.run
					.last()
					.is_none_or(|last| last.pixel.distance_squared(a.pixel) > 1e-12 || a.cut)
				{
					runs += usize::from(!self.run.is_empty());
					self.flush(paint, false, strokes);
					self.run.push(a);
				}
				append(self.run, b);
			} else if !self.run.is_empty() {
				runs += 1;
				self.flush(paint, false, strokes);
			}
			previous = current;
			if last {
				break;
			}
		}
		self.flush(paint, closed && runs == 0, strokes);
	}

	fn flush(&mut self, paint: Paint, closed: bool, strokes: &mut Vec<Stroke>) {
		let knots = &self.run;
		let count = knots.len();
		if count >= 2 {
			let closed = closed && knots[0].pixel.distance_squared(knots[count - 1].pixel) < 1e-12;
			for (i, pair) in knots.windows(2).enumerate() {
				let [a, b] = [pair[0], pair[1]];
				let prev = if i > 0 {
					knots[i - 1]
				} else if closed {
					Knot {
						distance: knots[count - 2].distance - knots[count - 1].distance,
						..knots[count - 2]
					}
				} else {
					a
				};
				let next = if i + 2 < count {
					knots[i + 2]
				} else if closed {
					Knot {
						distance: b.distance + knots[1].distance,
						..knots[1]
					}
				} else {
					b
				};
				strokes.push(Stroke::new(a, b, prev, next, paint));
			}
		}
		self.run.clear();
	}

	pub(crate) fn dot(&self, sample: Sample, style: StrokeStyle, strokes: &mut Vec<Stroke>) {
		let Some(paint) = Paint::new(style, None, self.scale) else {
			return;
		};
		let projected = self.relative(sample);
		if projected.depth <= NEAR || projected.visibility < 0.0 {
			return;
		}
		let point = self.knot(projected, false);
		let radius = f64::from(paint.outer_radius) + 1.0;
		if point.pixel.is_finite()
			&& point.pixel.cmpge(DVec2::splat(-radius)).all()
			&& point.pixel.cmple(self.frame.viewport + radius).all()
		{
			strokes.push(Stroke::new(point, point, point, point, paint));
		}
	}
}

fn append(run: &mut Vec<Knot>, point: Knot) {
	if let [.., a, b] = run.as_slice() {
		let vector = point.pixel - a.pixel;
		let length2 = vector.length_squared();
		let delta = b.pixel - a.pixel;
		let lateral = delta.perp_dot(vector);
		let along = delta.dot(vector);
		if !b.cut
			&& length2 < 64.0
			&& along >= 0.0
			&& along <= length2
			&& lateral * lateral <= 0.0225 * length2
		{
			let end = run.len() - 1;
			run[end] = point;
			return;
		}
	}
	run.push(point);
}

fn clip_screen(a: Knot, b: Knot, min: DVec2, max: DVec2) -> Option<(Knot, Knot)> {
	if a.pixel.min(b.pixel).cmpge(min).all() && a.pixel.max(b.pixel).cmple(max).all() {
		return Some((a, b));
	}
	if a.pixel.max(b.pixel).cmplt(min).any() || a.pixel.min(b.pixel).cmpgt(max).any() {
		return None;
	}
	let delta = b.pixel - a.pixel;
	let mut lo = 0.0_f64;
	let mut hi = 1.0_f64;
	for (start, change, min, max) in [
		(a.pixel.x, delta.x, min.x, max.x),
		(a.pixel.y, delta.y, min.y, max.y),
	] {
		if change.abs() < 1e-12 {
			if start < min || start > max {
				return None;
			}
		} else {
			let first = (min - start) / change;
			let last = (max - start) / change;
			lo = lo.max(first.min(last));
			hi = hi.min(first.max(last));
		}
	}
	if lo > hi || !delta.is_finite() {
		return None;
	}
	Some((
		if lo > 0.0 { a.at(b, lo) } else { a },
		if hi < 1.0 { a.at(b, hi) } else { b },
	))
}

pub(crate) fn head(samples: &[Sample], reveal: f64) -> Option<Sample> {
	if reveal <= 0.0 {
		return None;
	}
	let index = samples.partition_point(|point| point.progress <= reveal);
	let last = *samples.get(index.checked_sub(1)?)?;
	Some(samples.get(index).map_or(last, |&next| {
		interpolate(
			last,
			next,
			(reveal - last.progress) / (next.progress - last.progress),
		)
	}))
}

fn interpolate(a: Sample, b: Sample, t: f64) -> Sample {
	let radius = |sample: Sample| {
		(1.0 + sample.horizon * sample.horizon.abs())
			.max(0.0)
			.sqrt()
	};
	let radial = radius(a) * (1.0 - t) + radius(b) * t;
	// Restore the interpolated radius after cutting the chord at a reveal head
	// or horizon boundary so a zero-height path stays on the surface.
	let point = a.point.lerp(b.point, t).normalize_or_zero() * radial;
	let height_sq = (radial - 1.0) * (radial + 1.0);
	Sample {
		point,
		horizon: height_sq.signum() * height_sq.abs().sqrt(),
		distance: a.distance + t * (b.distance - a.distance),
		progress: a.progress + t * (b.progress - a.progress),
	}
}
