//! Plumb's engine: tests accounts of real events against physics, terrain and
//! satellite records, and produces graded, reproducible verdicts.
//!
//! The engine never decides what is true. It reports which accounts survive the
//! evidence, under which assumptions, and where nothing was observed at all.

pub mod model;
pub mod schema;

/// Version of this engine, recorded in every verdict so results can be reproduced.
pub const ENGINE_VERSION: &str = env!("CARGO_PKG_VERSION");
