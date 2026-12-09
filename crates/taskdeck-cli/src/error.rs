//! Everything that can stop a command, worded for the person reading it.

use std::fmt::Write as _;

use taskdeck_core::api::Problem;

/// Why a command failed.
#[derive(Debug, thiserror::Error)]
pub enum CliError {
    /// The URL or token is missing or malformed.
    #[error("{0}")]
    Config(String),
    /// An argument was well-formed for clap but not for Taskdeck.
    #[error("{0}")]
    Usage(String),
    /// The server could not be reached.
    #[error("couldn't reach {url}: {source}")]
    Network {
        /// The URL that was requested.
        url: String,
        /// What went wrong.
        source: ureq::Error,
    },
    /// The server answered with an RFC 9457 problem.
    #[error("{}", describe(.0))]
    Api(Problem),
    /// The server answered with something that isn't the expected JSON.
    #[error("unexpected response from the server ({status}): {body}")]
    Unexpected {
        /// The HTTP status.
        status: u16,
        /// The start of the body, for diagnosis.
        body: String,
    },
}

/// Renders a problem as one line: `title: detail (field)`, plus a hint for
/// the statuses a person can do something about.
fn describe(problem: &Problem) -> String {
    let mut line = problem.title.clone();
    if let Some(detail) = problem
        .detail
        .as_deref()
        .filter(|d| !d.is_empty() && *d != problem.title)
    {
        line.push_str(": ");
        line.push_str(detail);
    }
    if let Some(field) = &problem.field {
        let _ = write!(line, " (field `{field}`)");
    }
    if problem.status == 401 {
        line.push_str(" — check TASKDECK_TOKEN or the Keychain token");
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    fn problem(status: u16, title: &str, detail: Option<&str>, field: Option<&str>) -> Problem {
        Problem {
            kind: "about:blank".into(),
            title: title.into(),
            status,
            detail: detail.map(Into::into),
            field: field.map(Into::into),
        }
    }

    #[test]
    fn problems_read_as_one_line() {
        let invalid = problem(422, "Invalid value", Some("must be 0 to 3"), Some("priority"));
        assert_eq!(
            CliError::Api(invalid).to_string(),
            "Invalid value: must be 0 to 3 (field `priority`)"
        );
        let unauthorized = problem(401, "Unauthorized", None, None);
        assert!(CliError::Api(unauthorized).to_string().contains("TASKDECK_TOKEN"));
    }
}
