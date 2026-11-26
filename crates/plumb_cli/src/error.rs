//! Error types shared across the CLI and MCP server.

use plumb_engine::EngineError;
use plumb_shared::validation::InvalidField;
use thiserror::Error;

/// Errors returned by Plumb CLI and MCP operations.
#[derive(Debug, Error)]
pub enum CliError {
	/// A physics engine error (unknown instrument, out-of-range input, inconsistent values).
	#[error("{0}")]
	Engine(#[from] EngineError),

	/// A case document or field failed validation, naming the failing field.
	#[error("{0}")]
	Validation(#[from] InvalidField),

	/// Invalid user input or command arguments.
	#[error("{0}")]
	InvalidArgument(String),

	/// Reading or writing a file failed.
	#[error("{path}: {source}")]
	Io {
		/// File path that could not be read or written.
		path: String,
		/// Underlying I/O error.
		#[source]
		source: std::io::Error,
	},

	/// Parsing JSON input failed.
	#[error("invalid JSON: {0}")]
	Json(#[from] serde_json::Error),

	/// A server command was invoked without a configured server address.
	#[error(
		"no Plumb server is configured; pass --server <URL> or set PLUMB_SERVER_URL to query a server"
	)]
	ServerNotConfigured,

	/// An HTTP or RPC request to the configured Plumb server failed.
	#[error("server request failed: {0}")]
	Server(String),

	/// A client cancelled a pending operation.
	#[error("request cancelled")]
	Cancelled,

	/// An isolated engine job could not return a result.
	#[error("{0}")]
	EngineJob(&'static str),

	/// An I/O operation failed while talking to the engine worker.
	#[error("engine worker {0}: {1}")]
	EngineWorkerIo(&'static str, std::io::ErrorKind),

	/// The engine worker exited without returning a result.
	#[error("engine worker failed ({0})")]
	EngineWorkerExit(std::process::ExitStatus),
}

/// Result alias for CLI and MCP operations.
pub type Result<T> = std::result::Result<T, CliError>;
