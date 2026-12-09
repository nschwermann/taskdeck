//! Where the server is and which token to use.
//!
//! The URL comes from `TASKDECK_URL`, else from the `url` key of the config
//! file (`$XDG_CONFIG_HOME/taskdeck/config.toml`, falling back to
//! `~/.config/taskdeck/config.toml`). The token comes from `TASKDECK_TOKEN`,
//! else, on macOS, from the login Keychain (service `taskdeck`, account `cli`).
//! A token is never read from or written to a file.

use std::path::PathBuf;

use crate::error::CliError;

/// The Keychain service the token is stored under.
pub const KEYCHAIN_SERVICE: &str = "taskdeck";
/// The Keychain account the token is stored under.
pub const KEYCHAIN_ACCOUNT: &str = "cli";

/// A resolved server address and token.
pub struct Config {
    /// The server's base URL, without a trailing slash.
    pub url: String,
    /// The bearer token.
    pub token: String,
}

impl Config {
    /// Resolves the URL and token from the environment, the config file and
    /// the Keychain, in that order.
    pub fn load() -> Result<Self, CliError> {
        let url = match non_empty_env("TASKDECK_URL") {
            Some(url) => url,
            None => file_url()?.ok_or_else(|| {
                CliError::Config(format!(
                    "no server URL: set TASKDECK_URL, or put `url = \"https://…\"` in {}",
                    config_path().map_or_else(
                        || "~/.config/taskdeck/config.toml".into(),
                        |p| p.display().to_string()
                    )
                ))
            })?,
        };
        let token = match non_empty_env("TASKDECK_TOKEN") {
            Some(token) => token,
            None => keychain_token()?.ok_or_else(|| {
                CliError::Config(format!(
                    "no token: set TASKDECK_TOKEN, or store one in the Keychain \
                     (service `{KEYCHAIN_SERVICE}`, account `{KEYCHAIN_ACCOUNT}`)"
                ))
            })?,
        };
        Ok(Self {
            url: normalize_url(&url)?,
            token,
        })
    }
}

fn non_empty_env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.trim().is_empty())
}

/// The config file's path, if a home or config directory is known.
pub fn config_path() -> Option<PathBuf> {
    let base = non_empty_env("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| non_empty_env("HOME").map(|home| PathBuf::from(home).join(".config")))?;
    Some(base.join("taskdeck").join("config.toml"))
}

fn file_url() -> Result<Option<String>, CliError> {
    let Some(path) = config_path() else {
        return Ok(None);
    };
    match std::fs::read_to_string(&path) {
        Ok(text) => {
            parse_url(&text).map_err(|reason| CliError::Config(format!("{}: {reason}", path.display())))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(CliError::Config(format!("reading {}: {e}", path.display()))),
    }
}

/// Reads the `url` key from the config file.
///
/// The file holds only simple `key = "value"` lines and `#` comments, so a
/// line reader is enough and the CLI needs no TOML parser. Unknown keys are
/// ignored; a `token` key is refused, because tokens don't belong in files.
pub fn parse_url(text: &str) -> Result<Option<String>, String> {
    let mut url = None;
    for (number, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (key, value) = line
            .split_once('=')
            .ok_or_else(|| format!("line {}: expected `key = \"value\"`", number + 1))?;
        let key = key.trim();
        let value = value.trim();
        let value = value
            .strip_prefix('"')
            .and_then(|v| v.strip_suffix('"'))
            .ok_or_else(|| format!("line {}: the value must be in double quotes", number + 1))?;
        match key {
            "url" => url = Some(value.to_owned()),
            "token" => {
                return Err("tokens don't belong in files: use TASKDECK_TOKEN or the Keychain".to_owned());
            }
            _ => {}
        }
    }
    Ok(url)
}

/// Checks the URL's scheme and drops a trailing slash. Plain `http://` is
/// only allowed to this machine, since every request carries the token.
pub fn normalize_url(url: &str) -> Result<String, CliError> {
    let url = url.trim().trim_end_matches('/');
    let authority = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://").filter(|rest| is_loopback(rest)));
    if authority.is_none_or(str::is_empty) {
        return Err(CliError::Config(format!(
            "the server URL must start with https:// (http:// only for localhost), got `{url}`"
        )));
    }
    Ok(url.to_owned())
}

/// Whether the part of a URL after `http://` points at this machine.
fn is_loopback(rest: &str) -> bool {
    let authority = rest.split('/').next().unwrap_or_default();
    let host = authority.rsplit_once(':').map_or(authority, |(host, port)| {
        if port.chars().all(|c| c.is_ascii_digit()) {
            host
        } else {
            authority
        }
    });
    host == "localhost" || host == "[::1]" || host.starts_with("127.")
}

#[cfg(target_os = "macos")]
fn keychain_token() -> Result<Option<String>, CliError> {
    let output = std::process::Command::new("/usr/bin/security")
        .args([
            "find-generic-password",
            "-s",
            KEYCHAIN_SERVICE,
            "-a",
            KEYCHAIN_ACCOUNT,
            "-w",
        ])
        .output()
        .map_err(|e| CliError::Config(format!("running `security`: {e}")))?;
    if !output.status.success() {
        // Exit status 44 means "not found"; anything else (a locked or denied
        // Keychain) is treated the same way, and the caller says what to set.
        return Ok(None);
    }
    let token = String::from_utf8(output.stdout)
        .map_err(|_| CliError::Config("the Keychain token is not UTF-8".into()))?;
    Ok(Some(token.trim().to_owned()).filter(|t| !t.is_empty()))
}

#[cfg(not(target_os = "macos"))]
#[allow(clippy::unnecessary_wraps)] // same signature as the macOS version
fn keychain_token() -> Result<Option<String>, CliError> {
    // The Keychain is macOS-only; elsewhere the token comes from TASKDECK_TOKEN.
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_url_and_ignores_comments() {
        let text = "# Taskdeck\n\nurl = \"https://tasks.example.com\"\nother = \"x\"\n";
        assert_eq!(
            parse_url(text).unwrap().as_deref(),
            Some("https://tasks.example.com")
        );
        assert_eq!(parse_url("# nothing\n").unwrap(), None);
    }

    #[test]
    fn refuses_tokens_and_bad_lines() {
        assert!(parse_url("token = \"abc\"").unwrap_err().contains("don't belong"));
        assert!(
            parse_url("url = https://x")
                .unwrap_err()
                .contains("double quotes")
        );
        assert!(parse_url("url").unwrap_err().contains("line 1"));
    }

    #[test]
    fn normalizes_urls() {
        assert_eq!(normalize_url("https://x.example/").unwrap(), "https://x.example");
        assert_eq!(
            normalize_url("http://127.0.0.1:8080").unwrap(),
            "http://127.0.0.1:8080"
        );
        assert!(normalize_url("x.example").is_err());
        assert!(normalize_url("https://").is_err());
        assert!(normalize_url("http://localhost:8080/").is_ok());
        assert!(normalize_url("http://x.example").is_err());
        assert!(normalize_url("http://localhost.x.example").is_err());
    }
}
