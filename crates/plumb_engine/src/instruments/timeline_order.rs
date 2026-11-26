//! `timeline.order`: can two reported times, for events that must happen in order, both be right?
//!
//! # Method
//!
//! Two events must happen in order: the second cannot come sooner than a minimum time after the
//! first, because something physical has to happen in between (a sound has to travel, a vehicle has
//! to drive, a signal has to arrive). Each time is reported with an uncertainty: the most that report
//! could be wrong by, such as a video frame, the stated error of a clock, or the rounding of a time
//! written down. The reports are consistent if some choice of true times, each within its
//! uncertainty of its report, leaves at least the minimum time between the events.
//!
//! The reported gap is `t₂ − t₁`. If it is at least the minimum there is nothing to explain, and
//! the claim holds with room to spare. Otherwise the reports fall short by `s = minimum − gap`, and
//! timing errors have to make up the shortfall. Errors in two reports are independent, so they are
//! unlikely to be at their largest in opposite directions together:
//!
//! * the **usual** allowance combines them in quadrature, `√(u₁² + u₂²)`, and the verdict is the
//!   shortfall against that allowance (Holds up to 90% of it, Strained up to all of it);
//! * the **most generous** allowance lets both be wrong by their full amounts in opposite directions,
//!   `u₁ + u₂`. A shortfall beyond the usual allowance but within this one cannot be told from a
//!   timing error, so the answer is *Can't tell*; only a shortfall beyond it *Breaks*.
//!
//! A report that puts the second event *before* the first is a negative gap, a shortfall of the
//! minimum plus the gap's size, and is judged the same way.

use crate::error::Result;
use crate::finding::Fact;
use crate::finding::Finding;
use crate::finding::FindingBuilder;
use crate::finding::Margin;
use crate::finding::TimeWindow;
use crate::finding::Verdict;
use crate::input::InputSpec;
use crate::input::Resolved;
use crate::input::Source;
use crate::instrument::Formula;
use crate::instrument::InstrumentId;
use crate::instrument::InstrumentSpec;
use crate::instruments::sun_shadow::epoch_seconds;
use crate::instruments::wikipedia;
use crate::math::sqrt;
use crate::unit::Unit;
use crate::unit::duration;

pub(crate) fn spec() -> InstrumentSpec {
	let timing = || {
		Source::note(
			"The most a report could be wrong by depends on the source: one video frame at 30 per second is 0.033 s, a phone's clock is usually good to a second or two, and a time remembered or written down to the minute is good to 30 s; the range is the engine's own, and wide",
		)
	};
	InstrumentSpec {
		id: InstrumentId::TimelineOrder,
		title: "Can both times be right?".to_owned(),
		question: "Two events must happen in order, and something physical has to happen between them. Given the two times reported, how wrong each could be, and the least time needed between them, can both reports be right?".to_owned(),
		claim: "The two reported times are consistent: the second event came at least the minimum time after the first, once each report's uncertainty is allowed for.".to_owned(),
		inputs: vec![
			InputSpec::setting("first_time", "Reported time of the first event (UTC)", Unit::EpochSeconds, (-2.2e9, 4.1e9), epoch_seconds(2026, 6, 21, 12, 0, 0))
				.help("When the first event is reported to have happened, as seconds since 1 January 1970 at 00:00 UTC. Local times must be converted to UTC first."),
			InputSpec::setting("second_time", "Reported time of the second event (UTC)", Unit::EpochSeconds, (-2.2e9, 4.1e9), epoch_seconds(2026, 6, 21, 12, 10, 0))
				.help("When the second event is reported to have happened, in the same terms. It must come after the first."),
			InputSpec::quantity("first_uncertainty", "How wrong the first time could be", Unit::Second, (0.0, 1.0e7), (0.03, 1.0, 60.0))
				.help("The most the first report could be off by: a video frame, a clock's stated error, a time rounded to the minute.")
				.source(timing()),
			InputSpec::quantity("second_uncertainty", "How wrong the second time could be", Unit::Second, (0.0, 1.0e7), (0.03, 1.0, 60.0))
				.help("The most the second report could be off by.")
				.source(timing()),
			InputSpec::setting("min_gap", "Least time needed between them", Unit::Second, (0.0, 1.0e9), 300.0)
				.help("The shortest time physically needed between the first event and the second: the time a sound needs to travel, the time a vehicle needs to cover the distance at its fastest, the time a signal needs to arrive. Another instrument can supply it. Zero asks only that the second is not before the first.")
				.source(Source::note("Supplied by the caller; for a journey, the route length over the fastest documented speed (see route.time) is a floor; for a sound, the distance over the fastest plausible speed of sound (see sound.arrival)")),
		],
		limits: vec![
			"Each uncertainty is a bound on how wrong one report could be, and the two are taken as independent: errors that share a cause (two clocks set from the same wrong source) would not be independent, and the result would be too generous to the reports.".to_owned(),
			"Only the order and the least gap are checked: how the times were obtained, whether the clocks agree, and time zones and daylight saving are not modelled, so the caller must convert both times to UTC.".to_owned(),
			"There is no largest gap: a gap far longer than the minimum is consistent with the order, however long.".to_owned(),
			"The least time needed between the events comes from the caller and is only as good as it is.".to_owned(),
			"The Chelyabinsk example uses a constructed pair of timestamps from a regional range of observations. The shortfall and clock-error comparison has not been checked against a real pair of timed observations with documented error bounds.".to_owned(),
		],
		formulas: vec![
			Formula::new("shortfall = minimum − (t₂ − t₁)", "How much too close together the reported times are", wikipedia("Time")),
			Formula::new("usual allowance = √(u₁² + u₂²);  most generous allowance = u₁ + u₂", "How much two independent timing errors can make up", wikipedia("Propagation_of_uncertainty")),
		],
	}
}

// Every instrument has the same signature; this one has no combination of valid values to refuse.
#[allow(clippy::unnecessary_wraps)]
pub(crate) fn run(r: &Resolved, limits: &[String]) -> Result<Finding> {
	let (t1, t2) = (r.v("first_time"), r.v("second_time"));
	let (u1, u2) = (r.v("first_uncertainty"), r.v("second_uncertainty"));
	let min = r.v("min_gap");
	let gap = t2 - t1;
	let shortfall = (min - gap).max(0.0);
	let usual = sqrt(u1 * u1 + u2 * u2);
	let most = u1 + u2;
	let sp = spec();

	let mut b = FindingBuilder::new(InstrumentId::TimelineOrder, &sp.claim);
	let margin = Margin::new(
		"How far the reports fall short of the time needed, against the allowance for timing errors",
		shortfall,
		usual,
		Unit::Second,
	);
	b.margin(if most > 0.0 && shortfall > 0.0 {
		margin.with_best_case(shortfall * usual / most, Unit::Second)
	} else {
		margin
	});
	b.fact(
		Fact::new(
			"reported_gap",
			"Time between the two reports",
			gap,
			Unit::Second,
		)
		.between(gap - most, gap + most),
	);
	b.fact(Fact::new(
		"min_gap",
		"Least time needed between the events",
		min,
		Unit::Second,
	));
	b.fact(Fact::new(
		"shortfall",
		"How far the reports fall short of that (zero if they do not)",
		shortfall,
		Unit::Second,
	));
	b.fact(Fact::new(
		"time_to_spare",
		"How much more than the least time the reports leave (zero if less)",
		(gap - min).max(0.0),
		Unit::Second,
	));
	b.fact(Fact::new(
		"usual_allowance",
		"What timing errors usually make up (the two combined in quadrature)",
		usual,
		Unit::Second,
	));
	b.fact(Fact::new(
		"most_generous_allowance",
		"The most timing errors could make up (both at their largest, in opposite directions)",
		most,
		Unit::Second,
	));
	b.windows.push(TimeWindow {
		label: "When the first event could have happened".to_owned(),
		start_s: t1 - u1,
		end_s: t1 + u1,
	});
	b.windows.push(TimeWindow {
		label: "When the second event could have happened".to_owned(),
		start_s: t2 - u2,
		end_s: t2 + u2,
	});
	b.windows.push(TimeWindow {
		label: "Earliest the second event could have happened, given the first".to_owned(),
		start_s: t1 - u1 + min,
		end_s: t1 + u1 + min,
	});

	b.assume(
		None,
		"Both times are in UTC (Coordinated Universal Time), and each report is wrong by no more than the uncertainty given.",
	);
	b.assume(
		None,
		"The two timing errors are independent: the usual allowance combines them in quadrature, and the best case, used to decide between Breaks and Can't tell, allows them to add in the direction most favourable to the reports.",
	);
	b.assume(
		Some("min_gap"),
		&format!(
			"The second event cannot happen sooner than {} after the first.",
			duration(min)
		),
	);

	b.difficulty(
		"The reports are close together",
		"The nearer the two reports are to each other, compared with the time the events need, the less room there is for both to be right.",
		(shortfall / usual.max(1e-9)).clamp(0.1, 3.0),
	);
	b.difficulty(
		"How exact the times are",
		"A time only known to the minute leaves a minute of room either way, which can hide a mismatch or wrongly excuse one.",
		(usual / min.max(1.0)).clamp(0.05, 2.0),
	);

	let summary = move |verdict: Verdict, _m: &[Margin]| {
		let order = if gap < 0.0 {
			format!(
				"The second time is reported {} before the first. ",
				duration(-gap)
			)
		} else {
			String::new()
		};
		let leave = format!(
			"{order}The reports leave {} between the events and the second needs at least {} after the first",
			duration(gap),
			duration(min),
		);
		match verdict {
			Verdict::Holds if shortfall <= 0.0 => {
				format!(
					"{leave}: there is {} to spare, so the two times fit without any timing error to explain.",
					duration(gap - min)
				)
			}
			Verdict::Holds | Verdict::Strained => {
				format!(
					"{leave}: they fall short by {}, which timing errors can make up (the usual allowance is {}){}.",
					duration(shortfall),
					duration(usual),
					if verdict == Verdict::Strained {
						", but it uses most of that allowance"
					} else {
						""
					}
				)
			}
			Verdict::CantTell => {
				format!(
					"{leave}: they fall short by {}, more than the usual allowance of {} but within the most the timing errors could make up ({}), so the combined corrections would need to cover the shortfall.",
					duration(shortfall),
					duration(usual),
					duration(most)
				)
			}
			Verdict::Breaks => {
				format!(
					"{leave}: they fall short by {}, and even if both times were wrong by the most they could be ({} together) they could not both be right.",
					duration(shortfall),
					duration(most)
				)
			}
		}
	};
	Ok(b.finish(summary, limits, r))
}
