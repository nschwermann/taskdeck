//! OAuth Client ID Metadata Documents: a client's id is an HTTPS URL, and the
//! document served there lists its name and redirect URIs.
//!
//! This is how MCP clients such as Claude identify themselves without
//! registering first. The server fetches the document when a sign-in starts,
//! so the URL is attacker-chosen input: [`check_client_id`] refuses anything
//! but a public HTTPS host before any request is made.

use axum::http::Uri;
use serde::Deserialize;

/// The longest client id accepted.
const MAX_CLIENT_ID_LEN: usize = 512;
/// The longest client name kept; longer names are cut.
const MAX_NAME_CHARS: usize = 60;

/// A client, as its metadata document describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Client {
    /// The document's URL, which is also the client id.
    pub id: String,
    /// A name to show people and to record as the actor.
    pub name: String,
    /// Where the client may receive authorization codes.
    pub redirect_uris: Vec<String>,
}

#[derive(Deserialize)]
struct Document {
    client_id: String,
    client_name: Option<String>,
    redirect_uris: Vec<String>,
    token_endpoint_auth_method: Option<String>,
    grant_types: Option<Vec<String>>,
}

/// Checks that `client_id` is a URL the server may fetch, and returns its host.
///
/// It must be HTTPS with a path, and no credentials, fragment, dot segments or
/// explicit port. The host must be spelled as a public DNS name: no IP
/// literals, no single-label or local names. This checks the spelling only;
/// DNS could still point the name anywhere, which is why the server allows
/// only listed clients unless told otherwise.
pub fn check_client_id(client_id: &str) -> Result<String, String> {
    if client_id.len() > MAX_CLIENT_ID_LEN {
        return Err("the client id is too long".into());
    }
    if client_id.contains('#') || client_id.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("the client id must not contain a fragment or spaces".into());
    }
    let uri: Uri = client_id
        .parse()
        .map_err(|_| "the client id is not a URL".to_owned())?;
    if uri.scheme_str() != Some("https") {
        return Err("the client id must be an https URL".into());
    }
    let authority = uri.authority().ok_or("the client id has no host")?;
    if authority.as_str().contains('@') {
        return Err("the client id must not contain credentials".into());
    }
    // `port()` is `None` for an empty or out-of-range port, so look for the colon.
    if authority.port().is_some() || authority.as_str().contains(':') {
        return Err("the client id must not name a port".into());
    }
    let host = authority.host().to_ascii_lowercase();
    if !is_public_dns_name(&host) {
        return Err(format!("`{host}` is not a public host name"));
    }
    let path = uri.path();
    if path.is_empty() || path == "/" {
        return Err("the client id must have a path".into());
    }
    if path.split('/').any(|segment| segment == "." || segment == "..") {
        return Err("the client id must not contain dot segments".into());
    }
    Ok(host)
}

/// A DNS name with at least two labels, made of letters, digits and hyphens,
/// that isn't an IP address or a name reserved for local networks.
fn is_public_dns_name(host: &str) -> bool {
    const LOCAL_SUFFIXES: &[&str] = &[".localhost", ".local", ".internal", ".lan", ".home.arpa", ".arpa"];
    if host.parse::<std::net::IpAddr>().is_ok() || host.starts_with('[') {
        return false;
    }
    let labels: Vec<&str> = host.split('.').collect();
    let well_formed = labels.len() >= 2
        && labels.iter().all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        });
    // A numeric last label would be an IPv4 address in another spelling.
    let numeric_tld = labels
        .last()
        .is_some_and(|tld| tld.bytes().all(|b| b.is_ascii_digit()));
    well_formed && !numeric_tld && !LOCAL_SUFFIXES.iter().any(|suffix| host.ends_with(suffix))
}

/// Parses and checks the document fetched from `client_id`. A client without
/// a name is called by its host.
pub fn parse_document(client_id: &str, body: &str) -> Result<Client, String> {
    let host = check_client_id(client_id)?;
    let doc: Document =
        serde_json::from_str(body).map_err(|e| format!("the client metadata document is invalid: {e}"))?;
    if doc.client_id != client_id {
        return Err("the client metadata document names a different client_id".into());
    }
    if doc.redirect_uris.is_empty() {
        return Err("the client metadata document lists no redirect_uris".into());
    }
    match doc.token_endpoint_auth_method.as_deref() {
        None | Some("none") => {}
        Some(other) => {
            return Err(format!(
                "this server supports only public clients (token_endpoint_auth_method `none`), not `{other}`"
            ));
        }
    }
    if let Some(grants) = &doc.grant_types
        && !grants.iter().any(|g| g == "authorization_code")
    {
        return Err("the client does not use the authorization_code grant".into());
    }
    let name: String = doc
        .client_name
        .as_deref()
        .unwrap_or_default()
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_NAME_CHARS)
        .collect();
    let name = name.trim();
    Ok(Client {
        id: client_id.to_owned(),
        name: if name.is_empty() { host } else { name.to_owned() },
        redirect_uris: doc.redirect_uris,
    })
}

impl Client {
    /// Whether every redirect goes to this device (`localhost`), as for a
    /// command-line app. Such a client could be anything running locally.
    pub fn loopback_only(&self) -> bool {
        self.redirect_uris.iter().all(|uri| {
            uri.parse::<Uri>().is_ok_and(|uri| {
                uri.scheme_str() == Some("http")
                    && matches!(uri.host(), Some("localhost" | "127.0.0.1" | "[::1]"))
            })
        })
    }
}

/// Whether `requested` is one of the client's redirect URIs.
///
/// Matching is exact, except that a loopback redirect (`http://localhost` or
/// `http://127.0.0.1`) may use any port, because native apps such as Claude
/// Code listen on whatever port is free (RFC 8252 §7.3).
pub fn redirect_allowed(client: &Client, requested: &str) -> bool {
    if requested.contains('#') {
        return false;
    }
    client
        .redirect_uris
        .iter()
        .any(|registered| registered == requested || same_loopback_ignoring_port(registered, requested))
}

fn same_loopback_ignoring_port(registered: &str, requested: &str) -> bool {
    let (Ok(a), Ok(b)) = (registered.parse::<Uri>(), requested.parse::<Uri>()) else {
        return false;
    };
    let is_loopback = |uri: &Uri| {
        uri.scheme_str() == Some("http") && matches!(uri.host(), Some("localhost" | "127.0.0.1" | "[::1]"))
    };
    is_loopback(&a)
        && is_loopback(&b)
        && a.host() == b.host()
        && a.path_and_query() == b.path_and_query()
        && !b.authority().is_some_and(|auth| auth.as_str().contains('@'))
}

/// Where a redirect URI sends the browser, to show on the consent page.
pub fn redirect_host(redirect_uri: &str) -> String {
    redirect_uri
        .parse::<Uri>()
        .ok()
        .and_then(|uri| uri.host().map(str::to_owned))
        .unwrap_or_else(|| redirect_uri.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "https://claude.ai/oauth/mcp-oauth-client-metadata";

    #[test]
    fn accepts_a_public_https_url_with_a_path() {
        assert_eq!(check_client_id(ID).unwrap(), "claude.ai");
    }

    #[test]
    fn refuses_urls_the_server_must_not_fetch() {
        for bad in [
            "http://claude.ai/meta",
            "https://claude.ai",
            "https://claude.ai/",
            "https://user:pw@claude.ai/meta",
            "https://claude.ai:8443/meta",
            "https://claude.ai:/meta",
            "https://claude.ai:99999/meta",
            "https://claude.ai/a/../meta",
            "https://claude.ai/meta#x",
            "https://127.0.0.1/meta",
            "https://[::1]/meta",
            "https://10.0.0.1/meta",
            "https://localhost/meta",
            "https://server.railway.internal/meta",
            "https://printer.local/meta",
            "https://intranet/meta",
            "https://0x7f.1/meta",
            "not a url",
        ] {
            assert!(check_client_id(bad).is_err(), "{bad} should be refused");
        }
    }

    fn doc(extra: &str) -> String {
        format!(
            r#"{{"client_id":"{ID}","client_name":"Claude","redirect_uris":["https://claude.ai/api/mcp/auth_callback","http://localhost/callback"]{extra}}}"#
        )
    }

    #[test]
    fn parses_a_document_for_its_own_url() {
        let client = parse_document(ID, &doc(r#","token_endpoint_auth_method":"none""#)).unwrap();
        assert_eq!(client.name, "Claude");
        assert_eq!(client.redirect_uris.len(), 2);
        assert!(parse_document("https://claude.ai/other", &doc("")).is_err());
        assert!(parse_document(ID, &doc(r#","token_endpoint_auth_method":"private_key_jwt""#)).is_err());
        assert!(parse_document(ID, "not json").is_err());
    }

    #[test]
    fn knows_a_client_that_only_redirects_locally() {
        assert!(!parse_document(ID, &doc("")).unwrap().loopback_only());
        let local = format!(
            r#"{{"client_id":"{ID}","redirect_uris":["http://localhost/cb","http://127.0.0.1/cb"]}}"#
        );
        assert!(parse_document(ID, &local).unwrap().loopback_only());
    }

    #[test]
    fn a_missing_name_falls_back_to_the_host() {
        let body = format!(r#"{{"client_id":"{ID}","redirect_uris":["https://claude.ai/cb"]}}"#);
        assert_eq!(parse_document(ID, &body).unwrap().name, "claude.ai");
    }

    #[test]
    fn redirects_match_exactly_except_for_loopback_ports() {
        let client = parse_document(ID, &doc("")).unwrap();
        assert!(redirect_allowed(
            &client,
            "https://claude.ai/api/mcp/auth_callback"
        ));
        assert!(!redirect_allowed(
            &client,
            "https://claude.ai/api/mcp/auth_callback/"
        ));
        assert!(!redirect_allowed(
            &client,
            "https://evil.example/api/mcp/auth_callback"
        ));
        assert!(redirect_allowed(&client, "http://localhost:53682/callback"));
        assert!(redirect_allowed(&client, "http://localhost/callback"));
        assert!(!redirect_allowed(&client, "http://localhost:53682/other"));
        assert!(!redirect_allowed(&client, "http://127.0.0.1:53682/callback"));
        assert!(!redirect_allowed(&client, "http://localhost:53682/callback#frag"));
    }
}
