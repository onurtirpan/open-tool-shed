//! Open Tool Shed without its window: for the terminal, for scripts and for AI assistants.
//!
//! - [`command`]: the `ots` command
//! - [`mcp`]: the same tools for assistants that speak the Model Context Protocol
//! - [`agents`]: puts the skill and the MCP server into Claude and Codex, and tells others how
//! - [`explorer`]: the entry in the right-click menu of files
//! - [`terminal`]: makes `ots` available in every terminal

pub mod agents;
pub mod command;
pub mod explorer;
pub mod mcp;
mod runner;
pub mod terminal;
pub mod update;
