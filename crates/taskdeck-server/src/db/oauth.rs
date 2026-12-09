//! OAuth grants for the MCP endpoint, and the tokens issued under them.
//!
//! A grant records that a person approved one client. Under it the server
//! issues a short-lived access token and a refresh token. Every refresh
//! rotates the refresh token, and presenting a rotated one again revokes the
//! whole grant: only a stolen copy would be used twice.
//!
//! As with API tokens, only SHA-256 hashes of the secrets are stored. Creating
//! or revoking a grant bumps the change counter, so backups include it;
//! routine rotation doesn't, so an idle client doesn't trigger hourly backups.

use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::Serialize;
use taskdeck_core::Timestamp;

use super::rows::{self, col};
use super::tokens::{Actor, TokenKind, hash, random_secret};
use super::{Writer, new_id};
use crate::error::{AppError, AppResult};

/// Access tokens start with this.
pub const ACCESS_PREFIX: &str = "tda_";
/// Refresh tokens start with this.
pub const REFRESH_PREFIX: &str = "tdr_";

/// How long an access token lasts.
pub const ACCESS_TTL_SECS: i64 = 3600;
/// How long a refresh token lasts. Each refresh starts the clock again, so a
/// client in regular use stays signed in.
pub const REFRESH_TTL_SECS: i64 = 90 * 24 * 3600;

/// How soon a used refresh token may be presented again without revoking the
/// grant: long enough to cover a retry, too short to be worth stealing for.
const REUSE_GRACE_SECS: i64 = 60;

/// How often a grant's `last_used_at` is refreshed.
const LAST_USED_GRANULARITY_SECS: i64 = 3600;

/// What a new grant is for.
#[derive(Debug, Clone)]
pub struct NewGrant {
    /// The client's metadata document URL.
    pub client_id: String,
    /// The client's name, recorded as the actor on everything it does.
    pub client_name: String,
    /// The email address that approved it.
    pub subject: String,
    /// The resource (MCP endpoint URL) its tokens are good for.
    pub resource: String,
    /// The scope granted.
    pub scope: String,
}

/// A grant's public details.
#[derive(Debug, Clone, Serialize)]
pub struct GrantInfo {
    /// The grant's id.
    pub id: String,
    /// The client's metadata document URL.
    pub client_id: String,
    /// The client's name.
    pub client_name: String,
    /// Who approved it.
    pub subject: String,
    /// When it was created.
    pub created_at: Timestamp,
    /// Roughly when it was last used (to the hour).
    pub last_used_at: Option<Timestamp>,
    /// When it was revoked, if it has been.
    pub revoked_at: Option<Timestamp>,
}

fn from_row(row: &Row<'_>) -> AppResult<GrantInfo> {
    Ok(GrantInfo {
        id: col(row, "id")?,
        client_id: col(row, "client_id")?,
        client_name: col(row, "client_name")?,
        subject: col(row, "subject")?,
        created_at: rows::timestamp(row, "created_at")?,
        last_used_at: rows::opt_timestamp(row, "last_used_at")?,
        revoked_at: rows::opt_timestamp(row, "revoked_at")?,
    })
}

/// A freshly issued access and refresh token pair. The secrets exist only here.
#[derive(Debug, Clone)]
pub struct IssuedTokens {
    /// The access token.
    pub access_token: String,
    /// The refresh token.
    pub refresh_token: String,
    /// Seconds until the access token expires.
    pub expires_in: i64,
    /// The scope they carry.
    pub scope: String,
}

/// What came of presenting a refresh token.
#[derive(Debug)]
pub enum Refresh {
    /// It was valid: here are the replacements.
    Issued(IssuedTokens),
    /// Unknown, expired, revoked, or issued to another client.
    Invalid,
    /// It had already been used, so the grant is now revoked.
    Reused,
}

fn after(now: jiff::Timestamp, secs: i64) -> String {
    let later = now
        .checked_add(jiff::SignedDuration::from_secs(secs))
        .expect("token lifetimes are far from the end of time");
    Timestamp::from_instant(later).as_str().to_owned()
}

/// Issues a new token pair under `grant_id`, and drops tokens that have
/// expired (keeping used refresh tokens until then, to catch reuse).
fn issue(conn: &Connection, grant_id: &str, scope: &str) -> AppResult<IssuedTokens> {
    let now = jiff::Timestamp::now();
    conn.execute(
        "DELETE FROM oauth_tokens WHERE expires_at < ?1",
        [Timestamp::from_instant(now).as_str()],
    )?;
    let access_token = random_secret(ACCESS_PREFIX);
    let refresh_token = random_secret(REFRESH_PREFIX);
    let mut insert = conn.prepare_cached(
        "INSERT INTO oauth_tokens (hash, grant_id, kind, expires_at) VALUES (?1, ?2, ?3, ?4)",
    )?;
    insert.execute(params![
        hash(&access_token),
        grant_id,
        "access",
        after(now, ACCESS_TTL_SECS)
    ])?;
    insert.execute(params![
        hash(&refresh_token),
        grant_id,
        "refresh",
        after(now, REFRESH_TTL_SECS)
    ])?;
    Ok(IssuedTokens {
        access_token,
        refresh_token,
        expires_in: ACCESS_TTL_SECS,
        scope: scope.to_owned(),
    })
}

/// Records a grant and issues its first token pair.
pub fn create_grant(w: &mut Writer<'_>, grant: &NewGrant) -> AppResult<IssuedTokens> {
    w.rev()?;
    let id = new_id();
    w.conn().execute(
        "INSERT INTO oauth_grants (id, client_id, client_name, subject, resource, scope, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            id,
            grant.client_id,
            grant.client_name,
            grant.subject,
            grant.resource,
            grant.scope,
            w.now().as_str()
        ],
    )?;
    issue(w.conn(), &id, &grant.scope)
}

/// Exchanges a refresh token for a new pair, if `client_id` matches the
/// grant's client.
pub fn refresh(w: &mut Writer<'_>, secret: &str, client_id: Option<&str>) -> AppResult<Refresh> {
    if !secret.starts_with(REFRESH_PREFIX) {
        return Ok(Refresh::Invalid);
    }
    let now = Timestamp::now();
    let found: Option<(String, String, String, Option<String>, String)> = w
        .conn()
        .query_row(
            "SELECT t.grant_id, g.client_id, g.scope, t.used_at, t.expires_at
             FROM oauth_tokens t JOIN oauth_grants g ON g.id = t.grant_id
             WHERE t.hash = ?1 AND t.kind = 'refresh' AND g.revoked_at IS NULL",
            [hash(secret)],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)),
        )
        .optional()?;
    let Some((grant_id, grant_client, scope, used_at, expires_at)) = found else {
        return Ok(Refresh::Invalid);
    };
    if client_id.is_some_and(|id| id != grant_client) || expires_at.as_str() <= now.as_str() {
        return Ok(Refresh::Invalid);
    }
    if let Some(used_at) = used_at {
        // A client that lost the answer to a refresh, or refreshed twice at
        // once, presents the same token again within moments. Refuse it, but
        // don't punish the grant for that.
        let used = used_at
            .parse::<jiff::Timestamp>()
            .map_or(0, jiff::Timestamp::as_second);
        if now.instant().as_second() - used < REUSE_GRACE_SECS {
            return Ok(Refresh::Invalid);
        }
        revoke_grant(w, &grant_id)?;
        tracing::warn!(grant = %grant_id, "a used refresh token was presented again; grant revoked");
        return Ok(Refresh::Reused);
    }
    w.conn().execute(
        "UPDATE oauth_tokens SET used_at = ?2 WHERE hash = ?1",
        params![hash(secret), now.as_str()],
    )?;
    // The access token issued alongside it is no longer needed.
    w.conn().execute(
        "DELETE FROM oauth_tokens WHERE grant_id = ?1 AND kind = 'access'",
        [&grant_id],
    )?;
    issue(w.conn(), &grant_id, &scope).map(Refresh::Issued)
}

/// Looks up the live access token whose secret is `secret`, for `resource`.
pub fn authenticate(conn: &Connection, secret: &str, resource: &str) -> AppResult<Option<Actor>> {
    if !secret.starts_with(ACCESS_PREFIX) {
        return Ok(None);
    }
    let now = jiff::Timestamp::now();
    let found: Option<(String, String, Option<String>)> = conn
        .prepare_cached(
            "SELECT g.id, g.client_name, g.last_used_at
             FROM oauth_tokens t JOIN oauth_grants g ON g.id = t.grant_id
             WHERE t.hash = ?1 AND t.kind = 'access' AND t.expires_at > ?2
               AND g.revoked_at IS NULL AND g.resource = ?3",
        )?
        .query_row(
            params![hash(secret), Timestamp::from_instant(now).as_str(), resource],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    let Some((grant_id, client_name, last_used_at)) = found else {
        return Ok(None);
    };
    let stale = last_used_at
        .and_then(|ts| ts.parse::<jiff::Timestamp>().ok())
        .is_none_or(|last| now.as_second() - last.as_second() >= LAST_USED_GRANULARITY_SECS);
    if stale {
        conn.execute(
            "UPDATE oauth_grants SET last_used_at = ?2 WHERE id = ?1",
            params![grant_id, Timestamp::from_instant(now).as_str()],
        )?;
    }
    Ok(Some(Actor {
        name: client_name,
        kind: TokenKind::Agent,
    }))
}

/// Every grant, newest first, revoked ones included.
pub fn all(conn: &Connection) -> AppResult<Vec<GrantInfo>> {
    let mut stmt = conn.prepare(
        "SELECT id, client_id, client_name, subject, created_at, last_used_at, revoked_at
         FROM oauth_grants ORDER BY created_at DESC, id DESC",
    )?;
    rows::collect(stmt.query([])?, from_row)
}

fn revoke_grant(w: &mut Writer<'_>, id: &str) -> AppResult<()> {
    w.rev()?;
    let now = w.now().as_str().to_owned();
    w.conn().execute(
        "UPDATE oauth_grants SET revoked_at = ?2 WHERE id = ?1 AND revoked_at IS NULL",
        params![id, now],
    )?;
    w.conn()
        .execute("DELETE FROM oauth_tokens WHERE grant_id = ?1", [id])?;
    Ok(())
}

/// Revokes the active grant whose id starts with `prefix`, and deletes its
/// tokens. The prefix must match exactly one active grant.
pub fn revoke(w: &mut Writer<'_>, prefix: &str) -> AppResult<GrantInfo> {
    if prefix.len() < 4 {
        return Err(AppError::BadRequest(
            "give at least 4 characters of the grant id".into(),
        ));
    }
    let matches: Vec<String> = {
        let mut stmt = w.conn().prepare(
            "SELECT id FROM oauth_grants WHERE revoked_at IS NULL AND substr(id, 1, length(?1)) = ?1",
        )?;
        stmt.query_map([prefix], |row| row.get(0))?
            .collect::<Result<_, _>>()?
    };
    let id = match matches.as_slice() {
        [id] => id.clone(),
        [] => return Err(AppError::NotFound("active grant")),
        _ => {
            return Err(AppError::Conflict(format!(
                "`{prefix}` matches more than one grant"
            )));
        }
    };
    revoke_grant(w, &id)?;
    w.conn().query_row(
        "SELECT id, client_id, client_name, subject, created_at, last_used_at, revoked_at
         FROM oauth_grants WHERE id = ?1",
        [&id],
        |row| Ok(from_row(row)),
    )?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;

    const RESOURCE: &str = "https://tasks.example.com/mcp";
    const CLIENT: &str = "https://client.example.com/oauth/metadata.json";

    fn grant() -> NewGrant {
        NewGrant {
            client_id: CLIENT.into(),
            client_name: "Example".into(),
            subject: "me@example.com".into(),
            resource: RESOURCE.into(),
            scope: "tasks".into(),
        }
    }

    #[test]
    fn an_access_token_works_only_for_its_resource() {
        let db = Db::open_in_memory().unwrap();
        let tokens = db.write(|w| create_grant(w, &grant())).unwrap();
        assert!(tokens.access_token.starts_with(ACCESS_PREFIX));
        assert!(tokens.refresh_token.starts_with(REFRESH_PREFIX));
        db.read(|conn| {
            let actor = authenticate(conn, &tokens.access_token, RESOURCE)?.expect("valid");
            assert_eq!(actor.name, "Example");
            assert_eq!(actor.kind, TokenKind::Agent);
            assert!(authenticate(conn, &tokens.access_token, "https://other.example.com/mcp")?.is_none());
            // A refresh token is not an access token.
            assert!(authenticate(conn, &tokens.refresh_token, RESOURCE)?.is_none());
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn refreshing_rotates_and_a_second_use_revokes_the_grant() {
        let db = Db::open_in_memory().unwrap();
        let first = db.write(|w| create_grant(w, &grant())).unwrap();

        let Refresh::Issued(second) = db
            .write(|w| refresh(w, &first.refresh_token, Some(CLIENT)))
            .unwrap()
        else {
            panic!("expected new tokens");
        };
        // The old access token is gone; the new one works.
        assert!(
            db.read(|c| authenticate(c, &first.access_token, RESOURCE))
                .unwrap()
                .is_none()
        );
        assert!(
            db.read(|c| authenticate(c, &second.access_token, RESOURCE))
                .unwrap()
                .is_some()
        );

        // Replaying it at once is refused but forgiven, as a client's retry.
        assert!(matches!(
            db.write(|w| refresh(w, &first.refresh_token, Some(CLIENT)))
                .unwrap(),
            Refresh::Invalid
        ));
        assert!(
            db.read(|c| authenticate(c, &second.access_token, RESOURCE))
                .unwrap()
                .is_some()
        );

        // Replaying it later revokes everything.
        db.read(|c| {
            Ok(c.execute(
                "UPDATE oauth_tokens SET used_at = '2020-01-01T00:00:00.000Z' WHERE used_at IS NOT NULL",
                [],
            )?)
        })
        .unwrap();
        assert!(matches!(
            db.write(|w| refresh(w, &first.refresh_token, Some(CLIENT)))
                .unwrap(),
            Refresh::Reused
        ));
        assert!(
            db.read(|c| authenticate(c, &second.access_token, RESOURCE))
                .unwrap()
                .is_none()
        );
        assert!(matches!(
            db.write(|w| refresh(w, &second.refresh_token, Some(CLIENT)))
                .unwrap(),
            Refresh::Invalid
        ));
        assert!(db.read(all).unwrap()[0].revoked_at.is_some());
    }

    #[test]
    fn a_refresh_token_is_bound_to_its_client() {
        let db = Db::open_in_memory().unwrap();
        let tokens = db.write(|w| create_grant(w, &grant())).unwrap();
        assert!(matches!(
            db.write(|w| refresh(w, &tokens.refresh_token, Some("https://evil.example.com/c.json")))
                .unwrap(),
            Refresh::Invalid
        ));
        assert!(matches!(
            db.write(|w| refresh(w, "tdr_unknown", None)).unwrap(),
            Refresh::Invalid
        ));
        // The failed attempt didn't use it up.
        assert!(matches!(
            db.write(|w| refresh(w, &tokens.refresh_token, None)).unwrap(),
            Refresh::Issued(_)
        ));
    }

    #[test]
    fn revoking_by_prefix_ends_access() {
        let db = Db::open_in_memory().unwrap();
        let tokens = db.write(|w| create_grant(w, &grant())).unwrap();
        let id = db.read(all).unwrap()[0].id.clone();
        let before = db.revision().unwrap();
        let revoked = db.write(|w| revoke(w, &id[..8])).unwrap();
        assert!(revoked.revoked_at.is_some());
        assert!(
            db.revision().unwrap() > before,
            "backups must include the revocation"
        );
        assert!(
            db.read(|c| authenticate(c, &tokens.access_token, RESOURCE))
                .unwrap()
                .is_none()
        );
        assert!(matches!(
            db.write(|w| revoke(w, &id[..8])),
            Err(AppError::NotFound(_))
        ));
    }

    #[test]
    fn only_hashes_are_stored() {
        let db = Db::open_in_memory().unwrap();
        let tokens = db.write(|w| create_grant(w, &grant())).unwrap();
        let stored: Vec<String> = db
            .read(|conn| {
                let mut stmt = conn.prepare("SELECT hash FROM oauth_tokens")?;
                Ok(stmt.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?)
            })
            .unwrap();
        assert_eq!(stored.len(), 2);
        assert!(!stored.contains(&tokens.access_token));
        assert!(stored.contains(&hash(&tokens.access_token)));
    }
}
