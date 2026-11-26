//! # `plumb_engine`
//!
//! The physics behind Plumb's verdicts. Plumb takes something reported about the real
//! world and tests each claim in it against physics. This crate does the testing.
//!
//! The engine never says "true" or "false". A [`Finding`] says a claim is *consistent* or
//! *inconsistent* **under stated assumptions**, and shows those assumptions so a person
//! can change them.
//!
//! ## The pieces
//!
//! * An [`InstrumentSpec`] (from [`describe`] or [`catalogue`]) says what one physical check
//!   asks, which [`InputSpec`]s it needs, and what its model leaves out.
//! * [`evaluate`] runs an instrument on [`Inputs`] and returns a [`Finding`]: a [`Verdict`]
//!   (Holds, Strained, Breaks, Can't tell), a plain sentence, [`Margin`]s, [`Difficulty`]s,
//!   facts, assumptions, and [`Geometry`] for the globe. The one rule that turns margins into a
//!   verdict is [`judge`].
//! * [`break_point`] finds, for one input, the value at which the verdict changes, and how far
//!   that is from the reported value and from the edge of the plausible range. This is the
//!   engine behind "try to break it".
//! * [`robustness`] samples the inputs left open across their plausible ranges with a seeded
//!   generator and reports the share of samples under which the check holds. It says how much
//!   room the physics leaves, counts every draw in the denominator, says that inputs were drawn
//!   independently unless the request groups inputs that come from one event, and is **not** the
//!   probability that anything happened.
//! * The instruments for events on the ground take numbers a map service supplies and do no
//!   geometry of their own: `route.time` (could a route of this length be covered in this time),
//!   `flow.capacity` (how many vehicles or people can pass a road or exit), `sight.obstruction`
//!   (is the line between two points blocked by something in between) and `timeline.order` (can two
//!   reported times both be right).
//! * [`vehicles`] holds data presets (Starship with Super Heavy, Falcon 9 Block 5, Saturn V),
//!   each number a sourced range.
//!
//! The crate is pure: no I/O, no clock, no threads, no random-number dependency. All
//! transcendental maths goes through `libm`, so results are bit-for-bit identical on every
//! platform, including WebAssembly.
//!
//! Inputs are SI (angles in radians); geometry is in degrees, metres and seconds.

// Physics code follows the single-letter symbols of its sources (r, v, t, m, h, p, a, e), so
// this lint would only push the code away from the equations it cites.
#![allow(
	clippy::many_single_char_names,
	// Instruments are long, linear "gather the numbers, then describe them" functions.
	clippy::too_many_lines,
	// Exact float comparisons here are deliberate (bisection termination, table lookups).
	clippy::float_cmp,
	// `0.5 * (a + b)` cannot overflow for the magnitudes in this crate.
	clippy::manual_midpoint,
	// Building a sentence piece by piece reads better than one giant format string.
	clippy::format_push_string
)]

pub mod analysis;
pub mod atmosphere;
pub mod calibration;
pub mod error;
pub mod finding;
pub mod geo;
pub mod input;
pub mod instrument;
pub mod instruments;
pub mod math;
pub mod rng;
pub mod unit;
pub mod vehicles;

pub use analysis::BreakGoal;
pub use analysis::BreakPoint;
pub use analysis::BreakPointRequest;
pub use analysis::BreakSearch;
pub use analysis::Crossing;
pub use analysis::Robustness;
pub use analysis::RobustnessRequest;
pub use analysis::SearchCoverage;
pub use analysis::break_point;
pub use analysis::break_point_search;
pub use analysis::robustness;
pub use error::EngineError;
pub use finding::Assumption;
pub use finding::Difficulty;
pub use finding::Fact;
pub use finding::Finding;
pub use finding::Margin;
pub use finding::STRAINED_FROM;
pub use finding::TimeWindow;
pub use finding::Verdict;
pub use finding::judge;
pub use geo::GeoPoint;
pub use geo::Geometry;
pub use input::InputRole;
pub use input::InputSpec;
pub use input::Inputs;
pub use input::Range;
pub use input::Source;
pub use input::Span;
pub use instrument::InstrumentId;
pub use instrument::InstrumentSpec;
pub use instrument::catalogue;
pub use instrument::describe;
pub use instrument::evaluate;
