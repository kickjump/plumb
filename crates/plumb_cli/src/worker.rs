//! Runs engine work in a subprocess so a deadline can stop an in-progress solve.

use std::process::Stdio;
use std::time::Duration;

use rmcp::RoleServer;
use rmcp::model::CallToolResult;
use rmcp::service::RequestContext;
use serde::Deserialize;
use serde::Serialize;
use tokio::io::AsyncBufReadExt as _;
use tokio::io::AsyncReadExt as _;
use tokio::io::AsyncWriteExt as _;
use tokio::io::BufReader;
use tokio::process::Command;
use tokio::sync::Semaphore;

use crate::error::CliError;
use crate::error::Result;
use crate::format;
use crate::mcp::structured_text_result;
use crate::mcp::tool_error;
use crate::ops;

const DEADLINE: Duration = Duration::from_secs(15);
const MAX_JOB_BYTES: usize = 6 * ops::MAX_CASE_BYTES + 1024;
const MAX_RESULT_BYTES: usize = 8 * 1024 * 1024;
const WIRE_HEADER: &[u8] = concat!("plumb-engine/1 ", env!("CARGO_PKG_VERSION"), "\n").as_bytes();
const PROTOCOL_ERROR: i32 = 65;
const PARENT_CLOSED: i32 = 74;
const TIMED_OUT: i32 = 124;
const TIMEOUT_ERROR: CliError =
	CliError::EngineJob("engine evaluation timed out (15-second limit)");

pub(crate) struct EngineWorkers(Semaphore);

impl EngineWorkers {
	pub(crate) const fn new() -> Self {
		Self(Semaphore::const_new(2))
	}

	pub(crate) async fn run(
		&self,
		job: EngineJob,
		context: &RequestContext<RoleServer>,
	) -> Result<CallToolResult> {
		if context.ct.is_cancelled() {
			return Err(CliError::Cancelled);
		}
		job.check_inline_size()?;
		let _permit = self
			.0
			.try_acquire()
			.map_err(|_| CliError::EngineJob("engine busy (two evaluations already running)"))?;
		let payload = serde_json::to_vec(&job)?;
		if payload.len() > MAX_JOB_BYTES {
			return Err(CliError::EngineJob(
				"engine request exceeds the input limit",
			));
		}
		let executable = std::env::current_exe()
			.map_err(|error| CliError::EngineWorkerIo("executable lookup", error.kind()))?;
		let mut child = Command::new(executable)
			.arg("engine-worker")
			.env_clear()
			.stdin(Stdio::piped())
			.stdout(Stdio::piped())
			.stderr(Stdio::null())
			.kill_on_drop(true)
			.spawn()
			.map_err(|error| CliError::EngineWorkerIo("start", error.kind()))?;
		let mut input = child
			.stdin
			.take()
			.ok_or(CliError::EngineJob("engine worker has no input pipe"))?;
		let output = child
			.stdout
			.take()
			.ok_or(CliError::EngineJob("engine worker has no output pipe"))?;

		// The worker watches this pipe for EOF after it reads the frame.
		let exchange = async {
			let write = async {
				input.write_all(WIRE_HEADER).await?;
				input.write_all(&payload).await?;
				input.write_all(b"\n").await
			};
			write
				.await
				.map_err(|error| CliError::EngineWorkerIo("write job", error.kind()))?;
			let mut bytes = Vec::new();
			output
				.take(MAX_RESULT_BYTES as u64 + 1)
				.read_to_end(&mut bytes)
				.await
				.map_err(|error| CliError::EngineWorkerIo("read result", error.kind()))?;
			if bytes.len() > MAX_RESULT_BYTES {
				return Err(CliError::EngineJob(
					"engine result exceeds the output limit",
				));
			}
			let status = child
				.wait()
				.await
				.map_err(|error| CliError::EngineWorkerIo("wait", error.kind()))?;
			match status.code() {
				Some(TIMED_OUT) => return Err(TIMEOUT_ERROR),
				Some(PROTOCOL_ERROR) => {
					return Err(CliError::EngineJob(
						"engine worker protocol or version mismatch",
					));
				}
				_ if !status.success() => return Err(CliError::EngineWorkerExit(status)),
				_ => {}
			}
			serde_json::from_slice(&bytes)
				.map_err(|_| CliError::EngineJob("engine worker returned an invalid result"))
		};
		let result = tokio::select! {
			biased;
			() = context.ct.cancelled() => Err(CliError::Cancelled),
			result = tokio::time::timeout(DEADLINE, exchange) => {
				result.unwrap_or(Err(TIMEOUT_ERROR))
			}
		};
		if result.is_err() {
			// Reap the worker before giving another request its slot.
			child
				.kill()
				.await
				.map_err(|error| CliError::EngineWorkerIo("stop", error.kind()))?;
		}
		result
	}
}

#[derive(Serialize, Deserialize)]
pub(crate) enum EngineJob {
	Evaluate(ops::EvaluateInput),
	BreakPoint(ops::BreakPointInput),
	Robustness(ops::RobustnessInput),
	ValidateCase(ops::InlineCaseInput),
	EvaluateCase(ops::InlineCaseInput),
	CreateSkeleton(ops::CreateCaseSkeletonInput),
}

impl EngineJob {
	fn check_inline_size(&self) -> Result<()> {
		if let Self::ValidateCase(input) | Self::EvaluateCase(input) = self
			&& input.json.len() > ops::MAX_CASE_BYTES
		{
			return Err(plumb_shared::validation::InvalidField::new(
				"json",
				"case JSON exceeds 256 KiB",
			)
			.into());
		}
		Ok(())
	}

	fn execute(self) -> std::result::Result<CallToolResult, rmcp::ErrorData> {
		match self {
			Self::Evaluate(input) => {
				render(ops::evaluate_instrument(&input), format::instrument_finding)
			}
			Self::BreakPoint(input) => render(ops::find_break_point(&input), format::break_point),
			Self::Robustness(input) => render(ops::estimate_robustness(&input), format::robustness),
			Self::ValidateCase(input) => {
				render(Ok(ops::validate_case(&input.json)), format::validate_case)
			}
			Self::EvaluateCase(input) => {
				render(ops::evaluate_case(&input.json), format::evaluate_case)
			}
			Self::CreateSkeleton(input) => {
				render(ops::create_case_skeleton(&input), format::case_skeleton)
			}
		}
	}
}

fn render<T: Serialize>(
	result: Result<T>,
	text: impl FnOnce(&T) -> String,
) -> std::result::Result<CallToolResult, rmcp::ErrorData> {
	match result {
		Ok(value) => structured_text_result(&value, text(&value)),
		Err(error) => Ok(tool_error(&error)),
	}
}

pub(crate) async fn run() -> ! {
	let status = tokio::time::timeout(DEADLINE, run_job())
		.await
		.unwrap_or(TIMED_OUT);
	// Runtime shutdown would wait for the blocking engine or the pending pipe read.
	std::process::exit(status);
}

async fn run_job() -> i32 {
	let mut input = BufReader::new(tokio::io::stdin());
	let mut header = [0; WIRE_HEADER.len()];
	if input.read_exact(&mut header).await.is_err() || header.as_slice() != WIRE_HEADER {
		return PROTOCOL_ERROR;
	}
	let mut frame = Vec::new();
	if (&mut input)
		.take(MAX_JOB_BYTES as u64 + 1)
		.read_until(b'\n', &mut frame)
		.await
		.is_err()
		|| frame.pop() != Some(b'\n')
	{
		return PROTOCOL_ERROR;
	}
	let Ok(job) = serde_json::from_slice::<EngineJob>(&frame) else {
		return PROTOCOL_ERROR;
	};

	let mut trailing = [0_u8];
	tokio::select! {
		biased;
		event = input.read(&mut trailing) => {
			if matches!(event, Ok(0)) { PARENT_CLOSED } else { PROTOCOL_ERROR }
		}
		status = run_and_write(job) => status,
	}
}

async fn run_and_write(job: EngineJob) -> i32 {
	let result = tokio::task::spawn_blocking(move || {
		let result = job.execute().ok()?;
		serde_json::to_vec(&result).ok()
	})
	.await;
	let Ok(Some(bytes)) = result else {
		return 1;
	};
	let mut output = tokio::io::stdout();
	if output.write_all(&bytes).await.is_err() || output.flush().await.is_err() {
		return 1;
	}
	0
}
