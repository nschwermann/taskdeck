//! The outbound HTTPS client shared by backups and the curator.
//!
//! Requests are blocking (`ureq`) and run on a short-lived blocking thread, so
//! the server's single async thread never waits on the network. TLS uses
//! `rustls` with the `ring` provider and compiled-in WebPKI roots, so the
//! container needs no CA bundle.

use std::sync::Arc;
use std::time::Duration;

use ureq::Agent;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

/// An agent whose requests give up after `timeout`, end to end. Error
/// statuses come back as responses, for the caller to read.
pub fn agent(timeout: Duration) -> Agent {
    // `ring` builds anywhere without cmake, which keeps the static musl
    // build simple. rustls deprecated it for lacking post-quantum key
    // exchange; that matters little for backups and API calls.
    #[allow(deprecated, reason = "ring is the provider that builds cleanly for musl")]
    let crypto = rustls::crypto::ring::default_provider();
    let tls = TlsConfig::builder()
        .provider(TlsProvider::Rustls)
        .root_certs(RootCerts::WebPki)
        .unversioned_rustls_crypto_provider(Arc::new(crypto))
        .build();
    Agent::config_builder()
        .tls_config(tls)
        .timeout_global(Some(timeout))
        .http_status_as_error(false)
        .build()
        .new_agent()
}
