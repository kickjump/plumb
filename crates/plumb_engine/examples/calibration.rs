//! Prints the calibration table: every case, its source and the verdict.
//!
//! Run it with `cargo run --release -p plumb_engine --example calibration`.
#![allow(clippy::print_stdout)]

use plumb_engine::calibration::cases;

fn main() {
	println!("| Case | Instrument | Expected | Verdict | Source |");
	println!("|---|---|---|---|---|");
	let mut failed = 0;
	for c in cases() {
		let done = c.check().expect("calibration inputs");
		if !done.passed {
			failed += 1;
		}
		println!(
			"| {} {} | {} | {} | {}{} | {} ({}) |",
			c.id,
			c.title,
			c.instrument,
			c.expect.label(),
			done.finding.verdict.label(),
			if done.passed { "" } else { " ← UNEXPECTED" },
			c.source.label,
			c.source.url.as_deref().unwrap_or("no link")
		);
		if std::env::var("PLUMB_VERBOSE").is_ok() {
			println!("    {}", done.finding.summary);
		}
	}
	println!("\n{failed} unexpected");
}
