//! AWS Signature Version 4, just enough for S3-compatible object stores.
//!
//! Cloudflare R2, AWS S3, MinIO and friends all accept requests signed this
//! way. Implementing the signature here (about a hundred lines over `hmac` and
//! `sha2`) keeps a full AWS SDK, and its memory, out of the server.
//!
//! Reference: <https://docs.aws.amazon.com/AmazonS3/latest/API/sig-v4-header-based-auth.html>

use std::fmt::Write as _;

use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};

use crate::hex;

/// The SHA-256 of an empty payload, sent with bodiless requests.
pub const EMPTY_PAYLOAD_SHA256: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

/// An access key pair.
#[derive(Clone)]
pub struct Credentials {
    /// The access key id, sent in the clear.
    pub access_key_id: String,
    /// The secret, used only to derive signing keys.
    pub secret_access_key: String,
}

impl std::fmt::Debug for Credentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Credentials")
            .field("access_key_id", &self.access_key_id)
            .field("secret_access_key", &"<redacted>")
            .finish()
    }
}

/// One request to sign.
pub struct Request<'a> {
    /// `GET`, `PUT`, `DELETE`, …
    pub method: &'a str,
    /// The URI path, already encoded with [`encode_path`].
    pub path: &'a str,
    /// Query parameters, unencoded. Order doesn't matter.
    pub query: &'a [(&'a str, &'a str)],
    /// Headers to sign, with lowercase names. Must include `host`,
    /// `x-amz-content-sha256` and `x-amz-date`. Order doesn't matter.
    pub headers: &'a [(&'a str, &'a str)],
    /// The hex SHA-256 of the body (also sent as `x-amz-content-sha256`).
    pub payload_sha256: &'a str,
}

/// Computes the `Authorization` header for `request`.
///
/// `amz_date` is the request time as `YYYYMMDDTHHMMSSZ`, the same value sent
/// in `x-amz-date`.
pub fn authorization(
    credentials: &Credentials,
    region: &str,
    amz_date: &str,
    request: &Request<'_>,
) -> String {
    let date = &amz_date[..8];
    let scope = format!("{date}/{region}/s3/aws4_request");

    let mut headers: Vec<(&str, &str)> = request.headers.to_vec();
    headers.sort_unstable_by_key(|&(name, _)| name);
    let canonical_headers = headers.iter().fold(String::new(), |mut out, (name, value)| {
        let _ = writeln!(out, "{name}:{}", value.trim());
        out
    });
    let signed_headers = headers
        .iter()
        .map(|(name, _)| *name)
        .collect::<Vec<_>>()
        .join(";");

    let canonical_request = format!(
        "{}\n{}\n{}\n{canonical_headers}\n{signed_headers}\n{}",
        request.method,
        request.path,
        canonical_query(request.query),
        request.payload_sha256,
    );
    let string_to_sign = format!(
        "AWS4-HMAC-SHA256\n{amz_date}\n{scope}\n{}",
        hex::encode(&Sha256::digest(canonical_request.as_bytes()))
    );

    let key = [date, region, "s3", "aws4_request"].iter().fold(
        format!("AWS4{}", credentials.secret_access_key).into_bytes(),
        |key, part| hmac(&key, part.as_bytes()),
    );
    let signature = hex::encode(&hmac(&key, string_to_sign.as_bytes()));

    format!(
        "AWS4-HMAC-SHA256 Credential={}/{scope}, SignedHeaders={signed_headers}, Signature={signature}",
        credentials.access_key_id
    )
}

/// Encodes query parameters the way SigV4 canonicalises them: each name and
/// value percent-encoded, pairs sorted, joined with `&`. The same string works
/// as the URL's query.
pub fn canonical_query(query: &[(&str, &str)]) -> String {
    let mut pairs: Vec<String> = query
        .iter()
        .map(|(name, value)| format!("{}={}", encode(name, false), encode(value, false)))
        .collect();
    pairs.sort_unstable();
    pairs.join("&")
}

/// Percent-encodes an object path, leaving the `/` separators alone.
pub fn encode_path(path: &str) -> String {
    encode(path, true)
}

/// Percent-encodes everything except the RFC 3986 unreserved characters (and
/// `/`, when `keep_slash`).
fn encode(value: &str, keep_slash: bool) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric()
            || matches!(byte, b'-' | b'_' | b'.' | b'~')
            || (keep_slash && byte == b'/')
        {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

fn hmac(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC accepts keys of any length");
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The example credentials from the AWS SigV4 documentation.
    fn example_credentials() -> Credentials {
        Credentials {
            access_key_id: "AKIAIOSFODNN7EXAMPLE".into(),
            secret_access_key: "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY".into(),
        }
    }

    const HOST: &str = "examplebucket.s3.amazonaws.com";
    const DATE: &str = "20130524T000000Z";

    #[test]
    fn matches_the_aws_get_object_example() {
        let request = Request {
            method: "GET",
            path: "/test.txt",
            query: &[],
            headers: &[
                ("host", HOST),
                ("range", "bytes=0-9"),
                ("x-amz-content-sha256", EMPTY_PAYLOAD_SHA256),
                ("x-amz-date", DATE),
            ],
            payload_sha256: EMPTY_PAYLOAD_SHA256,
        };
        let auth = authorization(&example_credentials(), "us-east-1", DATE, &request);
        assert_eq!(
            auth,
            "AWS4-HMAC-SHA256 Credential=AKIAIOSFODNN7EXAMPLE/20130524/us-east-1/s3/aws4_request, \
             SignedHeaders=host;range;x-amz-content-sha256;x-amz-date, \
             Signature=f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41"
        );
    }

    #[test]
    fn matches_the_aws_list_objects_example() {
        let request = Request {
            method: "GET",
            path: "/",
            query: &[("prefix", "J"), ("max-keys", "2")],
            headers: &[
                ("x-amz-date", DATE),
                ("x-amz-content-sha256", EMPTY_PAYLOAD_SHA256),
                ("host", HOST),
            ],
            payload_sha256: EMPTY_PAYLOAD_SHA256,
        };
        let auth = authorization(&example_credentials(), "us-east-1", DATE, &request);
        assert!(
            auth.ends_with("Signature=34b48302e7b5fa45bde8084f4b7868a86f0a534bc59db6670ed5711ef69dc6f7"),
            "{auth}"
        );
    }

    #[test]
    fn encodes_reserved_characters() {
        assert_eq!(encode_path("/bucket/a b/c+d.gz"), "/bucket/a%20b/c%2Bd.gz");
        assert_eq!(
            canonical_query(&[("prefix", "a/b"), ("list-type", "2")]),
            "list-type=2&prefix=a%2Fb"
        );
    }
}
