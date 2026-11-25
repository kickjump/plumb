//! The `plumb` command-line tool and MCP server binary.

use std::process::ExitCode;

#[tokio::main]
async fn main() -> ExitCode {
	plumb_cli::cli::run().await
}
