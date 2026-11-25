//! Constants, bit-for-bit portable maths and a tiny 3-vector.
//!
//! Every transcendental function goes through the pure-Rust `libm` crate rather
//! than the platform's maths library. Addition, multiplication and `sqrt` are
//! exactly rounded by IEEE 754 on every target, so with `libm` the same inputs
//! give the same bits in a browser (WebAssembly), on a server and on a laptop.

use core::ops::Add;
use core::ops::Mul;
use core::ops::Neg;
use core::ops::Sub;

/// Earth's gravitational parameter GM, m³/s² (WGS 84 / EGM96 value).
pub const MU_EARTH: f64 = 3.986_004_418e14;
/// Mean radius of the Earth, m. The engine models Earth as a sphere.
pub const R_EARTH: f64 = 6_371_000.0;
/// Earth's rotation rate relative to the stars (sidereal), rad/s.
pub const OMEGA_EARTH: f64 = 7.292_115_9e-5;
/// Standard gravity used to convert specific impulse, m/s².
pub const G0: f64 = 9.806_65;
/// Pi.
pub const PI: f64 = core::f64::consts::PI;
/// Two pi.
pub const TAU: f64 = core::f64::consts::TAU;
/// Seconds in a mean solar day.
pub const DAY: f64 = 86_400.0;

/// Sine.
#[inline]
pub fn sin(x: f64) -> f64 {
	libm::sin(x)
}
/// Cosine.
#[inline]
pub fn cos(x: f64) -> f64 {
	libm::cos(x)
}
/// Tangent.
#[inline]
pub fn tan(x: f64) -> f64 {
	libm::tan(x)
}
/// Arc sine.
#[inline]
pub fn asin(x: f64) -> f64 {
	libm::asin(x)
}
/// Arc cosine.
#[inline]
pub fn acos(x: f64) -> f64 {
	libm::acos(x)
}
/// Arc tangent of `y / x`, using the signs to pick the quadrant.
#[inline]
pub fn atan2(y: f64, x: f64) -> f64 {
	libm::atan2(y, x)
}
/// Arc tangent.
#[inline]
pub fn atan(x: f64) -> f64 {
	libm::atan(x)
}
/// Natural exponential.
#[inline]
pub fn exp(x: f64) -> f64 {
	libm::exp(x)
}
/// Natural logarithm.
#[inline]
pub fn ln(x: f64) -> f64 {
	libm::log(x)
}
/// `x` raised to the power `y`.
#[inline]
pub fn powf(x: f64, y: f64) -> f64 {
	libm::pow(x, y)
}
/// Hyperbolic sine.
#[inline]
pub fn sinh(x: f64) -> f64 {
	libm::sinh(x)
}
/// Hyperbolic cosine.
#[inline]
pub fn cosh(x: f64) -> f64 {
	libm::cosh(x)
}
/// Square root (exactly rounded on every platform).
#[inline]
pub fn sqrt(x: f64) -> f64 {
	x.sqrt()
}

/// Degrees to radians.
#[inline]
pub fn rad(deg: f64) -> f64 {
	deg * (PI / 180.0)
}
/// Radians to degrees.
#[inline]
pub fn deg(rad: f64) -> f64 {
	rad * (180.0 / PI)
}
/// Wrap an angle to `[0, 2π)`.
#[inline]
pub fn wrap_tau(a: f64) -> f64 {
	let r = a % TAU;
	if r < 0.0 { r + TAU } else { r }
}
/// Wrap an angle to `(-π, π]`.
#[inline]
pub fn wrap_pi(a: f64) -> f64 {
	let r = wrap_tau(a);
	if r > PI { r - TAU } else { r }
}
/// Clamp `x` to `[lo, hi]` without panicking when `lo > hi`.
#[inline]
pub fn clamp(x: f64, lo: f64, hi: f64) -> f64 {
	x.max(lo).min(hi)
}

/// Linear interpolation over a table of `(x, y)` points sorted by `x`.
/// Values outside the table take the end values.
pub fn interp(table: &[(f64, f64)], x: f64) -> f64 {
	let Some(&(x0, y0)) = table.first() else {
		return 0.0;
	};
	if x <= x0 {
		return y0;
	}
	for w in table.windows(2) {
		let (xa, ya) = w[0];
		let (xb, yb) = w[1];
		if x <= xb {
			return ya + (yb - ya) * (x - xa) / (xb - xa);
		}
	}
	table.last().map_or(y0, |p| p.1)
}

/// A 3-vector of `f64`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Vec3 {
	/// First component.
	pub x: f64,
	/// Second component.
	pub y: f64,
	/// Third component.
	pub z: f64,
}

impl Vec3 {
	/// Build a vector.
	pub const fn new(x: f64, y: f64, z: f64) -> Self {
		Self { x, y, z }
	}

	/// Dot product.
	pub fn dot(self, o: Self) -> f64 {
		self.x * o.x + self.y * o.y + self.z * o.z
	}

	/// Cross product.
	#[must_use]
	pub fn cross(self, o: Self) -> Self {
		Self::new(
			self.y * o.z - self.z * o.y,
			self.z * o.x - self.x * o.z,
			self.x * o.y - self.y * o.x,
		)
	}

	/// Length.
	pub fn norm(self) -> f64 {
		sqrt(self.dot(self))
	}

	/// Unit vector, or zero if the length is zero.
	#[must_use]
	pub fn unit(self) -> Self {
		let n = self.norm();
		if n > 0.0 {
			self * (1.0 / n)
		} else {
			Self::default()
		}
	}
}

impl Add for Vec3 {
	type Output = Self;

	fn add(self, o: Self) -> Self {
		Self::new(self.x + o.x, self.y + o.y, self.z + o.z)
	}
}
impl Sub for Vec3 {
	type Output = Self;

	fn sub(self, o: Self) -> Self {
		Self::new(self.x - o.x, self.y - o.y, self.z - o.z)
	}
}
impl Mul<f64> for Vec3 {
	type Output = Self;

	fn mul(self, k: f64) -> Self {
		Self::new(self.x * k, self.y * k, self.z * k)
	}
}
impl Neg for Vec3 {
	type Output = Self;

	fn neg(self) -> Self {
		Self::new(-self.x, -self.y, -self.z)
	}
}

/// Circular orbital speed at radius `r` from Earth's centre, m/s.
pub fn circular_speed(r: f64) -> f64 {
	sqrt(MU_EARTH / r)
}

/// Speed from the vis-viva equation at radius `r` on an orbit of semi-major axis `a`.
pub fn vis_viva(r: f64, a: f64) -> f64 {
	sqrt((MU_EARTH * (2.0 / r - 1.0 / a)).max(0.0))
}

/// Fourth-order Runge–Kutta step for a state vector `y` of fixed length.
pub fn rk4<const N: usize>(
	y: &[f64; N],
	t: f64,
	dt: f64,
	f: &impl Fn(f64, &[f64; N]) -> [f64; N],
) -> [f64; N] {
	let add = |a: &[f64; N], b: &[f64; N], k: f64| {
		let mut o = *a;
		for i in 0..N {
			o[i] += b[i] * k;
		}
		o
	};
	let k1 = f(t, y);
	let k2 = f(t + 0.5 * dt, &add(y, &k1, 0.5 * dt));
	let k3 = f(t + 0.5 * dt, &add(y, &k2, 0.5 * dt));
	let k4 = f(t + dt, &add(y, &k3, dt));
	let mut o = *y;
	for i in 0..N {
		o[i] += dt / 6.0 * (k1[i] + 2.0 * k2[i] + 2.0 * k3[i] + k4[i]);
	}
	o
}
