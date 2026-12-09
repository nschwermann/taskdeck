//! A minimal client for an S3-compatible bucket: put, get, list and delete.
//!
//! Requests are blocking (`ureq`) and run on a short-lived blocking thread, so
//! the server's single async thread never waits on the network. TLS uses
//! `rustls` with the `ring` provider and compiled-in WebPKI roots, so the
//! container needs no CA bundle.

use std::fs::File;
use std::io::Read;
use std::sync::Arc;
use std::time::Duration;

use time::OffsetDateTime;
use time::macros::format_description;
use ureq::Agent;
use ureq::http::Response;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

use super::BackupError;
use super::sigv4::{self, Credentials, EMPTY_PAYLOAD_SHA256};

/// How long one request may take, end to end.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(300);

/// Where the bucket is and how to sign in to it.
#[derive(Debug, Clone)]
pub struct StoreConfig {
    /// The S3 API endpoint, such as `https://<account>.r2.cloudflarestorage.com`.
    pub endpoint: String,
    /// The bucket name.
    pub bucket: String,
    /// The signing region. Cloudflare R2 uses `auto`.
    pub region: String,
    /// The access key pair.
    pub credentials: Credentials,
}

/// A connection to one bucket. Objects are addressed path-style:
/// `<endpoint>/<bucket>/<key>`.
pub struct Store {
    agent: Agent,
    config: StoreConfig,
    /// The endpoint's authority (`host[:port]`), signed as the `host` header.
    host: String,
}

impl Store {
    /// Checks the endpoint and builds the HTTP client.
    pub fn new(config: StoreConfig) -> Result<Self, BackupError> {
        let endpoint = config.endpoint.trim_end_matches('/').to_owned();
        let host = endpoint
            .strip_prefix("https://")
            .or_else(|| endpoint.strip_prefix("http://"))
            .filter(|host| !host.is_empty() && !host.contains('/'))
            .ok_or_else(|| {
                BackupError::Config(format!(
                    "the endpoint must look like https://host[:port], got `{}`",
                    config.endpoint
                ))
            })?
            .to_owned();
        // `ring` builds anywhere without cmake, which keeps the static musl
        // build simple. rustls deprecated it for lacking post-quantum key
        // exchange; that matters little for uploading backups.
        #[allow(deprecated, reason = "ring is the provider that builds cleanly for musl")]
        let crypto = rustls::crypto::ring::default_provider();
        let tls = TlsConfig::builder()
            .provider(TlsProvider::Rustls)
            .root_certs(RootCerts::WebPki)
            .unversioned_rustls_crypto_provider(Arc::new(crypto))
            .build();
        let agent = Agent::config_builder()
            .tls_config(tls)
            .timeout_global(Some(REQUEST_TIMEOUT))
            .http_status_as_error(false)
            .build()
            .new_agent();
        Ok(Self {
            agent,
            config: StoreConfig { endpoint, ..config },
            host,
        })
    }

    /// Uploads `file` as `key`. `sha256` is the hex digest of its contents,
    /// which the store checks on arrival.
    pub fn put_file(&self, key: &str, file: File, sha256: &str) -> Result<(), BackupError> {
        let (url, headers) = self.sign("PUT", Some(key), &[], sha256);
        let mut request = self.agent.put(&url).header("content-type", "application/gzip");
        for (name, value) in headers {
            request = request.header(name, value);
        }
        check(request.send(file)?).map(drop)
    }

    /// Streams the object at `key`.
    pub fn get(&self, key: &str) -> Result<impl Read + use<>, BackupError> {
        let (url, headers) = self.sign("GET", Some(key), &[], EMPTY_PAYLOAD_SHA256);
        let mut request = self.agent.get(&url);
        for (name, value) in headers {
            request = request.header(name, value);
        }
        Ok(check(request.call()?)?.into_body().into_reader())
    }

    /// Deletes the object at `key`. Deleting a missing key succeeds.
    pub fn delete(&self, key: &str) -> Result<(), BackupError> {
        let (url, headers) = self.sign("DELETE", Some(key), &[], EMPTY_PAYLOAD_SHA256);
        let mut request = self.agent.delete(&url);
        for (name, value) in headers {
            request = request.header(name, value);
        }
        check(request.call()?).map(drop)
    }

    /// Lists every key that starts with `prefix`, in lexicographic order.
    pub fn list(&self, prefix: &str) -> Result<Vec<String>, BackupError> {
        let mut keys = Vec::new();
        let mut token: Option<String> = None;
        loop {
            let mut query = vec![("list-type", "2"), ("prefix", prefix)];
            if let Some(token) = &token {
                query.push(("continuation-token", token));
            }
            let (url, headers) = self.sign("GET", None, &query, EMPTY_PAYLOAD_SHA256);
            let mut request = self.agent.get(&url);
            for (name, value) in headers {
                request = request.header(name, value);
            }
            let xml = check(request.call()?)?.into_body().read_to_string()?;
            keys.extend(xml_values(&xml, "Key"));
            token = match xml_values(&xml, "IsTruncated").next().as_deref() {
                Some("true") => xml_values(&xml, "NextContinuationToken").next(),
                _ => None,
            };
            if token.is_none() {
                break;
            }
        }
        keys.sort_unstable();
        Ok(keys)
    }

    /// Builds the URL and the signed headers for one request.
    fn sign(
        &self,
        method: &str,
        key: Option<&str>,
        query: &[(&str, &str)],
        payload_sha256: &str,
    ) -> (String, [(&'static str, String); 3]) {
        let path = sigv4::encode_path(&match key {
            Some(key) => format!("/{}/{key}", self.config.bucket),
            None => format!("/{}", self.config.bucket),
        });
        let amz_date = OffsetDateTime::now_utc()
            .format(format_description!("[year][month][day]T[hour][minute][second]Z"))
            .expect("a UTC timestamp always formats");
        let authorization = sigv4::authorization(
            &self.config.credentials,
            &self.config.region,
            &amz_date,
            &sigv4::Request {
                method,
                path: &path,
                query,
                headers: &[
                    ("host", &self.host),
                    ("x-amz-content-sha256", payload_sha256),
                    ("x-amz-date", &amz_date),
                ],
                payload_sha256,
            },
        );
        let mut url = format!("{}{path}", self.config.endpoint);
        if !query.is_empty() {
            url.push('?');
            url.push_str(&sigv4::canonical_query(query));
        }
        let headers = [
            ("authorization", authorization),
            ("x-amz-content-sha256", payload_sha256.to_owned()),
            ("x-amz-date", amz_date),
        ];
        (url, headers)
    }
}

/// Turns a non-2xx response into an error carrying the store's message.
fn check(response: Response<ureq::Body>) -> Result<Response<ureq::Body>, BackupError> {
    if response.status().is_success() {
        return Ok(response);
    }
    let status = response.status().as_u16();
    let body = response.into_body().read_to_string().unwrap_or_default();
    let message = xml_values(&body, "Message")
        .next()
        .or_else(|| xml_values(&body, "Code").next());
    let message = message.unwrap_or(body);
    Err(BackupError::Store { status, message })
}

/// The text of every `<tag>…</tag>` element in `xml`, unescaped.
///
/// S3 list responses are flat and machine-written, so this is all the XML
/// parsing they need.
fn xml_values<'a>(xml: &'a str, tag: &str) -> impl Iterator<Item = String> + 'a {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let mut rest = xml;
    std::iter::from_fn(move || {
        let start = rest.find(&open)? + open.len();
        let len = rest[start..].find(&close)?;
        let value = &rest[start..start + len];
        rest = &rest[start + len + close.len()..];
        Some(unescape(value))
    })
}

fn unescape(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_values_out_of_a_list_response() {
        let xml = "<ListBucketResult><IsTruncated>true</IsTruncated>\
            <Contents><Key>a/1</Key></Contents><Contents><Key>a/&amp;2</Key></Contents>\
            <NextContinuationToken>abc</NextContinuationToken></ListBucketResult>";
        assert_eq!(xml_values(xml, "Key").collect::<Vec<_>>(), ["a/1", "a/&2"]);
        assert_eq!(xml_values(xml, "IsTruncated").next().as_deref(), Some("true"));
        assert_eq!(xml_values(xml, "Missing").next(), None);
    }

    #[test]
    fn rejects_an_endpoint_without_a_scheme() {
        let config = StoreConfig {
            endpoint: "example.com".into(),
            bucket: "b".into(),
            region: "auto".into(),
            credentials: Credentials {
                access_key_id: "id".into(),
                secret_access_key: "secret".into(),
            },
        };
        assert!(matches!(Store::new(config), Err(BackupError::Config(_))));
    }
}
