//! The `plumb` command-line interface and MCP server over one shared set of operations.

pub mod cli;
pub mod error;
pub mod format;
pub mod mcp;
pub mod ops;
pub mod prompt;
pub mod server;
pub mod voice;
mod worker;
