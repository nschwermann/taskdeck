//! The two HTML pages a person sees while signing a client in: the consent
//! page and an error page. Everything shown is escaped, and the pages can't
//! be framed, so another site can't dress them up or click them for you.

use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};

const STYLE: &str = "body{font:16px/1.5 -apple-system,system-ui,sans-serif;max-width:32rem;margin:4rem auto;padding:0 1.25rem;color:#1d1d1f}\
h1{font-size:1.4rem}dl{display:grid;grid-template-columns:auto 1fr;gap:.25rem 1rem}dt{color:#6e6e73}dd{margin:0;word-break:break-all}\
form{display:flex;gap:.75rem;margin-top:2rem}button{font:inherit;padding:.5rem 1rem;border-radius:.5rem;border:1px solid #c7c7cc;background:#fff}\
button[value=approve]{background:#0a66d8;color:#fff;border-color:#0a66d8}\
@media(prefers-color-scheme:dark){body{background:#1c1c1e;color:#f5f5f7}button{background:#2c2c2e;color:#f5f5f7;border-color:#48484a}}";

/// Escapes text for HTML content and attribute values.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

fn page(status: StatusCode, title: &str, body: &str) -> Response {
    let html = format!(
        "<!doctype html><html lang=en><meta charset=utf-8>\
         <meta name=viewport content=\"width=device-width,initial-scale=1\">\
         <title>{title}</title><style>{STYLE}</style><body>{body}</body></html>",
        title = escape(title),
    );
    let mut response = (status, html).into_response();
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(
            "default-src 'none'; style-src 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'",
        ),
    );
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    // Not `no-referrer`: with it, browsers send `Origin: null` on the consent
    // form's POST, and the server needs the real origin to accept it.
    headers.insert(header::REFERRER_POLICY, HeaderValue::from_static("same-origin"));
    response
}

/// What the consent page shows about the client asking for access.
pub struct Consent<'a> {
    /// The client's name, from its metadata document.
    pub client_name: &'a str,
    /// Its client id: the URL of its metadata document.
    pub client_id: &'a str,
    /// Where the browser goes after approval.
    pub redirect_host: &'a str,
    /// Whether it only redirects to this device.
    pub loopback_only: bool,
    /// The sealed sign-in this decision is for.
    pub request: &'a str,
}

/// Asks the person whether this client may use their tasks. The client's
/// name is its own claim, so the page leads with where it really comes from.
pub fn consent(c: &Consent<'_>) -> Response {
    let name = escape(c.client_name);
    let local = if c.loopback_only {
        "<p><strong>This app runs on your computer.</strong> Any program there could be \
         asking, so only continue if you just started this sign-in yourself.</p>"
    } else {
        ""
    };
    let body = format!(
        "<h1>Allow {name} to use your Taskdeck?</h1>\
         <p>An app calling itself <strong>{name}</strong> wants to read, add, change and delete \
         tasks on this Taskdeck server.</p>\
         <dl><dt>App</dt><dd>{client_id}</dd><dt>Returns to</dt><dd>{redirect_host}</dd></dl>{local}\
         <p>Only continue if you started this from {name}. Next you'll sign in with Google.</p>\
         <form method=post action=\"/oauth/authorize\">\
         <input type=hidden name=request value=\"{request}\">\
         <button name=decision value=deny>Cancel</button>\
         <button name=decision value=approve>Continue with Google</button></form>",
        client_id = escape(c.client_id),
        redirect_host = escape(c.redirect_host),
        request = escape(c.request),
    );
    page(
        StatusCode::OK,
        &format!("Allow {} to use Taskdeck?", c.client_name),
        &body,
    )
}

/// Explains why a sign-in can't go on, when there's no safe place to send the
/// browser back to.
pub fn error(status: StatusCode, message: &str) -> Response {
    let body = format!(
        "<h1>Can't sign in</h1><p>{}</p><p>Start again from the app you were connecting.</p>",
        escape(message)
    );
    page(status, "Can't sign in", &body)
}

/// Says how connecting Google Calendar went.
pub fn calendar(status: StatusCode, heading: &str, message: &str) -> Response {
    let body = format!("<h1>{}</h1><p>{}</p>", escape(heading), escape(message));
    page(status, heading, &body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_everything_it_shows() {
        assert_eq!(
            escape(r#"<b a="x">'&'"#),
            "&lt;b a=&quot;x&quot;&gt;&#39;&amp;&#39;"
        );
    }
}
