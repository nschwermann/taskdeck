//! Domain types and rules for Taskdeck.
//!
//! This crate is shared by the server and the CLI. It holds the wire types
//! (`api`), the validated value types they are built from (slugs, colours,
//! dates), and the pure rules both sides rely on, such as how sibling tasks are
//! ordered. Apart from the optional `https` client, nothing here performs I/O,
//! so all of it is unit-tested directly.

pub mod api;
pub mod color;
pub mod dates;
pub mod error;
#[cfg(feature = "https")]
pub mod https;
pub mod ordering;
pub mod patch;
pub mod recurrence;
pub mod slug;
pub mod text;

pub use color::Color;
pub use dates::{DueDate, DueTime, Timestamp};
pub use error::ValidationError;
pub use recurrence::Recurrence;
pub use slug::Slug;
