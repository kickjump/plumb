use std::time::Duration;

use super::sequence::Timing;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Clock {
	Paused,
	Playing {
		since: Option<u64>,
	},
	#[cfg(any(target_arch = "wasm32", test))]
	Finished,
}

/// The cursor changes independently of the screen layout and the timer backend.
#[derive(Clone, Copy, Debug)]
pub(super) struct Playback {
	pub index: usize,
	pub paused_jump: bool,
	visited: u128,
	elapsed: Duration,
	clock: Clock,
}

impl Playback {
	pub fn at(stops: &[Timing], id: Option<&str>) -> Self {
		let index = stops
			.iter()
			.position(|stop| Some(stop.id.as_str()) == id)
			.unwrap_or(0);
		Self {
			index,
			paused_jump: false,
			visited: 1 << index,
			elapsed: Duration::ZERO,
			clock: Clock::Paused,
		}
	}

	pub fn playing(self) -> bool {
		matches!(self.clock, Clock::Playing { .. })
	}

	pub fn play(&mut self) {
		#[cfg(any(target_arch = "wasm32", test))]
		if self.clock == Clock::Finished {
			self.visited = 0;
			self.go_to(0);
		}
		self.paused_jump = false;
		self.clock = Clock::Playing { since: None };
	}

	pub fn pause(&mut self, now_ms: u64) {
		if let Clock::Playing { since } = self.clock {
			self.elapsed += since.map_or(Duration::ZERO, |since| {
				Duration::from_millis(now_ms.saturating_sub(since))
			});
			self.clock = Clock::Paused;
		}
	}

	pub fn go_to(&mut self, index: usize) {
		self.index = index;
		self.visited |= 1 << index;
		self.paused_jump = false;
		self.elapsed = Duration::ZERO;
		self.clock = Clock::Paused;
	}

	pub fn seek(&mut self, target: usize, stops: &[Timing]) {
		// The format limits playback to 32 authored stops and at most 33 inserts.
		let unseen = (self.index + 1..target)
			.find(|&index| stops[index].insert && self.visited & (1 << index) == 0);
		self.go_to(unseen.unwrap_or(target));
		self.paused_jump = unseen.is_some();
	}

	#[cfg(any(target_arch = "wasm32", test))]
	pub fn elapsed(self) -> Duration {
		self.elapsed
	}

	#[cfg(any(target_arch = "wasm32", test))]
	pub fn start_clock(&mut self, now_ms: u64) {
		self.clock = Clock::Playing {
			since: Some(now_ms),
		};
	}

	#[cfg(any(target_arch = "wasm32", test))]
	pub fn complete_stop(&mut self, len: usize) {
		if self.index + 1 < len {
			self.go_to(self.index + 1);
			self.play();
		} else {
			self.clock = Clock::Finished;
		}
	}
}

/// Media is supplied by a future narration service. It starts at the requested
/// offset and returns the playing clip; dropping that value stops its sound.
#[cfg(any(target_arch = "wasm32", test))]
struct StepAudio {
	duration: Duration,
	start: Box<dyn FnOnce(Duration) -> Option<PlayingAudio>>,
}

#[cfg(any(target_arch = "wasm32", test))]
struct PlayingAudio {
	stop: Box<dyn FnMut()>,
}

#[cfg(any(target_arch = "wasm32", test))]
impl Drop for PlayingAudio {
	fn drop(&mut self) {
		(self.stop)();
	}
}

#[cfg(any(target_arch = "wasm32", test))]
async fn step_audio(_case_slug: &str, _stop_id: &str) -> Option<StepAudio> {
	None
}

#[cfg(any(target_arch = "wasm32", test))]
async fn wait_for_stop<E>(
	clip: Option<StepAudio>,
	captions: Duration,
	elapsed: Duration,
	sleep: impl AsyncFnOnce(Duration) -> Result<(), E>,
) -> Result<(), E> {
	let clip = clip.and_then(|clip| {
		(clip.start)(elapsed.min(clip.duration)).map(|playing| (clip.duration, playing))
	});
	let duration = clip.as_ref().map_or(captions, |(duration, _)| *duration);
	sleep(duration.saturating_sub(elapsed)).await
}

#[derive(Default)]
pub(super) struct Timer {
	#[cfg(target_arch = "wasm32")]
	abort: Option<futures::future::AbortHandle>,
}

#[cfg(target_arch = "wasm32")]
impl Drop for Timer {
	fn drop(&mut self) {
		if let Some(abort) = self.abort.take() {
			abort.abort();
		}
	}
}

pub(super) fn start(
	state: leptoskit::prelude::RwSignal<Playback>,
	slug: String,
	stops: Vec<Timing>,
) -> Timer {
	// Server output and headless widgets draw the controls without a runtime timer.
	#[cfg(not(target_arch = "wasm32"))]
	{
		let _ = (state, slug, stops);
		Timer::default()
	}
	#[cfg(target_arch = "wasm32")]
	{
		use futures::future::AbortHandle;
		use futures::future::Abortable;
		use leptoskit::leptos::prelude::UpdateUntracked;
		use leptoskit::prelude::*;

		let (abort, registration) = AbortHandle::new_pair();
		leptoskit::leptos::task::spawn_local(async move {
			let run = async move {
				while let Some(cursor) = state.try_get_untracked().filter(|cursor| cursor.playing())
				{
					let stop = &stops[cursor.index];
					let clip = step_audio(&slug, &stop.id).await;
					let result =
						wait_for_stop(clip, stop.duration, cursor.elapsed(), async |remaining| {
							state.try_update_untracked(|cursor| {
								cursor.start_clock(leptoskit::query::now_ms())
							});
							leptoskit::query::try_sleep(remaining).await
						})
						.await;

					if result.is_err() {
						state.try_update(|cursor| cursor.pause(leptoskit::query::now_ms()));
						break;
					}
					state.try_update(|cursor| cursor.complete_stop(stops.len()));
				}
			};
			let _ = Abortable::new(run, registration).await;
		});
		Timer { abort: Some(abort) }
	}
}

#[cfg(test)]
mod tests {
	use std::cell::Cell;
	use std::rc::Rc;

	use super::*;

	#[test]
	fn playback_stops_at_the_end_and_can_start_again() {
		let mut cursor = Playback::at(&[], None);
		cursor.play();
		cursor.complete_stop(2);
		assert_eq!(cursor.index, 1);
		assert!(cursor.playing());
		cursor.complete_stop(2);
		assert_eq!(cursor.index, 1);
		assert!(!cursor.playing());
		cursor.play();
		assert_eq!(cursor.index, 0);
		assert!(cursor.playing());
	}

	#[test]
	fn pausing_keeps_the_elapsed_time() {
		let mut cursor = Playback::at(&[], None);
		cursor.play();
		cursor.start_clock(1_000);
		cursor.pause(1_500);
		assert_eq!(cursor.elapsed(), Duration::from_millis(500));
		assert!(!cursor.playing());
		cursor.go_to(1);
		assert_eq!(cursor.elapsed(), Duration::ZERO);
	}

	#[test]
	fn a_playing_clip_replaces_the_caption_duration_and_is_stopped_afterward() {
		let stopped = Rc::new(Cell::new(false));
		let clip = StepAudio {
			duration: Duration::from_secs(3),
			start: Box::new({
				let stopped = Rc::clone(&stopped);
				move |offset| {
					assert_eq!(offset, Duration::from_secs(1));
					Some(PlayingAudio {
						stop: Box::new(move || stopped.set(true)),
					})
				}
			}),
		};
		futures::executor::block_on(wait_for_stop(
			Some(clip),
			Duration::from_secs(12),
			Duration::from_secs(1),
			async |remaining| {
				assert_eq!(remaining, Duration::from_secs(2));
				assert!(!stopped.get());
				Ok::<_, ()>(())
			},
		))
		.unwrap();
		assert!(stopped.get());

		futures::executor::block_on(async {
			wait_for_stop(
				step_audio("case", "stop").await,
				Duration::from_secs(12),
				Duration::from_secs(1),
				async |remaining| {
					assert_eq!(remaining, Duration::from_secs(11));
					Ok::<_, ()>(())
				},
			)
			.await
			.unwrap();
		});
	}
}
