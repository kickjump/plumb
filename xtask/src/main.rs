//! Project tasks for Plumb, run with `cargo xtask <task>`.

mod assets;
mod atlas;
mod atlas_context;
mod lk;

use std::process::ExitCode;

const USAGE: &str = "\
usage: cargo xtask <task>

tasks:
    assets    Fetch and prepare the globe's base imagery
    atlas     Ingest, inspect, and export Plumb atlas map data
    lk        Run the pinned LeptosKit CLI
";

/// A task chosen from the command line.
#[derive(Debug, PartialEq, Eq)]
enum Task {
	/// Fetches and prepares the globe's base imagery.
	Assets(Vec<String>),
	/// Operates the Plumb atlas store (ingest, coverage, export, tiles).
	Atlas(Vec<String>),
	/// Runs the pinned `LeptosKit` CLI.
	Lk(Vec<String>),
	/// Prints the usage text.
	Help,
	/// A name that matches no task.
	Unknown(String),
}

fn main() -> ExitCode {
	let args: Vec<String> = std::env::args().skip(1).collect();

	match parse(&args) {
		Task::Assets(rest) => assets::run(&rest),
		Task::Atlas(rest) => atlas::run(&rest),
		Task::Lk(rest) => lk::run(&rest),
		Task::Help => {
			print!("{USAGE}");
			ExitCode::SUCCESS
		}
		Task::Unknown(name) => {
			eprintln!("unknown task: {name}");
			eprint!("{USAGE}");
			ExitCode::from(2)
		}
	}
}

/// Resolves a task name and its arguments from `args`, which excludes the binary name.
fn parse(args: &[String]) -> Task {
	let Some((name, rest)) = args.split_first() else {
		return Task::Help;
	};

	match name.as_str() {
		"assets" => Task::Assets(rest.to_vec()),
		"atlas" => Task::Atlas(rest.to_vec()),
		"lk" => Task::Lk(rest.to_vec()),
		"help" | "--help" | "-h" => Task::Help,
		other => Task::Unknown(other.to_owned()),
	}
}

#[cfg(test)]
mod tests {
	use super::Task;
	use super::parse;

	fn args(values: &[&str]) -> Vec<String> {
		values.iter().map(|value| (*value).to_owned()).collect()
	}

	#[test]
	fn assets_receives_the_remaining_arguments() {
		assert_eq!(
			parse(&args(&["assets", "--force"])),
			Task::Assets(args(&["--force"]))
		);
	}

	#[test]
	fn atlas_receives_the_remaining_arguments() {
		assert_eq!(
			parse(&args(&["atlas", "coverage"])),
			Task::Atlas(args(&["coverage"]))
		);
	}

	#[test]
	fn lk_receives_the_remaining_arguments() {
		assert_eq!(
			parse(&args(&["lk", "new", "app"])),
			Task::Lk(args(&["new", "app"]))
		);
	}

	#[test]
	fn help_names_all_print_the_usage() {
		assert_eq!(parse(&args(&["help"])), Task::Help);
		assert_eq!(parse(&args(&["--help"])), Task::Help);
		assert_eq!(parse(&args(&["-h"])), Task::Help);
	}

	#[test]
	fn no_argument_prints_the_usage() {
		assert_eq!(parse(&[]), Task::Help);
	}

	#[test]
	fn other_names_are_unknown() {
		assert_eq!(parse(&args(&["bogus"])), Task::Unknown("bogus".to_owned()));
	}
}
