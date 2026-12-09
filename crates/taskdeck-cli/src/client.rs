//! A small blocking client for the Taskdeck API.
//!
//! Requests and responses use the `taskdeck-core` wire types, so the CLI and
//! the server can't disagree about the shape of a task. TLS is `rustls` with
//! compiled-in WebPKI roots, the same stack the server uses for backups.

use std::sync::Arc;
use std::time::Duration;

use serde::Serialize;
use serde::de::DeserializeOwned;
use taskdeck_core::api::{Category, List, MoveTask, NewTask, Problem, Project, Task, TaskPatch, TaskQuery};
use ureq::Agent;
use ureq::http::Response;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

use crate::config::Config;
use crate::error::CliError;

/// How long one request may take, end to end.
const TIMEOUT: Duration = Duration::from_secs(30);

/// An authenticated connection to one server.
pub struct Client {
    agent: Agent,
    url: String,
    authorization: String,
}

impl Client {
    /// Builds a client for the configured server.
    pub fn new(config: &Config) -> Self {
        #[allow(
            deprecated,
            reason = "ring builds everywhere without cmake; see the server's backup store"
        )]
        let crypto = rustls::crypto::ring::default_provider();
        let tls = TlsConfig::builder()
            .provider(TlsProvider::Rustls)
            .root_certs(RootCerts::WebPki)
            .unversioned_rustls_crypto_provider(Arc::new(crypto))
            .build();
        let agent = Agent::config_builder()
            .tls_config(tls)
            .timeout_global(Some(TIMEOUT))
            .http_status_as_error(false)
            .user_agent(concat!("taskdeck-cli/", env!("CARGO_PKG_VERSION")))
            .build()
            .new_agent();
        Self {
            agent,
            url: config.url.clone(),
            authorization: format!("Bearer {}", config.token),
        }
    }

    /// `GET /v1/lists`
    pub fn lists(&self) -> Result<Vec<List>, CliError> {
        self.get("/v1/lists", &[])
    }

    /// `GET /v1/projects`
    pub fn projects(&self) -> Result<Vec<Project>, CliError> {
        self.get("/v1/projects", &[])
    }

    /// `GET /v1/categories`
    pub fn categories(&self) -> Result<Vec<Category>, CliError> {
        self.get("/v1/categories", &[])
    }

    /// `GET /v1/tasks` with filters.
    pub fn tasks(&self, query: &TaskQuery) -> Result<Vec<Task>, CliError> {
        let mut params = Vec::new();
        let mut push = |key: &'static str, value: Option<&str>| {
            if let Some(value) = value {
                params.push((key, value.to_owned()));
            }
        };
        push("list_id", query.list_id.as_deref());
        push(
            "status",
            query.status.map(|s| match s {
                taskdeck_core::api::StatusFilter::Open => "open",
                taskdeck_core::api::StatusFilter::Done => "done",
                taskdeck_core::api::StatusFilter::All => "all",
            }),
        );
        push("project_id", query.project_id.as_deref());
        push("category_id", query.category_id.as_deref());
        push("tag", query.tag.as_deref());
        push(
            "due_by",
            query.due_by.as_ref().map(taskdeck_core::DueDate::as_str),
        );
        push("external_id", query.external_id.as_deref());
        self.get("/v1/tasks", &params)
    }

    /// `GET /v1/tasks/{id}`
    pub fn task(&self, id: &str) -> Result<Task, CliError> {
        self.get(&format!("/v1/tasks/{}", segment(id)), &[])
    }

    /// `POST /v1/tasks`
    pub fn create_task(&self, task: &NewTask) -> Result<Task, CliError> {
        self.send("POST", "/v1/tasks", Some(task))
    }

    /// `PATCH /v1/tasks/{id}`
    pub fn update_task(&self, id: &str, patch: &TaskPatch) -> Result<Task, CliError> {
        self.send("PATCH", &format!("/v1/tasks/{}", segment(id)), Some(patch))
    }

    /// `POST /v1/tasks/{id}/move`
    pub fn move_task(&self, id: &str, to: &MoveTask) -> Result<Task, CliError> {
        self.send("POST", &format!("/v1/tasks/{}/move", segment(id)), Some(to))
    }

    /// `POST /v1/tasks/{id}/complete`
    pub fn complete(&self, id: &str) -> Result<Task, CliError> {
        self.send::<(), _>("POST", &format!("/v1/tasks/{}/complete", segment(id)), None)
    }

    /// `POST /v1/tasks/{id}/reopen`
    pub fn reopen(&self, id: &str) -> Result<Task, CliError> {
        self.send::<(), _>("POST", &format!("/v1/tasks/{}/reopen", segment(id)), None)
    }

    /// `DELETE /v1/tasks/{id}`
    pub fn delete_task(&self, id: &str) -> Result<(), CliError> {
        let url = format!("{}/v1/tasks/{}", self.url, segment(id));
        let response = self
            .agent
            .delete(&url)
            .header("Authorization", &self.authorization)
            .call()
            .map_err(|source| CliError::Network {
                url: url.clone(),
                source,
            })?;
        if response.status().is_success() {
            Ok(())
        } else {
            Err(failure(response))
        }
    }

    fn get<T: DeserializeOwned>(&self, path: &str, params: &[(&str, String)]) -> Result<T, CliError> {
        let url = format!("{}{path}", self.url);
        let mut request = self
            .agent
            .get(&url)
            .header("Authorization", &self.authorization)
            .header("Accept", "application/json");
        for (key, value) in params {
            request = request.query(*key, value);
        }
        let response = request.call().map_err(|source| CliError::Network {
            url: url.clone(),
            source,
        })?;
        decode(response)
    }

    fn send<B: Serialize, T: DeserializeOwned>(
        &self,
        method: &str,
        path: &str,
        body: Option<&B>,
    ) -> Result<T, CliError> {
        let url = format!("{}{path}", self.url);
        let bytes = match body {
            Some(body) => serde_json::to_vec(body).expect("API types always serialize"),
            None => Vec::new(),
        };
        let request = match method {
            "POST" => self.agent.post(&url),
            "PATCH" => self.agent.patch(&url),
            other => unreachable!("no {other} requests carry a body here"),
        };
        let response = request
            .header("Authorization", &self.authorization)
            .header("Accept", "application/json")
            .header("Content-Type", "application/json")
            .send(&bytes[..])
            .map_err(|source| CliError::Network {
                url: url.clone(),
                source,
            })?;
        decode(response)
    }
}

/// Percent-encodes an id for use as one path segment. Ids are UUIDs, but a
/// mistyped one shouldn't be able to change the path.
fn segment(id: &str) -> String {
    id.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b == b'-' {
                char::from(b).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

fn decode<T: DeserializeOwned>(response: Response<ureq::Body>) -> Result<T, CliError> {
    if !response.status().is_success() {
        return Err(failure(response));
    }
    let status = response.status().as_u16();
    let body = read_body(response);
    serde_json::from_str(&body).map_err(|_| CliError::Unexpected {
        status,
        body: snippet(&body),
    })
}

/// Turns an error response into a problem, or describes it if it isn't one.
fn failure(response: Response<ureq::Body>) -> CliError {
    let status = response.status().as_u16();
    let body = read_body(response);
    match serde_json::from_str::<Problem>(&body) {
        Ok(problem) => CliError::Api(problem),
        Err(_) => CliError::Unexpected {
            status,
            body: snippet(&body),
        },
    }
}

fn read_body(mut response: Response<ureq::Body>) -> String {
    response.body_mut().read_to_string().unwrap_or_default()
}

fn snippet(body: &str) -> String {
    let body = body.trim();
    match body.char_indices().nth(200) {
        Some((cut, _)) => format!("{}…", &body[..cut]),
        None => body.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_cannot_escape_their_path_segment() {
        assert_eq!(segment("0193a1b2-c3d4"), "0193a1b2-c3d4");
        assert_eq!(segment("../lists"), "%2E%2E%2Flists");
        assert_eq!(segment("a b?c"), "a%20b%3Fc");
    }

    #[test]
    fn long_bodies_are_cut() {
        let long = "x".repeat(500);
        assert_eq!(snippet(&long).chars().count(), 201);
        assert_eq!(snippet(" short "), "short");
    }
}
