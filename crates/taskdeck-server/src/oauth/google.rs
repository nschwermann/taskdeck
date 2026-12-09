//! Signing in with Google: the server is an ordinary OAuth web client of
//! Google's, and only wants to know which verified email address signed in.
//!
//! The ID token comes straight from Google's token endpoint over TLS, in
//! exchange for the code and the client secret, so its signature needn't be
//! checked (`OpenID` Connect Core §3.1.3.7, step 6). Its issuer, audience,
//! expiry and email are still checked here.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::Deserialize;

/// Google's authorization endpoint.
pub const AUTHORIZE_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
/// Google's token endpoint.
pub const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const ISSUERS: &[&str] = &["https://accounts.google.com", "accounts.google.com"];

/// The URL that sends the browser to Google to sign in.
pub fn authorize_url(client_id: &str, redirect_uri: &str, state: &str, code_challenge: &str) -> String {
    let query = serde_urlencoded::to_string([
        ("response_type", "code"),
        ("client_id", client_id),
        ("redirect_uri", redirect_uri),
        ("scope", "openid email"),
        ("state", state),
        ("code_challenge", code_challenge),
        ("code_challenge_method", "S256"),
        ("prompt", "select_account"),
    ])
    .expect("strings always encode");
    format!("{AUTHORIZE_URL}?{query}")
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Audience {
    One(String),
    Many(Vec<String>),
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Flag {
    Bool(bool),
    Text(String),
}

#[derive(Deserialize)]
struct Claims {
    iss: String,
    aud: Audience,
    exp: i64,
    email: Option<String>,
    email_verified: Option<Flag>,
}

/// Reads the verified email address from an ID token Google's token endpoint
/// returned, after checking it was issued to `client_id` and hasn't expired.
pub fn verified_email(id_token: &str, client_id: &str, now_secs: i64) -> Result<String, String> {
    let payload = id_token.split('.').nth(1).ok_or("the ID token is not a JWT")?;
    let payload = URL_SAFE_NO_PAD
        .decode(payload.trim_end_matches('='))
        .map_err(|_| "the ID token payload is not base64url")?;
    let claims: Claims =
        serde_json::from_slice(&payload).map_err(|e| format!("the ID token claims are invalid: {e}"))?;
    if !ISSUERS.contains(&claims.iss.as_str()) {
        return Err(format!("the ID token was issued by `{}`, not Google", claims.iss));
    }
    let for_us = match &claims.aud {
        Audience::One(aud) => aud == client_id,
        Audience::Many(auds) => auds.iter().any(|aud| aud == client_id),
    };
    if !for_us {
        return Err("the ID token was issued to another client".into());
    }
    if claims.exp <= now_secs {
        return Err("the ID token has expired".into());
    }
    let verified = matches!(claims.email_verified, Some(Flag::Bool(true)))
        || matches!(&claims.email_verified, Some(Flag::Text(t)) if t == "true");
    let email = claims.email.ok_or("the ID token has no email address")?;
    if !verified {
        return Err(format!("Google hasn't verified `{email}`"));
    }
    Ok(email.to_ascii_lowercase())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// An unsigned token with these claims, as the tests' fake Google returns.
    pub(crate) fn token(claims: &serde_json::Value) -> String {
        let header = URL_SAFE_NO_PAD.encode(br#"{"alg":"RS256","typ":"JWT"}"#);
        let body = URL_SAFE_NO_PAD.encode(claims.to_string());
        format!("{header}.{body}.signature")
    }

    fn claims(email: &str) -> serde_json::Value {
        serde_json::json!({
            "iss": "https://accounts.google.com",
            "aud": "google-client",
            "exp": 2_000,
            "email": email,
            "email_verified": true,
        })
    }

    #[test]
    fn reads_a_verified_email_for_our_client() {
        let email = verified_email(&token(&claims("Me@Example.com")), "google-client", 1_000).unwrap();
        assert_eq!(email, "me@example.com");
    }

    #[test]
    fn refuses_tokens_for_others_expired_or_unverified() {
        let ok = claims("me@example.com");
        let with = |key: &str, value: serde_json::Value| {
            let mut c = ok.clone();
            c[key] = value;
            token(&c)
        };
        assert!(verified_email(&with("aud", "other".into()), "google-client", 1_000).is_err());
        assert!(
            verified_email(
                &with("iss", "https://evil.example".into()),
                "google-client",
                1_000
            )
            .is_err()
        );
        assert!(verified_email(&with("email_verified", false.into()), "google-client", 1_000).is_err());
        assert!(verified_email(&token(&ok), "google-client", 2_000).is_err());
        assert!(verified_email("garbage", "google-client", 1_000).is_err());
    }

    #[test]
    fn the_sign_in_url_asks_for_email_with_pkce() {
        let url = authorize_url(
            "cid",
            "https://tasks.example.com/oauth/google/callback",
            "st",
            "ch",
        );
        assert!(url.starts_with(AUTHORIZE_URL));
        assert!(url.contains("scope=openid+email"));
        assert!(url.contains("code_challenge_method=S256"));
        assert!(url.contains("redirect_uri=https%3A%2F%2Ftasks.example.com%2Foauth%2Fgoogle%2Fcallback"));
    }
}
