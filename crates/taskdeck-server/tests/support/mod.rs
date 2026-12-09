//! A test client that drives the real router in memory, no sockets involved.
//! Each test binary uses a different part of it.
#![allow(dead_code)]

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use http_body_util::BodyExt;
use serde_json::Value;
use taskdeck_server::db::Db;
use taskdeck_server::db::tokens::{self, TokenKind};
use taskdeck_server::http::{AppState, router};
use tower::ServiceExt;

pub struct TestApp {
    router: Router,
    pub state: AppState,
    token: String,
}

impl TestApp {
    /// A fresh in-memory server with one device token named `test`.
    pub fn new() -> Self {
        Self::with(|state| state)
    }

    /// Like [`TestApp::new`], letting `configure` change the state first.
    pub fn with(configure: impl FnOnce(AppState) -> AppState) -> Self {
        Self::with_db(Db::open_in_memory().unwrap(), configure)
    }

    /// Like [`TestApp::new`], in the IANA time zone `zone`.
    pub fn in_zone(zone: &str) -> Self {
        let zone = jiff::tz::TimeZone::get(zone).unwrap();
        Self::with_db(Db::open_in_memory().unwrap().with_time_zone(zone), |state| state)
    }

    /// Like [`TestApp::with`], in the time zone `zone`.
    pub fn with_zone(zone: jiff::tz::TimeZone, configure: impl FnOnce(AppState) -> AppState) -> Self {
        Self::with_db(Db::open_in_memory().unwrap().with_time_zone(zone), configure)
    }

    fn with_db(db: Db, configure: impl FnOnce(AppState) -> AppState) -> Self {
        let state = configure(AppState::new(db));
        let (_, token) = state
            .db
            .write(|w| tokens::create(w, "test", TokenKind::Device))
            .unwrap();
        Self {
            router: router(state.clone()),
            state,
            token,
        }
    }

    /// Creates another token and returns its secret.
    pub fn token(&self, name: &str, kind: TokenKind) -> String {
        self.state.db.write(|w| tokens::create(w, name, kind)).unwrap().1
    }

    /// Sends a request with the default token.
    pub async fn send(&self, method: Method, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
        self.send_as(Some(&self.token), method, uri, body).await
    }

    /// Sends a request with `token`, or none.
    pub async fn send_as(
        &self,
        token: Option<&str>,
        method: Method,
        uri: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut request = Request::builder().method(method).uri(uri);
        if let Some(token) = token {
            request = request.header(header::AUTHORIZATION, format!("Bearer {token}"));
        }
        let request = match body {
            Some(json) => request
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(json.to_string())),
            None => request.body(Body::empty()),
        }
        .unwrap();
        let response = self.router.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let json = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes)
                .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into_owned()))
        };
        (status, json)
    }

    pub async fn get(&self, uri: &str) -> Value {
        let (status, body) = self.send(Method::GET, uri, None).await;
        assert_eq!(status, StatusCode::OK, "GET {uri}: {body}");
        body
    }

    pub async fn post(&self, uri: &str, body: Value) -> Value {
        let (status, json) = self.send(Method::POST, uri, Some(body)).await;
        assert!(status.is_success(), "POST {uri}: {status} {json}");
        json
    }

    pub async fn patch(&self, uri: &str, body: Value) -> Value {
        let (status, json) = self.send(Method::PATCH, uri, Some(body)).await;
        assert_eq!(status, StatusCode::OK, "PATCH {uri}: {json}");
        json
    }

    /// Creates a task and returns its id.
    pub async fn task(&self, body: Value) -> String {
        id(&self.post("/v1/tasks", body).await)
    }

    /// The titles `GET /v1/tasks?<query>` returns, in order.
    pub async fn titles(&self, query: &str) -> Vec<String> {
        self.get(&format!("/v1/tasks?{query}"))
            .await
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["title"].as_str().unwrap().to_owned())
            .collect()
    }
}

pub fn id(value: &Value) -> String {
    value["id"].as_str().expect("an id").to_owned()
}
