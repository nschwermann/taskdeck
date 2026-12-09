//! API tokens: one per device or agent.
//!
//! A token's secret is shown once, when it is created. Only its SHA-256 hash is
//! stored, so a copy of the database can't be used to call the API. Secrets are
//! 256 random bits, so a plain (unsalted) hash is enough: there is nothing to
//! guess.

use std::fmt;
use std::str::FromStr;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::Serialize;
use sha2::{Digest, Sha256};
use taskdeck_core::{Timestamp, ValidationError, text};

use super::rows::{self, col};
use super::{Writer, new_id};
use crate::error::{AppError, AppResult};

/// Every secret starts with this, so a leaked one is easy to recognise (and
/// to scan for).
pub const SECRET_PREFIX: &str = "tdk_";

/// How often `last_used_at` is refreshed. Writing it on every request would
/// turn every read into a write.
const LAST_USED_GRANULARITY_SECS: i64 = 3600;

/// Who a token belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TokenKind {
    /// A person's device or app.
    Device,
    /// A coding agent.
    Agent,
}

impl TokenKind {
    /// The kind's stored name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Device => "device",
            Self::Agent => "agent",
        }
    }
}

impl FromStr for TokenKind {
    type Err = ValidationError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "device" => Ok(Self::Device),
            "agent" => Ok(Self::Agent),
            other => Err(ValidationError::new(
                "kind",
                format!("`{other}` is not device or agent"),
            )),
        }
    }
}

impl fmt::Display for TokenKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A token's public details. The secret is never part of this.
#[derive(Debug, Clone, Serialize)]
pub struct TokenInfo {
    /// The token's id.
    pub id: String,
    /// Its unique name, recorded as the actor on everything it does.
    pub name: String,
    /// Device or agent.
    pub kind: TokenKind,
    /// When it was created.
    pub created_at: Timestamp,
    /// Roughly when it was last used (to the hour).
    pub last_used_at: Option<Timestamp>,
    /// When it was revoked, if it has been.
    pub revoked_at: Option<Timestamp>,
}

fn from_row(row: &Row<'_>) -> AppResult<TokenInfo> {
    let kind: String = col(row, "kind")?;
    Ok(TokenInfo {
        id: col(row, "id")?,
        name: col(row, "name")?,
        kind: kind
            .parse()
            .map_err(|e: ValidationError| AppError::Corrupt(e.to_string()))?,
        created_at: rows::timestamp(row, "created_at")?,
        last_used_at: rows::opt_timestamp(row, "last_used_at")?,
        revoked_at: rows::opt_timestamp(row, "revoked_at")?,
    })
}

/// The identity a request acts as.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Actor {
    /// The token's name, such as `mac` or `claude`.
    pub name: String,
    /// Device or agent.
    pub kind: TokenKind,
}

/// The stored form of a secret: its SHA-256, in hex.
pub(crate) fn hash(secret: &str) -> String {
    crate::hex::encode(&Sha256::digest(secret.as_bytes()))
}

fn new_secret() -> String {
    random_secret(SECRET_PREFIX)
}

/// 256 random bits, base64url-encoded, after `prefix`.
pub(crate) fn random_secret(prefix: &str) -> String {
    let mut bytes = [0_u8; 32];
    getrandom::fill(&mut bytes).expect("the OS random source is available");
    format!("{prefix}{}", URL_SAFE_NO_PAD.encode(bytes))
}

/// Creates a token and returns its details and its secret. The secret can't
/// be recovered later.
///
/// Token writes bump the change counter like any other write, so the next
/// backup includes them: a restore must not lose a new token or bring back a
/// revoked one.
pub fn create(w: &mut Writer<'_>, name: &str, kind: TokenKind) -> AppResult<(TokenInfo, String)> {
    let name = text::title("name", name)?;
    w.rev()?;
    let conn = w.conn();
    let secret = new_secret();
    let id = new_id();
    conn.execute(
        "INSERT INTO tokens (id, name, kind, hash, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![id, name, kind.as_str(), hash(&secret), Timestamp::now().as_str()],
    )
    .map_err(|e| {
        AppError::on_unique_violation(e, || format!("an active token named `{name}` already exists"))
    })?;
    let info = conn.query_row(
        "SELECT id, name, kind, created_at, last_used_at, revoked_at FROM tokens WHERE id = ?1",
        [&id],
        |row| Ok(from_row(row)),
    )??;
    Ok((info, secret))
}

/// Every token, newest first, revoked ones included.
pub fn all(conn: &Connection) -> AppResult<Vec<TokenInfo>> {
    let mut stmt = conn.prepare(
        "SELECT id, name, kind, created_at, last_used_at, revoked_at FROM tokens
         ORDER BY created_at DESC, id DESC",
    )?;
    rows::collect(stmt.query([])?, from_row)
}

/// Revokes the active token called `name`.
pub fn revoke(w: &mut Writer<'_>, name: &str) -> AppResult<()> {
    w.rev()?;
    let revoked = w.conn().execute(
        "UPDATE tokens SET revoked_at = ?2 WHERE name = ?1 AND revoked_at IS NULL",
        params![name, Timestamp::now().as_str()],
    )?;
    if revoked == 0 {
        return Err(AppError::NotFound("active token"));
    }
    Ok(())
}

/// Looks up the active token whose secret is `secret`.
///
/// Comparing hashes in SQL is not constant-time, but the attacker never sees
/// the stored hash and can't choose inputs that collide with it, so timing
/// reveals nothing useful.
pub fn authenticate(conn: &Connection, secret: &str) -> AppResult<Option<Actor>> {
    if !secret.starts_with(SECRET_PREFIX) {
        return Ok(None);
    }
    let found: Option<(String, String, String, Option<String>)> = conn
        .prepare_cached(
            "SELECT id, name, kind, last_used_at FROM tokens WHERE hash = ?1 AND revoked_at IS NULL",
        )?
        .query_row([hash(secret)], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })
        .optional()?;
    let Some((id, name, kind, last_used_at)) = found else {
        return Ok(None);
    };
    touch(conn, &id, last_used_at.as_deref())?;
    let kind = kind
        .parse()
        .map_err(|e: ValidationError| AppError::Corrupt(e.to_string()))?;
    Ok(Some(Actor { name, kind }))
}

/// Refreshes `last_used_at` if it is more than an hour old.
fn touch(conn: &Connection, id: &str, last_used_at: Option<&str>) -> AppResult<()> {
    let now = jiff::Timestamp::now();
    let stale = last_used_at
        .and_then(|ts| ts.parse::<jiff::Timestamp>().ok())
        .is_none_or(|last| now.as_second() - last.as_second() >= LAST_USED_GRANULARITY_SECS);
    if stale {
        conn.execute(
            "UPDATE tokens SET last_used_at = ?2 WHERE id = ?1",
            params![id, Timestamp::from_instant(now).as_str()],
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;

    #[test]
    fn a_created_token_authenticates_until_revoked() {
        let db = Db::open_in_memory().unwrap();
        let (info, secret) = db.write(|w| create(w, "laptop", TokenKind::Device)).unwrap();
        assert!(secret.starts_with(SECRET_PREFIX));
        assert_eq!(info.name, "laptop");
        db.read(|conn| {
            let actor = authenticate(conn, &secret)?.expect("valid token");
            assert_eq!(
                actor,
                Actor {
                    name: "laptop".into(),
                    kind: TokenKind::Device
                }
            );
            assert!(authenticate(conn, "tdk_wrong")?.is_none());
            assert!(authenticate(conn, "no-prefix")?.is_none());
            Ok(())
        })
        .unwrap();

        db.write(|w| revoke(w, "laptop")).unwrap();
        assert!(db.read(|conn| authenticate(conn, &secret)).unwrap().is_none());
        // The name is free again once revoked.
        db.write(|w| create(w, "laptop", TokenKind::Device)).unwrap();
    }

    #[test]
    fn active_names_are_unique() {
        let db = Db::open_in_memory().unwrap();
        db.write(|w| create(w, "agent", TokenKind::Agent)).unwrap();
        assert!(matches!(
            db.write(|w| create(w, "agent", TokenKind::Agent)),
            Err(AppError::Conflict(_))
        ));
    }

    #[test]
    fn only_the_hash_is_stored() {
        let db = Db::open_in_memory().unwrap();
        let (_, secret) = db.write(|w| create(w, "x", TokenKind::Device)).unwrap();
        let stored: String = db
            .read(|conn| Ok(conn.query_row("SELECT hash FROM tokens", [], |r| r.get(0))?))
            .unwrap();
        assert_ne!(stored, secret);
        assert_eq!(stored, hash(&secret));
    }

    #[test]
    fn token_changes_move_the_revision_so_backups_include_them() {
        let db = Db::open_in_memory().unwrap();
        let before = db.revision().unwrap();
        db.write(|w| create(w, "phone", TokenKind::Device)).unwrap();
        let created = db.revision().unwrap();
        assert!(created > before);
        db.write(|w| revoke(w, "phone")).unwrap();
        assert!(db.revision().unwrap() > created);
    }
}
