//! Project the shared playback result into stops on the app's rail.

use std::time::Duration;

use plumb_shared::case::ContraryEvidence;
use plumb_shared::case::HypothesisBalance;
use plumb_shared::case::PlaybackStep;
use plumb_shared::case::WalkthroughStep;

#[derive(Clone, Copy)]
pub(super) enum Content<'a> {
	Author,
	Insert {
		balance: &'a [HypothesisBalance<'a>],
		closing: bool,
	},
}

#[derive(Clone, Copy)]
pub(super) struct Stop<'a> {
	/// Inserts keep the last authored camera, moment and marks.
	pub scene: &'a WalkthroughStep,
	pub ordinal: usize,
	pub content: Content<'a>,
}

#[derive(Clone, Debug, Hash)]
pub(super) struct Timing {
	pub id: String,
	pub duration: Duration,
	pub insert: bool,
}

impl Stop<'_> {
	pub fn timing(self) -> Timing {
		match self.content {
			Content::Author => {
				Timing {
					id: self.scene.id.clone(),
					duration: Duration::from_millis(self.scene.duration_ms.into()),
					insert: false,
				}
			}
			Content::Insert { balance, closing } => {
				let words: usize = balance
					.iter()
					.map(|group| {
						12 + match &group.contrary {
							ContraryEvidence::NoneRecorded => 0,
							ContraryEvidence::Rows(rows) => {
								rows.iter()
									.map(|row| row.row.observation.text.split_whitespace().count())
									.sum::<usize>()
							}
						}
					})
					.sum();
				Timing {
					id: if closing {
						"~balance".into()
					} else {
						format!("~after-{}", self.scene.id)
					},
					// As in the design, one second per 25 words on top of the base dwell.
					duration: Duration::from_secs((7 + (words + 12) / 25) as u64),
					insert: true,
				}
			}
		}
	}

	pub fn label(self) -> String {
		match self.content {
			Content::Author => format!("Stop {}", self.ordinal),
			Content::Insert { closing: true, .. } => "Closing balance".into(),
			Content::Insert { .. } => "What doesn't fit".into(),
		}
	}
}

pub(super) fn sequence<'a>(steps: &'a [PlaybackStep<'a>]) -> Vec<Stop<'a>> {
	let mut stops = Vec::<Stop>::new();
	let mut ordinal = 0;
	for step in steps {
		match step {
			PlaybackStep::Authored { step, balance } => {
				ordinal += 1;
				let authored = Stop {
					scene: step,
					ordinal,
					content: Content::Author,
				};
				stops.push(authored);
				if !balance.is_empty() {
					stops.push(Stop {
						content: Content::Insert {
							balance,
							closing: false,
						},
						..authored
					});
				}
			}
			PlaybackStep::ClosingBalance(balance) => {
				if let Some(previous) = stops.last().copied() {
					stops.push(Stop {
						content: Content::Insert {
							balance,
							closing: true,
						},
						..previous
					});
				}
			}
		}
	}
	stops
}
