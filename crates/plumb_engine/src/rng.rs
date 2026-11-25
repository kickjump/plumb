//! A seeded random-number generator written from scratch.
//!
//! The engine must give the same answer for the same seed in a browser, on a
//! server and on a laptop, so it uses `SplitMix64` (Steele, Lea and Flood, 2014):
//! plain 64-bit integer arithmetic that behaves identically everywhere.

use crate::math::sqrt;

/// `SplitMix64` generator. Cheap, tiny, and good enough for Monte Carlo sampling.
#[derive(Debug, Clone)]
pub struct Sampler {
	state: u64,
}

impl Sampler {
	/// Start a generator from a seed. Any seed, including zero, is fine.
	pub const fn new(seed: u64) -> Self {
		Self { state: seed }
	}

	/// Next 64 random bits.
	pub fn next_u64(&mut self) -> u64 {
		self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
		let mut z = self.state;
		z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
		z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
		z ^ (z >> 31)
	}

	/// A number in `[0, 1)` with 53 bits of resolution.
	pub fn next_f64(&mut self) -> f64 {
		(self.next_u64() >> 11) as f64 * (1.0 / 9_007_199_254_740_992.0)
	}

	/// A draw from the triangular distribution on `[low, high]` peaking at `likely`.
	///
	/// A triangular shape says "most likely here, never outside these limits",
	/// which is how the plausible ranges in this crate are defined.
	pub fn triangular(&mut self, low: f64, likely: f64, high: f64) -> f64 {
		let u = self.next_f64();
		triangular_inverse(u, low, likely, high)
	}
}

/// Inverse cumulative distribution of the triangular distribution.
pub fn triangular_inverse(u: f64, low: f64, likely: f64, high: f64) -> f64 {
	let width = high - low;
	if width <= 0.0 {
		return low;
	}
	let mode = likely.clamp(low, high);
	let split = (mode - low) / width;
	if u < split {
		low + sqrt(u * width * (mode - low))
	} else {
		high - sqrt((1.0 - u) * width * (high - mode))
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn splitmix_reference_vector() {
		// First outputs of SplitMix64 seeded with 0 (Vigna's reference implementation).
		let mut s = Sampler::new(0);
		assert_eq!(s.next_u64(), 0xE220_A839_7B1D_CDAF);
		assert_eq!(s.next_u64(), 0x6E78_9E6A_A1B9_65F4);
	}

	#[test]
	fn unit_interval_and_mean() {
		let mut s = Sampler::new(7);
		let mut sum = 0.0;
		for _ in 0..10_000 {
			let x = s.next_f64();
			assert!((0.0..1.0).contains(&x));
			sum += x;
		}
		assert!((sum / 10_000.0 - 0.5).abs() < 0.02);
	}

	#[test]
	fn triangular_stays_inside_and_peaks_at_mode() {
		let mut s = Sampler::new(1);
		let mut mean = 0.0;
		for _ in 0..20_000 {
			let x = s.triangular(1.0, 2.0, 6.0);
			assert!((1.0..=6.0).contains(&x));
			mean += x;
		}
		// Mean of a triangular distribution is (a + b + c) / 3 = 3.
		assert!((mean / 20_000.0 - 3.0).abs() < 0.05);
	}
}
