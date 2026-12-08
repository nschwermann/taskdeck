//! The error every validation rule in this crate returns.

/// A value broke one of Taskdeck's rules.
///
/// `field` names the offending input (as it appears on the wire) so a client
/// can point at it; `message` says what is wrong in plain words.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{field}: {message}")]
pub struct ValidationError {
    /// The wire name of the field that failed, such as `due_time`.
    pub field: &'static str,
    /// What is wrong with it.
    pub message: String,
}

impl ValidationError {
    /// Builds an error for `field`.
    pub fn new(field: &'static str, message: impl Into<String>) -> Self {
        Self {
            field,
            message: message.into(),
        }
    }
}
