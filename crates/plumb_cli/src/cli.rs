//! Command-line argument parsing and dispatch for the `plumb` binary.

use std::collections::BTreeMap;
use std::fs;
use std::io::Read as _;
use std::process::ExitCode;

use clap::Args;
use clap::Parser;
use clap::Subcommand;
use clap::ValueEnum;
use plumb_engine::BreakGoal;
use plumb_engine::Inputs;
use plumb_engine::Span;
use plumb_engine::analysis::UpstreamRequest;
use serde::Serialize;

use crate::error::CliError;
use crate::error::Result;
use crate::format;
use crate::mcp;
use crate::ops;
use crate::ops::BreakPointInput;
use crate::ops::CaseSourceInput;
use crate::ops::CreateCaseSkeletonInput;
use crate::ops::DescribeInstrumentInput;
use crate::ops::EvaluateInput;
use crate::ops::GetServerCaseInput;
use crate::ops::ListPublicCasesInput;
use crate::ops::RobustnessInput;
use crate::server::SERVER_URL_ENV;
use crate::server::ServerClient;
use crate::server::ServerConfig;

/// Top-level `plumb` command-line interface.
#[derive(Debug, Parser)]
#[command(
	name = "plumb",
	version,
	about = "Check reported claims against physics instruments, validate cases, or run the Plumb MCP server."
)]
pub struct Cli {
	/// Print JSON matching the corresponding MCP tool's structured output.
	#[arg(long, global = true)]
	pub json: bool,

	/// Optional Plumb server base URL (also read from `PLUMB_SERVER_URL`).
	/// A bearer token is read only from `PLUMB_SERVER_TOKEN`, never from a CLI flag.
	#[arg(long, global = true, env = SERVER_URL_ENV, value_name = "URL")]
	pub server: Option<String>,

	/// Command to execute.
	#[command(subcommand)]
	pub command: Command,
}

/// Top-level subcommands.
#[derive(Debug, Subcommand)]
pub enum Command {
	/// Discover and inspect physics instruments.
	#[command(alias = "instrument")]
	Instruments {
		/// Instrument subcommand.
		#[command(subcommand)]
		command: InstrumentsCommand,
	},
	/// Run physics checks: evaluate, break point, or robustness.
	Check {
		/// Check subcommand.
		#[command(subcommand)]
		command: CheckCommand,
	},
	/// Validate, evaluate, list, inspect schema, or scaffold case documents.
	#[command(alias = "case")]
	Cases {
		/// Case subcommand.
		#[command(subcommand)]
		command: CasesCommand,
	},
	/// Query a configured Plumb server (requires `--server` or `PLUMB_SERVER_URL`).
	Server {
		/// Server subcommand.
		#[command(subcommand)]
		command: ServerCommand,
	},
	/// Run the Plumb MCP server over standard input and output.
	Mcp,
}

/// Subcommands under `plumb instruments`.
#[derive(Debug, Subcommand)]
pub enum InstrumentsCommand {
	/// List all physics instruments in the engine catalogue.
	List,
	/// Describe one instrument's question, SI inputs, ranges, formulas, and limits.
	Describe {
		/// Dotted instrument ID from `plumb instruments list`.
		instrument: String,
		/// Optional vehicle preset ID to substitute documented ranges and sources.
		#[arg(long)]
		vehicle: Option<String>,
	},
}

/// Subcommands under `plumb check`.
#[derive(Debug, Subcommand)]
pub enum CheckCommand {
	/// Evaluate one instrument with SI inputs.
	Evaluate(EvaluateArgs),
	/// Find where pushing one input flips the verdict.
	BreakPoint(BreakPointArgs),
	/// Sample open inputs across their plausible ranges.
	Robustness(RobustnessArgs),
}

/// Arguments for `plumb check evaluate`.
#[derive(Debug, Args)]
pub struct EvaluateArgs {
	/// Dotted instrument ID from `plumb instruments list`.
	pub instrument: String,
	/// Input value in SI units, formatted as `key=value`. Repeat as needed.
	#[arg(short = 'i', long = "input", value_name = "KEY=VALUE")]
	pub input: Vec<String>,
	/// JSON object of SI inputs, or `@path/to/file.json` to read from a file.
	#[arg(long = "inputs-json", value_name = "JSON_OR_@FILE")]
	pub inputs_json: Option<String>,
}

/// CLI goal choices for `plumb check break-point`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum CliBreakGoal {
	/// Nearest value where the verdict becomes Breaks.
	Breaks,
	/// Nearest value where the verdict becomes Strained or worse.
	Strained,
	/// Nearest value where the verdict becomes Holds.
	Holds,
	/// Nearest value where the verdict differs from the starting verdict.
	AnyChange,
}

impl From<CliBreakGoal> for BreakGoal {
	fn from(value: CliBreakGoal) -> Self {
		match value {
			CliBreakGoal::Breaks => Self::Breaks,
			CliBreakGoal::Strained => Self::Strained,
			CliBreakGoal::Holds => Self::Holds,
			CliBreakGoal::AnyChange => Self::AnyChange,
		}
	}
}

/// Arguments for `plumb check break-point`.
#[derive(Debug, Args)]
pub struct BreakPointArgs {
	/// Dotted instrument ID from `plumb instruments list`.
	pub instrument: String,
	/// Input key to vary.
	#[arg(long)]
	pub key: String,
	/// Verdict change to look for.
	#[arg(long, value_enum, default_value_t = CliBreakGoal::Breaks)]
	pub goal: CliBreakGoal,
	/// Baseline SI input value, formatted as `key=value`. Repeat as needed.
	#[arg(short = 'i', long = "input", value_name = "KEY=VALUE")]
	pub input: Vec<String>,
	/// JSON object of baseline SI inputs, or `@path/to/file.json`.
	#[arg(long = "inputs-json", value_name = "JSON_OR_@FILE")]
	pub inputs_json: Option<String>,
	/// Optional reported SI value to measure change against.
	#[arg(long)]
	pub reported: Option<f64>,
	/// Optional plausible range `low,likely,high` in SI units.
	#[arg(long, value_name = "LOW,LIKELY,HIGH")]
	pub plausible: Option<String>,
}

/// Arguments for `plumb check robustness`.
#[derive(Debug, Args)]
pub struct RobustnessArgs {
	/// Dotted instrument ID from `plumb instruments list`.
	pub instrument: String,
	/// Fixed SI input value, formatted as `key=value`. Repeat as needed.
	#[arg(short = 'i', long = "input", value_name = "KEY=VALUE")]
	pub input: Vec<String>,
	/// JSON object of fixed SI inputs, or `@path/to/file.json`.
	#[arg(long = "inputs-json", value_name = "JSON_OR_@FILE")]
	pub inputs_json: Option<String>,
	/// Specific input keys to sample (repeatable or comma-separated).
	#[arg(long, value_delimiter = ',')]
	pub vary: Option<Vec<String>>,
	/// Replacement plausible range formatted as `key=low,likely,high`. Repeat as needed.
	#[arg(long = "range", value_name = "KEY=LOW,LIKELY,HIGH")]
	pub range: Vec<String>,
	/// Number of samples to draw (1 to 100000).
	#[arg(long, default_value_t = 1000)]
	pub samples: u32,
	/// Deterministic PRNG seed.
	#[arg(long, default_value_t = 0)]
	pub seed: u64,
	/// Optional JSON for an upstream flight request, or `@path/to/file.json`.
	#[arg(long = "upstream-json", value_name = "JSON_OR_@FILE")]
	pub upstream_json: Option<String>,
}

/// Subcommands under `plumb cases`.
#[derive(Debug, Subcommand)]
pub enum CasesCommand {
	/// Validate a case JSON file (or `-` for stdin), naming any failing field.
	Validate {
		/// Path to the case JSON file, or `-` to read from standard input.
		file: String,
	},
	/// Validate and evaluate every physics claim in a case JSON file (or `-` for stdin).
	Evaluate {
		/// Path to the case JSON file, or `-` to read from standard input.
		file: String,
	},
	/// List bundled offline cases shipped with this build.
	#[command(alias = "list")]
	Bundled,
	/// Print the case format's JSON Schema.
	Schema,
	/// Create a valid draft case skeleton to fill in.
	New(NewCaseArgs),
}

/// Arguments for `plumb cases new`.
#[derive(Debug, Args)]
pub struct NewCaseArgs {
	/// Lowercase hyphenated case slug.
	#[arg(long)]
	pub slug: Option<String>,
	/// Case display title.
	#[arg(long)]
	pub title: Option<String>,
	/// Single-line case summary.
	#[arg(long)]
	pub summary: Option<String>,
	/// Question that started the investigation.
	#[arg(long, conflicts_with = "link")]
	pub question: Option<String>,
	/// HTTP(S) link that started the investigation.
	#[arg(long, conflicts_with = "question")]
	pub link: Option<String>,
	/// Optional physics instrument ID to pre-populate the first claim.
	#[arg(long)]
	pub instrument: Option<String>,
	/// Display label for the main place.
	#[arg(long)]
	pub place: Option<String>,
	/// Main place latitude in decimal degrees (-90 to 90).
	#[arg(long)]
	pub lat: Option<f64>,
	/// Main place longitude in decimal degrees (-180 to 180).
	#[arg(long)]
	pub lon: Option<f64>,
	/// Write the skeleton `CaseDocument` JSON directly to this file.
	#[arg(short = 'o', long)]
	pub output: Option<String>,
}

/// Subcommands under `plumb server`.
#[derive(Debug, Subcommand)]
pub enum ServerCommand {
	/// List public cases from the configured Plumb server.
	ListCases {
		/// Number of rows to skip.
		#[arg(long)]
		offset: Option<u32>,
		/// Maximum rows to return (1 to 50).
		#[arg(long)]
		limit: Option<u32>,
	},
	/// Fetch one case and its server-computed findings by slug.
	GetCase {
		/// Case URL slug.
		slug: String,
	},
}

/// Parses arguments from `std::env::args_os` and runs the CLI.
pub async fn run() -> ExitCode {
	let cli = Cli::parse();
	match execute(cli).await {
		Ok(code) => code,
		Err(error) => {
			eprintln!("error: {error}");
			ExitCode::FAILURE
		}
	}
}

/// Executes a parsed [`Cli`] command.
///
/// # Errors
///
/// Returns [`CliError`] for invalid arguments, engine refusals, file I/O errors,
/// validation errors during evaluation, or server RPC errors.
pub async fn execute(cli: Cli) -> Result<ExitCode> {
	let json_mode = cli.json;
	let server_config = ServerConfig::from_optional_url(cli.server)?;

	match cli.command {
		Command::Instruments { command } => execute_instruments(command, json_mode),
		Command::Check { command } => execute_check(command, json_mode),
		Command::Cases { command } => execute_cases(command, json_mode),
		Command::Server { command } => execute_server(command, server_config, json_mode).await,
		Command::Mcp => {
			mcp::serve_stdio(server_config).await?;
			Ok(ExitCode::SUCCESS)
		}
	}
}

fn execute_instruments(command: InstrumentsCommand, json_mode: bool) -> Result<ExitCode> {
	match command {
		InstrumentsCommand::List => {
			let output = ops::list_instruments();
			emit(json_mode, &output, || format::instrument_list(&output))?;
		}
		InstrumentsCommand::Describe {
			instrument,
			vehicle,
		} => {
			let id = ops::parse_instrument_id(&instrument)?;
			let output = ops::describe_instrument(&DescribeInstrumentInput {
				instrument: id,
				vehicle,
			})?;
			emit(json_mode, &output, || format::instrument_detail(&output))?;
		}
	}
	Ok(ExitCode::SUCCESS)
}

fn execute_check(command: CheckCommand, json_mode: bool) -> Result<ExitCode> {
	match command {
		CheckCommand::Evaluate(args) => {
			let id = ops::parse_instrument_id(&args.instrument)?;
			let inputs = parse_inputs(args.inputs_json.as_deref(), &args.input)?;
			let output = ops::evaluate_instrument(&EvaluateInput {
				instrument: id,
				inputs,
			})?;
			emit(json_mode, &output, || format::finding(&output))?;
		}
		CheckCommand::BreakPoint(args) => {
			let id = ops::parse_instrument_id(&args.instrument)?;
			let inputs = parse_inputs(args.inputs_json.as_deref(), &args.input)?;
			let plausible = args.plausible.as_deref().map(parse_span).transpose()?;
			let output = ops::find_break_point(&BreakPointInput {
				instrument: id,
				inputs,
				key: args.key,
				goal: args.goal.into(),
				reported: args.reported,
				plausible,
			})?;
			emit(json_mode, &output, || format::break_point(&output))?;
		}
		CheckCommand::Robustness(args) => {
			let id = ops::parse_instrument_id(&args.instrument)?;
			let inputs = parse_inputs(args.inputs_json.as_deref(), &args.input)?;
			let ranges = parse_ranges(&args.range)?;
			let upstream = args
				.upstream_json
				.as_deref()
				.map(parse_json_or_file::<UpstreamRequest>)
				.transpose()?;
			let output = ops::estimate_robustness(&RobustnessInput {
				instrument: id,
				inputs,
				vary: args.vary,
				ranges,
				samples: args.samples,
				seed: args.seed,
				upstream,
			})?;
			emit(json_mode, &output, || format::robustness(&output))?;
		}
	}
	Ok(ExitCode::SUCCESS)
}

fn execute_cases(command: CasesCommand, json_mode: bool) -> Result<ExitCode> {
	match command {
		CasesCommand::Validate { file } => {
			let source = case_source_from_arg(&file)?;
			let output = ops::validate_case(&source)?;
			emit(json_mode, &output, || format::validate_case(&output))?;
			if !output.valid {
				return Ok(ExitCode::FAILURE);
			}
		}
		CasesCommand::Evaluate { file } => {
			let source = case_source_from_arg(&file)?;
			let output = ops::evaluate_case(&source)?;
			emit(json_mode, &output, || format::evaluate_case(&output))?;
		}
		CasesCommand::Bundled => {
			let output = ops::list_bundled_cases()?;
			emit(json_mode, &output, || format::bundled_cases(&output))?;
		}
		CasesCommand::Schema => {
			let output = ops::get_case_schema();
			emit(json_mode, &output, || format::case_schema(&output))?;
		}
		CasesCommand::New(args) => {
			let instrument = args
				.instrument
				.as_deref()
				.map(ops::parse_instrument_id)
				.transpose()?;
			let output = ops::create_case_skeleton(&CreateCaseSkeletonInput {
				slug: args.slug,
				title: args.title,
				summary: args.summary,
				question: args.question,
				link: args.link,
				instrument,
				place_label: args.place,
				lat_deg: args.lat,
				lon_deg: args.lon,
			})?;
			if let Some(path) = args.output {
				let serialized = serde_json::to_string_pretty(&output.document)?;
				fs::write(&path, format!("{serialized}\n")).map_err(|source| {
					CliError::Io {
						path: path.clone(),
						source,
					}
				})?;
				if json_mode {
					println!("{}", serde_json::to_string_pretty(&output)?);
				} else {
					println!("Wrote draft case skeleton to {path}");
				}
			} else {
				emit(json_mode, &output, || format::case_skeleton(&output))?;
			}
		}
	}
	Ok(ExitCode::SUCCESS)
}

async fn execute_server(
	command: ServerCommand,
	server_config: Option<ServerConfig>,
	json_mode: bool,
) -> Result<ExitCode> {
	let config = server_config.ok_or(CliError::ServerNotConfigured)?;
	let client = ServerClient::new(config)?;
	match command {
		ServerCommand::ListCases { offset, limit } => {
			let page =
				ops::list_public_cases(&client, &ListPublicCasesInput { offset, limit }).await?;
			emit(json_mode, &page, || format::server_case_list(&page))?;
		}
		ServerCommand::GetCase { slug } => {
			let detail = ops::get_server_case(&client, &GetServerCaseInput { slug }).await?;
			emit(json_mode, &detail, || format::server_case_detail(&detail))?;
		}
	}
	Ok(ExitCode::SUCCESS)
}

fn emit<T: Serialize>(
	json_mode: bool,
	value: &T,
	render_text: impl FnOnce() -> String,
) -> Result<()> {
	if json_mode {
		println!("{}", serde_json::to_string_pretty(value)?);
	} else {
		println!("{}", render_text());
	}
	Ok(())
}

fn case_source_from_arg(file: &str) -> Result<CaseSourceInput> {
	if file == "-" {
		let mut buf = String::new();
		std::io::stdin()
			.read_to_string(&mut buf)
			.map_err(|source| {
				CliError::Io {
					path: "-".to_owned(),
					source,
				}
			})?;
		Ok(CaseSourceInput {
			path: None,
			json: Some(buf),
		})
	} else {
		Ok(CaseSourceInput {
			path: Some(file.to_owned()),
			json: None,
		})
	}
}

fn parse_inputs(inputs_json: Option<&str>, pairs: &[String]) -> Result<Inputs> {
	let mut inputs = match inputs_json {
		Some(raw) => parse_json_or_file::<Inputs>(raw)?,
		None => Inputs::new(),
	};
	for pair in pairs {
		let (key, value_str) = pair.split_once('=').ok_or_else(|| {
			CliError::InvalidArgument(format!("expected KEY=VALUE for --input, got \"{pair}\""))
		})?;
		let key = key.trim();
		if key.is_empty() {
			return Err(CliError::InvalidArgument(format!(
				"empty input key in \"{pair}\""
			)));
		}
		let value: f64 = value_str.trim().parse().map_err(|error| {
			CliError::InvalidArgument(format!(
				"invalid numeric value for input \"{key}\": {error}"
			))
		})?;
		inputs.set(key, value);
	}
	Ok(inputs)
}

fn parse_span(raw: &str) -> Result<Span> {
	let parts: Vec<&str> = raw.split(',').collect();
	if parts.len() != 3 {
		return Err(CliError::InvalidArgument(format!(
			"expected LOW,LIKELY,HIGH span, got \"{raw}\""
		)));
	}
	let parse_num = |idx: usize, label: &str| -> Result<f64> {
		parts[idx].trim().parse().map_err(|error| {
			CliError::InvalidArgument(format!("invalid {label} value in span \"{raw}\": {error}"))
		})
	};
	Ok(Span::new(
		parse_num(0, "low")?,
		parse_num(1, "likely")?,
		parse_num(2, "high")?,
	))
}

fn parse_ranges(entries: &[String]) -> Result<BTreeMap<String, Span>> {
	let mut ranges = BTreeMap::new();
	for entry in entries {
		let (key, span_raw) = entry.split_once('=').ok_or_else(|| {
			CliError::InvalidArgument(format!(
				"expected KEY=LOW,LIKELY,HIGH for --range, got \"{entry}\""
			))
		})?;
		let key = key.trim();
		if key.is_empty() {
			return Err(CliError::InvalidArgument(format!(
				"empty key in --range \"{entry}\""
			)));
		}
		ranges.insert(key.to_owned(), parse_span(span_raw)?);
	}
	Ok(ranges)
}

fn parse_json_or_file<T: serde::de::DeserializeOwned>(raw: &str) -> Result<T> {
	let content = if let Some(path) = raw.strip_prefix('@') {
		fs::read_to_string(path).map_err(|source| {
			CliError::Io {
				path: path.to_owned(),
				source,
			}
		})?
	} else {
		raw.to_owned()
	};
	Ok(serde_json::from_str(&content)?)
}
