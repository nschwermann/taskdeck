//! The Taskdeck server: an HTTP API over one SQLite file.
//!
//! * [`db`] owns storage and the rules that need it (ordering, nesting, history).
//! * [`http`] maps requests to `db` calls and results to responses.
//! * [`openapi`] describes the API, generated from the handlers.
//!
//! The binary (`main.rs`) adds the command line: `serve`, `token …` and `openapi`.

pub mod config;
pub mod db;
pub mod error;
pub mod http;
pub mod openapi;
