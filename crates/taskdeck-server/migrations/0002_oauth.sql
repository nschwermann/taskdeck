-- OAuth for the MCP endpoint: one grant per client a person approved, and the
-- short-lived access tokens and rotating refresh tokens issued under it.

CREATE TABLE oauth_grants (
    id           TEXT PRIMARY KEY,
    client_id    TEXT NOT NULL, -- the client's metadata document URL
    client_name  TEXT NOT NULL, -- recorded as the actor on everything the grant does
    subject      TEXT NOT NULL, -- the email address that approved it
    resource     TEXT NOT NULL, -- the audience its tokens are good for
    scope        TEXT NOT NULL,
    created_at   TEXT NOT NULL,
    last_used_at TEXT,
    revoked_at   TEXT
);

CREATE TABLE oauth_tokens (
    hash       TEXT PRIMARY KEY, -- hex SHA-256 of the secret; the secret itself is never stored
    grant_id   TEXT NOT NULL REFERENCES oauth_grants (id) ON DELETE CASCADE,
    kind       TEXT NOT NULL CHECK (kind IN ('access', 'refresh')),
    expires_at TEXT NOT NULL,
    used_at    TEXT -- refresh tokens: when it was exchanged; a second use revokes the grant
);
CREATE INDEX oauth_tokens_grant ON oauth_tokens (grant_id);
CREATE INDEX oauth_tokens_expiry ON oauth_tokens (expires_at);
