//! The Taskdeck server: an HTTP API over one SQLite file.
//!
//! * [`db`] owns storage and the rules that need it (ordering, nesting, history).
//! * [`http`] maps requests to `db` calls and results to responses.
//! * [`openapi`] describes the API, generated from the handlers.
//! * [`backup`] snapshots the database to an S3-compatible bucket and restores it.
//! * [`curator`] has Claude tidy tasks people add from their devices.
//! * [`planner`] has Claude propose a plan for a day.
//! * [`mcp`] offers the tasks as tools to AI assistants, at `/mcp`.
//! * [`oauth`] signs MCP clients in, with Google as the identity provider.
//! * [`gcal`] reads the person's Google Calendar and writes time blocks to it.
//!
//! The binary (`main.rs`) adds the command line: `serve`, `token …`,
//! `backup …` and `openapi`.

pub mod backup;
pub mod config;
pub mod curator;
pub mod db;
pub mod error;
pub mod gcal;
mod hex;
pub mod http;
pub mod mcp;
pub mod oauth;
pub mod openapi;
pub mod planner;

/// Sent with every outbound request: backups, the curator and sign-ins.
const USER_AGENT: &str = concat!("taskdeck-server/", env!("CARGO_PKG_VERSION"));
