//! `plumb`: test accounts of real events against physics, terrain and satellite records.
//!
//! Every command prints the same JSON with `--json` that the matching MCP tool returns, so
//! anything an agent did can be reproduced by hand.

mod evidence;
mod library;
mod mcp;
mod render;

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::Context;
use anyhow::Result;
use clap::Parser;
use clap::Subcommand;
use library::Library;
use plumb_core::model::Comparison;
use plumb_core::model::Declared;
use plumb_core::model::Grade;
use plumb_core::model::Stylise;
use plumb_core::model::Verdict;
use serde::Serialize;

#[derive(Parser)]
#[command(
	name = "plumb",
	version,
	about = "Test accounts of real events against physics, terrain and satellites."
)]
struct Cli {
	/// Directory of cases (default: `$PLUMB_CASES`, then the nearest `cases/` above here).
	#[arg(long, global = true, env = library::CASES_ENV)]
	cases: Option<PathBuf>,
	/// Print contract JSON instead of text.
	#[arg(long, global = true)]
	json: bool,
	#[command(subcommand)]
	command: Command,
}

#[derive(Subcommand)]
enum Command {
	/// List or open cases.
	Case {
		#[command(subcommand)]
		command: CaseCommand,
	},
	/// Test an account: a JSON file or `<case>/<account>`.
	Test {
		/// The account.
		account: String,
	},
	/// Rank accounts of a case by how much evidence contradicts them.
	Compare {
		/// Case id.
		case: String,
		/// Accounts to include (files or `<case>/<account>`); all of the case's by default.
		accounts: Vec<String>,
	},
	/// Periods of a case no observation covers.
	Gaps {
		/// Case id.
		case: String,
	},
	/// Print the reenactment scene for an account.
	Scene {
		/// The account.
		account: String,
	},
	/// Render an account as a watermarked reenactment MP4.
	Render {
		/// The account.
		account: String,
		/// Output path.
		#[arg(short, long, default_value = "reenactment.mp4")]
		output: PathBuf,
		/// Restyle with a video model (changes the look, never the content).
		#[arg(long, requires = "provider")]
		style: Option<String>,
		/// Video-model provider for --style.
		#[arg(long)]
		provider: Option<String>,
	},
	/// Add evidence to a case.
	Evidence {
		#[command(subcommand)]
		command: EvidenceCommand,
	},
	/// Serve every command as MCP tools over stdio, for AI agents.
	Mcp {
		/// Platform API to send evidence to instead of the local case.
		#[arg(long, env = "PLUMB_API")]
		api: Option<String>,
	},
}

#[derive(Subcommand)]
enum CaseCommand {
	/// Every case with its accounts.
	List,
	/// One case in full.
	Open {
		/// Case id.
		case: String,
	},
}

#[derive(Subcommand)]
enum EvidenceCommand {
	/// Add a file: stored by its SHA-256 locally, or uploaded with --api.
	Add {
		/// The file.
		file: PathBuf,
		/// Case id.
		#[arg(long)]
		case: String,
		/// What the file shows, in the uploader's words.
		#[arg(long)]
		description: Option<String>,
		/// Where it was found, for posts and articles.
		#[arg(long)]
		source_url: Option<String>,
		/// Platform API base URL.
		#[arg(long, env = "PLUMB_API")]
		api: Option<String>,
	},
}

fn main() -> ExitCode {
	let cli = Cli::parse();
	match run(cli) {
		Ok(()) => ExitCode::SUCCESS,
		Err(error) => {
			eprintln!("plumb: {error:#}");
			ExitCode::FAILURE
		}
	}
}

fn print<T: Serialize>(json: bool, value: &T, text: impl FnOnce(&T) -> String) -> Result<()> {
	if json {
		println!("{}", serde_json::to_string_pretty(value)?);
	} else {
		println!("{}", text(value));
	}
	Ok(())
}

fn run(cli: Cli) -> Result<()> {
	let library = Library::discover(cli.cases)?;
	let json = cli.json;
	match cli.command {
		Command::Case { command } => case_command(&library, json, command),
		Command::Test { account } => {
			print(
				json,
				&library.test(&library.account(&account)?)?,
				describe_verdict,
			)
		}
		Command::Compare { case, accounts } => {
			let accounts = accounts
				.iter()
				.map(|spec| library.account(spec))
				.collect::<Result<Vec<_>>>()?;
			print(
				json,
				&library.compare(&case, accounts)?,
				describe_comparison,
			)
		}
		Command::Gaps { case } => {
			let clock = plumb_core::text::Clock::new(&library.case(&case)?.case.time_zone);
			print(json, &library.gaps(&case)?, |gaps| {
				describe_gaps(&clock, gaps)
			})
		}
		Command::Scene { account } => {
			let scene = library.scene(&library.account(&account)?)?;
			println!("{}", serde_json::to_string_pretty(&scene)?);
			Ok(())
		}
		Command::Render {
			account,
			output,
			style,
			provider,
		} => {
			let scene = library.scene(&library.account(&account)?)?;
			let stylise = style.map(|style| {
				Stylise {
					provider: provider.unwrap_or_default(),
					style,
				}
			});
			let path = render::render(library.root(), scene, &output, stylise)?;
			print(json, &serde_json::json!({ "output": path }), |_| {
				format!("Rendered {}", path.display())
			})
		}
		Command::Evidence { command } => evidence_command(&library, json, command),
		Command::Mcp { api } => {
			tokio::runtime::Runtime::new()
				.context("cannot start the async runtime")?
				.block_on(mcp::serve(library, api))
		}
	}
}

fn case_command(library: &Library, json: bool, command: CaseCommand) -> Result<()> {
	match command {
		CaseCommand::List => {
			print(json, &library.list()?, |cases| {
				cases
					.iter()
					.map(|case| {
						let accounts: Vec<String> = case
							.accounts
							.iter()
							.map(|a| format!("  {}/{}  {}", case.id, a.id, a.title))
							.collect();
						format!(
							"{}  {} ({}, {} claims)\n{}",
							case.id,
							case.title,
							case.place_name,
							case.claims,
							accounts.join("\n")
						)
					})
					.collect::<Vec<_>>()
					.join("\n\n")
			})
		}
		CaseCommand::Open { case } => {
			print(json, &library.case(&case)?.case, |case| {
				let claims: Vec<String> = case
					.claims
					.iter()
					.map(|c| format!("  {:<18} {}", c.id, c.statement))
					.collect();
				format!(
					"{} · {}\n{}\n\nClaims\n{}",
					case.title,
					case.place_name,
					case.disclaimer.clone().unwrap_or_default(),
					claims.join("\n")
				)
			})
		}
	}
}

fn evidence_command(library: &Library, json: bool, command: EvidenceCommand) -> Result<()> {
	let EvidenceCommand::Add {
		file,
		case,
		description,
		source_url,
		api,
	} = command;
	let declared = Declared {
		description,
		source_url,
		..Declared::default()
	};
	let record = match api {
		Some(api) => evidence::upload(&api, &case, &file, &declared)?,
		None => library.add_evidence(&case, &file, declared)?,
	};
	print(json, &record, |record| {
		let rungs: Vec<String> = record
			.provenance
			.iter()
			.map(|r| format!("  {:?}: {:?}. {}", r.rung, r.status, r.note))
			.collect();
		let duplicate = record
			.duplicate_of
			.as_ref()
			.map(|d| format!("\nAlready in the case as {d}."))
			.unwrap_or_default();
		format!(
			"{} ({}, {} bytes){duplicate}\n{}",
			record.sha256,
			record.media_type,
			record.bytes,
			rungs.join("\n")
		)
	})
}

fn describe_gaps(clock: &plumb_core::text::Clock, gaps: &[plumb_core::model::BlindSpot]) -> String {
	if gaps.is_empty() {
		return "Every moment of the case window is covered by an observation.".to_owned();
	}
	gaps.iter()
		.map(|gap| {
			format!(
				"{} → {}  {}",
				clock.moment(gap.range.start),
				clock.moment(gap.range.end),
				gap.note
			)
		})
		.collect::<Vec<_>>()
		.join("\n")
}

fn badge(grade: Grade) -> &'static str {
	match grade {
		Grade::Holds => "HOLDS",
		Grade::Strained => "STRAINED",
		Grade::Breaks => "BREAKS",
		Grade::Unverifiable => "UNVERIFIABLE",
	}
}

fn describe_verdict(verdict: &Verdict) -> String {
	let mut lines = vec![
		format!("{}  {}", badge(verdict.grade), verdict.headline),
		String::new(),
	];
	for check in &verdict.checks {
		lines.push(format!("  {:<12} {}", badge(check.grade), check.finding));
	}
	if !verdict.assumptions.is_empty() {
		lines.push(String::new());
		lines.push("Assuming".to_owned());
		lines.extend(verdict.assumptions.iter().map(|a| format!("  · {a}")));
	}
	if !verdict.blind_spots.is_empty() {
		lines.push(String::new());
		lines.push(format!(
			"{} blind spots: run `plumb gaps {}`",
			verdict.blind_spots.len(),
			verdict.case_id
		));
	}
	lines.push(String::new());
	lines.push(format!(
		"engine {} · contract {}",
		verdict.engine, verdict.contract
	));
	lines.join("\n")
}

fn describe_comparison(comparison: &Comparison) -> String {
	comparison
		.ranking
		.iter()
		.enumerate()
		.map(|(i, row)| {
			let count = |g: Grade| row.counts.get(&g).copied().unwrap_or(0);
			format!(
				"{}. {:<12} {}  ({} breaks, {} strained, {} hold)",
				i + 1,
				badge(row.grade),
				row.title,
				count(Grade::Breaks),
				count(Grade::Strained),
				count(Grade::Holds)
			)
		})
		.collect::<Vec<_>>()
		.join("\n")
}
