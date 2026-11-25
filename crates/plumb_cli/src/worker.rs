//! Runs engine work in a subprocess so a deadline can stop an in-progress solve.

use std::io::Read as _;
use std::process::ExitCode;
use std::process::Stdio;
use std::time::Duration;

use rmcp::RoleServer;
use rmcp::model::CallToolResult;
use rmcp::service::RequestContext;
use serde::Deserialize;
use serde::Serialize;
use tokio::io::AsyncReadExt as _;
use tokio::io::AsyncWriteExt as _;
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
const WORKER_ERROR: CliError = CliError::EngineJob("engine worker failed");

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
		self.run_with_deadline(job, context.ct.cancelled(), DEADLINE)
			.await
	}

	async fn run_with_deadline(
		&self,
		job: EngineJob,
		cancelled: impl Future<Output = ()>,
		deadline: Duration,
	) -> Result<CallToolResult> {
		tokio::pin!(cancelled);
		tokio::select! {
			biased;
			() = &mut cancelled => return Err(CliError::Cancelled),
			() = std::future::ready(()) => {}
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
		let executable = std::env::current_exe().map_err(|_| WORKER_ERROR)?;
		let mut child = Command::new(executable)
			.arg("engine-worker")
			.env_clear()
			.stdin(Stdio::piped())
			.stdout(Stdio::piped())
			.stderr(Stdio::null())
			.kill_on_drop(true)
			.spawn()
			.map_err(|_| WORKER_ERROR)?;
		let mut input = child.stdin.take().ok_or(WORKER_ERROR)?;
		let output = child.stdout.take().ok_or(WORKER_ERROR)?;

		let exchange = async {
			input.write_all(&payload).await.map_err(|_| WORKER_ERROR)?;
			drop(input);
			let mut bytes = Vec::new();
			output
				.take(MAX_RESULT_BYTES as u64 + 1)
				.read_to_end(&mut bytes)
				.await
				.map_err(|_| WORKER_ERROR)?;
			if bytes.len() > MAX_RESULT_BYTES {
				return Err(CliError::EngineJob(
					"engine result exceeds the output limit",
				));
			}
			if !child.wait().await.map_err(|_| WORKER_ERROR)?.success() {
				return Err(WORKER_ERROR);
			}
			serde_json::from_slice(&bytes).map_err(|_| WORKER_ERROR)
		};
		let result = tokio::select! {
			biased;
			() = &mut cancelled => Err(CliError::Cancelled),
			result = tokio::time::timeout(deadline, exchange) => {
				result.unwrap_or(Err(CliError::EngineJob("engine evaluation timed out (15-second limit)")))
			}
		};
		if result.is_err() {
			// Reap the worker before giving another request its slot.
			child.kill().await.map_err(|_| WORKER_ERROR)?;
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

pub(crate) fn run() -> Result<ExitCode> {
	let input = std::io::stdin().lock().take(MAX_JOB_BYTES as u64 + 1);
	let job: EngineJob = serde_json::from_reader(input)?;
	let result = job.execute().map_err(|_| WORKER_ERROR)?;
	serde_json::to_writer(std::io::stdout().lock(), &result)?;
	Ok(ExitCode::SUCCESS)
}
