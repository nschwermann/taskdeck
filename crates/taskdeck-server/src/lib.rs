//! The Taskdeck server: an HTTP API over one SQLite file.
//!
//! * [`db`] owns storage and the rules that need it (ordering, nesting, history).
//! * [`http`] maps requests to `db` calls and results to responses.
//! * [`openapi`] describes the API, generated from the handlers.
//! * [`backup`] snapshots the database to an S3-compatible bucket and restores it.
//! * [`curator`] has Claude tidy tasks people add from their devices.
//!
//! The binary (`main.rs`) adds the command line: `serve`, `token …`,
//! `backup …` and `openapi`.

pub mod backup;
pub mod config;
pub mod curator;
pub mod db;
pub mod error;
mod hex;
pub mod http;
pub mod openapi;

/// Sent with every outbound request: backups and the curator.
const USER_AGENT: &str = concat!("taskdeck-server/", env!("CARGO_PKG_VERSION"));
