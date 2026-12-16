//! End-to-end tests of `/mcp` and the OAuth sign-in that guards it, run
//! against the real router with a fake Google and a fake client document.

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Method, Request, StatusCode, header};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use taskdeck_server::db::Db;
use taskdeck_server::db::tokens::{self, TokenKind};
use taskdeck_server::http::{AppState, router};
use taskdeck_server::oauth::{Clients, OAuth, OAuthConfig, Upstream, pkce_challenge};
use tower::ServiceExt;

const PUBLIC: &str = "https://tasks.example.com";
const CLIENT_ID: &str = "https://claude.example.com/oauth/client.json";
const REDIRECT: &str = "https://claude.example.com/api/mcp/auth_callback";
const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";

/// Serves one client document, and signs in whoever the code names.
struct FakeUpstream;

impl Upstream for FakeUpstream {
    fn client_document(&self, url: &str) -> Result<String, String> {
        if url != CLIENT_ID {
            return Err("404".into());
        }
        Ok(json!({
            "client_id": CLIENT_ID,
            "client_name": "Claude",
            "redirect_uris": [REDIRECT, "http://localhost/callback"],
            "token_endpoint_auth_method": "none",
        })
        .to_string())
    }

    fn google_id_token(&self, code: &str, _verifier: &str, redirect_uri: &str) -> Result<String, String> {
        assert_eq!(redirect_uri, format!("{PUBLIC}/oauth/google/callback"));
        let claims = json!({
            "iss": "https://accounts.google.com",
            "aud": "google-client",
            "exp": jiff::Timestamp::now().as_second() + 300,
            "email": format!("{code}@example.com"),
            "email_verified": true,
        });
        let encode = |v: &Value| URL_SAFE_NO_PAD.encode(v.to_string());
        Ok(format!(
            "{}.{}.sig",
            encode(&json!({"alg": "RS256"})),
            encode(&claims)
        ))
    }
}

struct App {
    router: Router,
    state: AppState,
}

struct Reply {
    status: StatusCode,
    headers: HeaderMap,
    body: String,
}

impl Reply {
    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or(Value::Null)
    }

    fn location(&self) -> &str {
        self.headers[header::LOCATION].to_str().unwrap()
    }
}

/// The value of `name` in the query of `url`.
fn query_param(url: &str, name: &str) -> Option<String> {
    let query = url.split_once('?')?.1;
    serde_urlencoded::from_str::<Vec<(String, String)>>(query)
        .unwrap()
        .into_iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v)
}

impl App {
    fn new() -> Self {
        let config = OAuthConfig {
            public_url: PUBLIC.into(),
            google_client_id: "google-client".into(),
            google_client_secret: "google-secret".into(),
            allowed_emails: vec!["me@example.com".into()],
            clients: Clients::Only(vec![CLIENT_ID.into()]),
        };
        let state = AppState::new(Db::open_in_memory().unwrap())
            .with_oauth(OAuth::new(config, Arc::new(FakeUpstream)));
        Self {
            router: router(state.clone()),
            state,
        }
    }

    async fn send(&self, request: Request<Body>) -> Reply {
        let response = self.router.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        Reply {
            status,
            headers,
            body: String::from_utf8_lossy(&bytes).into_owned(),
        }
    }

    async fn get(&self, uri: &str, cookie: Option<&str>) -> Reply {
        let mut request = Request::builder().uri(uri);
        if let Some(cookie) = cookie {
            request = request.header(header::COOKIE, cookie);
        }
        self.send(request.body(Body::empty()).unwrap()).await
    }

    async fn form(&self, uri: &str, origin: Option<&str>, fields: &[(&str, &str)]) -> Reply {
        let mut request = Request::builder()
            .method(Method::POST)
            .uri(uri)
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
        if let Some(origin) = origin {
            request = request.header(header::ORIGIN, origin);
        }
        let body = serde_urlencoded::to_string(fields).unwrap();
        self.send(request.body(Body::from(body)).unwrap()).await
    }

    /// Sends one JSON-RPC request to `/mcp`.
    async fn rpc(&self, token: Option<&str>, method: &str, params: Value) -> Reply {
        let mut request = Request::builder()
            .method(Method::POST)
            .uri("/mcp")
            .header(header::HOST, "tasks.example.com")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::ACCEPT, "application/json, text/event-stream")
            .header("mcp-protocol-version", "2025-11-25");
        if let Some(token) = token {
            request = request.header(header::AUTHORIZATION, format!("Bearer {token}"));
        }
        let body = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
        self.send(request.body(Body::from(body.to_string())).unwrap())
            .await
    }

    /// Calls a tool and returns its result.
    async fn call(&self, token: &str, tool: &str, arguments: Value) -> Value {
        let reply = self
            .rpc(
                Some(token),
                "tools/call",
                json!({ "name": tool, "arguments": arguments }),
            )
            .await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
        reply.json()["result"].clone()
    }

    fn authorize_url(redirect: &str) -> String {
        let query = serde_urlencoded::to_string([
            ("response_type", "code"),
            ("client_id", CLIENT_ID),
            ("redirect_uri", redirect),
            ("state", "client-state"),
            ("code_challenge", &pkce_challenge(VERIFIER)),
            ("code_challenge_method", "S256"),
            ("resource", &format!("{PUBLIC}/mcp")),
            ("scope", "tasks offline_access"),
        ])
        .unwrap();
        format!("/oauth/authorize?{query}")
    }

    /// Runs the browser side of a sign-in as `who`, returning where the
    /// browser ends up.
    async fn sign_in(&self, who: &str) -> String {
        let consent = self.get(&Self::authorize_url(REDIRECT), None).await;
        assert_eq!(consent.status, StatusCode::OK, "{}", consent.body);
        assert!(consent.body.contains("Allow Claude to use your Taskdeck?"));
        assert!(consent.body.contains("claude.example.com"));
        let request = consent
            .body
            .split("name=request value=\"")
            .nth(1)
            .and_then(|rest| rest.split('"').next())
            .unwrap()
            .to_owned();

        let approved = self
            .form(
                "/oauth/authorize",
                Some(PUBLIC),
                &[("request", &request), ("decision", "approve")],
            )
            .await;
        assert_eq!(approved.status, StatusCode::SEE_OTHER);
        assert!(approved.location().starts_with("https://accounts.google.com/"));
        let state = query_param(approved.location(), "state").expect("a state for Google");
        let cookie = approved.headers[header::SET_COOKIE].to_str().unwrap();
        assert!(cookie.starts_with("__Host-taskdeck_oauth="), "{cookie}");
        assert!(cookie.contains("HttpOnly") && cookie.contains("Secure") && cookie.contains("SameSite=Lax"));
        assert!(cookie.contains("Path=/;"));
        let cookie = cookie.split(';').next().unwrap().to_owned();

        let back = self
            .get(
                &format!("/oauth/google/callback?state={state}&code={who}"),
                Some(&cookie),
            )
            .await;
        assert_eq!(back.status, StatusCode::SEE_OTHER, "{}", back.body);
        back.location().to_owned()
    }

    /// Signs in as the allowed account and exchanges the code for tokens.
    async fn tokens(&self) -> Value {
        let landed = self.sign_in("me").await;
        assert!(landed.starts_with(REDIRECT));
        assert_eq!(query_param(&landed, "state").as_deref(), Some("client-state"));
        assert_eq!(query_param(&landed, "iss").as_deref(), Some(PUBLIC));
        let code = query_param(&landed, "code").unwrap();
        let reply = self
            .form(
                "/oauth/token",
                None,
                &[
                    ("grant_type", "authorization_code"),
                    ("code", &code),
                    ("client_id", CLIENT_ID),
                    ("redirect_uri", REDIRECT),
                    ("code_verifier", VERIFIER),
                    ("resource", &format!("{PUBLIC}/mcp")),
                ],
            )
            .await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
        assert_eq!(reply.headers[header::CACHE_CONTROL], "no-store");

        // The code works only once.
        let again = self
            .form(
                "/oauth/token",
                None,
                &[
                    ("grant_type", "authorization_code"),
                    ("code", &code),
                    ("client_id", CLIENT_ID),
                    ("redirect_uri", REDIRECT),
                    ("code_verifier", VERIFIER),
                ],
            )
            .await;
        assert_eq!(again.json()["error"], "invalid_grant");
        reply.json()
    }
}

#[tokio::test]
async fn mcp_without_a_token_points_clients_to_the_oauth_metadata() {
    let app = App::new();
    let reply = app.rpc(None, "tools/list", json!({})).await;
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    let challenge = reply.headers[header::WWW_AUTHENTICATE].to_str().unwrap();
    assert!(challenge.contains(&format!(
        r#"resource_metadata="{PUBLIC}/.well-known/oauth-protected-resource/mcp""#
    )));
    assert!(!challenge.contains("invalid_token"));

    let reply = app.rpc(Some("tda_wrong"), "tools/list", json!({})).await;
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    assert!(
        reply.headers[header::WWW_AUTHENTICATE]
            .to_str()
            .unwrap()
            .contains(r#"error="invalid_token""#)
    );

    let resource = app
        .get("/.well-known/oauth-protected-resource/mcp", None)
        .await
        .json();
    assert_eq!(resource["resource"], format!("{PUBLIC}/mcp"));
    assert_eq!(resource["authorization_servers"], json!([PUBLIC]));

    let server = app
        .get("/.well-known/oauth-authorization-server", None)
        .await
        .json();
    assert_eq!(server["issuer"], PUBLIC);
    assert_eq!(server["token_endpoint"], format!("{PUBLIC}/oauth/token"));
    assert_eq!(server["client_id_metadata_document_supported"], true);
    assert_eq!(server["code_challenge_methods_supported"], json!(["S256"]));
    assert_eq!(server["token_endpoint_auth_methods_supported"], json!(["none"]));
}

#[tokio::test]
async fn the_tools_work_with_an_api_token() {
    let app = App::new();
    let (_, token) = app
        .state
        .db
        .write(|w| tokens::create(w, "assistant", TokenKind::Agent))
        .unwrap();

    let init = app
        .rpc(
            Some(&token),
            "initialize",
            json!({
                "protocolVersion": "2025-11-25",
                "capabilities": {},
                "clientInfo": { "name": "test", "version": "1" },
            }),
        )
        .await;
    assert_eq!(init.status, StatusCode::OK, "{}", init.body);
    assert_eq!(init.json()["result"]["serverInfo"]["name"], "taskdeck");

    let listed = app.rpc(Some(&token), "tools/list", json!({})).await.json();
    let names: Vec<&str> = listed["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert!(
        names.contains(&"create_task") && names.contains(&"delete_task"),
        "{names:?}"
    );

    let created = app
        .call(
            &token,
            "create_task",
            json!({ "title": "Renew passport", "priority": 3, "due_date": "2026-12-24" }),
        )
        .await;
    assert_eq!(created["isError"], false, "{created}");
    let task: Value = serde_json::from_str(created["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(task["created_by"], "assistant");
    let id = task["id"].as_str().unwrap();

    let done = app.call(&token, "complete_task", json!({ "id": id })).await;
    assert!(
        done["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains(r#""status":"done""#)
    );

    let open = app.call(&token, "list_tasks", json!({})).await;
    assert_eq!(open["content"][0]["text"], "[]");
    let all = app.call(&token, "list_tasks", json!({ "status": "all" })).await;
    assert!(
        all["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("Renew passport")
    );

    // Mistakes come back as tool errors the assistant can read.
    let bad = app
        .call(&token, "update_task", json!({ "id": id, "priority": 9 }))
        .await;
    assert_eq!(bad["isError"], true);
    let missing = app.call(&token, "get_task", json!({ "id": "nope" })).await;
    assert_eq!(missing["isError"], true);
    assert_eq!(missing["content"][0]["text"], "task not found");
}

#[tokio::test]
async fn a_full_sign_in_gives_tokens_that_work_only_on_mcp() {
    let app = App::new();
    let tokens = app.tokens().await;
    let access = tokens["access_token"].as_str().unwrap();
    assert_eq!(tokens["token_type"], "Bearer");
    assert_eq!(tokens["expires_in"], 3600);

    let created = app
        .call(access, "create_task", json!({ "title": "From Claude" }))
        .await;
    let task: Value = serde_json::from_str(created["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(task["created_by"], "Claude", "the client's name is the actor");

    // The REST API doesn't take MCP tokens.
    let v1 = app
        .send(
            Request::builder()
                .uri("/v1/tasks")
                .header(header::AUTHORIZATION, format!("Bearer {access}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(v1.status, StatusCode::UNAUTHORIZED);

    // Refreshing rotates the refresh token; replaying the old one ends the grant.
    let refresh = tokens["refresh_token"].as_str().unwrap();
    let refresh_with = |token: String| {
        let app = &app;
        async move {
            app.form(
                "/oauth/token",
                None,
                &[
                    ("grant_type", "refresh_token"),
                    ("refresh_token", &token),
                    ("client_id", CLIENT_ID),
                ],
            )
            .await
        }
    };
    let renewed = refresh_with(refresh.to_owned()).await;
    assert_eq!(renewed.status, StatusCode::OK, "{}", renewed.body);
    let new_access = renewed.json()["access_token"].as_str().unwrap().to_owned();
    assert_eq!(
        app.rpc(Some(&new_access), "tools/list", json!({})).await.status,
        StatusCode::OK
    );

    // Replaying the old refresh token is refused. At once, it's taken for a
    // retry and the grant survives; later, it ends the grant.
    let replayed = refresh_with(refresh.to_owned()).await;
    assert_eq!(replayed.status, StatusCode::BAD_REQUEST);
    assert_eq!(replayed.json()["error"], "invalid_grant");
    assert_eq!(
        app.rpc(Some(&new_access), "tools/list", json!({})).await.status,
        StatusCode::OK
    );
    app.state
        .db
        .read(|c| {
            Ok(c.execute(
                "UPDATE oauth_tokens SET used_at = '2020-01-01T00:00:00.000Z' WHERE used_at IS NOT NULL",
                [],
            )?)
        })
        .unwrap();
    let replayed = refresh_with(refresh.to_owned()).await;
    assert_eq!(replayed.json()["error"], "invalid_grant");
    assert_eq!(
        app.rpc(Some(&new_access), "tools/list", json!({})).await.status,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn only_allowed_google_accounts_get_a_code() {
    let app = App::new();
    let landed = app.sign_in("stranger").await;
    assert!(landed.starts_with(REDIRECT));
    assert_eq!(query_param(&landed, "error").as_deref(), Some("access_denied"));
    assert!(query_param(&landed, "code").is_none());
}

#[tokio::test]
async fn a_wrong_pkce_verifier_gets_no_tokens() {
    let app = App::new();
    let landed = app.sign_in("me").await;
    let code = query_param(&landed, "code").unwrap();
    let reply = app
        .form(
            "/oauth/token",
            None,
            &[
                ("grant_type", "authorization_code"),
                ("code", &code),
                ("client_id", CLIENT_ID),
                ("redirect_uri", REDIRECT),
                ("code_verifier", &"x".repeat(43)),
            ],
        )
        .await;
    assert_eq!(reply.json()["error"], "invalid_grant");
}

#[tokio::test]
async fn bad_clients_and_redirects_get_an_error_page_not_a_redirect() {
    let app = App::new();
    let unregistered = app
        .get(&App::authorize_url("https://evil.example.com/cb"), None)
        .await;
    assert_eq!(unregistered.status, StatusCode::BAD_REQUEST);
    assert!(unregistered.headers.get(header::LOCATION).is_none());

    // Only listed clients get as far as a fetch, let alone a redirect.
    let stranger = app
        .get(
            "/oauth/authorize?client_id=https://evil.example.com/c.json&redirect_uri=https://evil.example.com/cb&response_type=nope",
            None,
        )
        .await;
    assert_eq!(stranger.status, StatusCode::FORBIDDEN);
    assert!(stranger.headers.get(header::LOCATION).is_none());

    // A registered loopback redirect may use any port.
    let loopback = app
        .get(&App::authorize_url("http://localhost:43123/callback"), None)
        .await;
    assert_eq!(loopback.status, StatusCode::OK);
    assert_eq!(loopback.headers[header::X_FRAME_OPTIONS], "DENY");
    // `no-referrer` would make browsers send `Origin: null` with the form.
    assert_eq!(loopback.headers[header::REFERRER_POLICY], "same-origin");
}

#[tokio::test]
async fn approving_needs_the_consent_page_and_the_same_browser() {
    let app = App::new();
    let consent = app.get(&App::authorize_url(REDIRECT), None).await;
    let request = consent
        .body
        .split("name=request value=\"")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .unwrap()
        .to_owned();

    // A form posted from another site is refused.
    let forged = app
        .form(
            "/oauth/authorize",
            Some("https://evil.example.com"),
            &[("request", &request), ("decision", "approve")],
        )
        .await;
    assert_eq!(forged.status, StatusCode::FORBIDDEN);

    let approved = app
        .form(
            "/oauth/authorize",
            Some(PUBLIC),
            &[("request", &request), ("decision", "approve")],
        )
        .await;
    assert_eq!(approved.status, StatusCode::SEE_OTHER);
    let state = query_param(approved.location(), "state").unwrap();

    // Google's answer arriving in a browser without the cookie goes nowhere,
    // and doesn't use up the sign-in.
    let elsewhere = app
        .get(&format!("/oauth/google/callback?state={state}&code=me"), None)
        .await;
    assert_eq!(elsewhere.status, StatusCode::FORBIDDEN);
    let cookie = approved.headers[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned();
    let back = app
        .get(
            &format!("/oauth/google/callback?state={state}&code=me"),
            Some(&cookie),
        )
        .await;
    assert_eq!(back.status, StatusCode::SEE_OTHER);
    assert!(query_param(back.location(), "code").is_some());
}

#[tokio::test]
async fn cancelling_returns_access_denied_to_the_client() {
    let app = App::new();
    let consent = app.get(&App::authorize_url(REDIRECT), None).await;
    let request = consent
        .body
        .split("name=request value=\"")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .unwrap()
        .to_owned();
    let cancelled = app
        .form(
            "/oauth/authorize",
            Some(PUBLIC),
            &[("request", &request), ("decision", "deny")],
        )
        .await;
    assert_eq!(cancelled.status, StatusCode::SEE_OTHER);
    assert!(cancelled.location().starts_with(REDIRECT));
    assert_eq!(
        query_param(cancelled.location(), "error").as_deref(),
        Some("access_denied")
    );
}

#[tokio::test]
async fn an_assistant_can_repeat_tasks_and_plan_a_day() {
    let app = App::new();
    let (_, token) = app
        .state
        .db
        .write(|w| tokens::create(w, "assistant", TokenKind::Agent))
        .unwrap();
    let text = |result: &Value| -> Value {
        assert_eq!(result["isError"], false, "{result}");
        serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap()
    };

    let task = text(
        &app.call(
            &token,
            "create_task",
            json!({ "title": "Write report", "due_date": "2030-01-07", "recurrence": "every weekday", "priority": 3 }),
        )
        .await,
    );
    assert_eq!(task["recurrence"], "every weekday");
    let id = task["id"].as_str().unwrap();
    let skipped = text(
        &app.call(
            &token,
            "skip_task",
            json!({ "id": id, "occurrence": "2030-01-07" }),
        )
        .await,
    );
    assert_eq!(skipped["due_date"], "2030-01-08");

    let block = text(
        &app.call(
            &token,
            "create_block",
            json!({ "task_id": id, "date": "2030-01-08", "start": "09:00", "minutes": 120 }),
        )
        .await,
    );
    assert_eq!(block["is_protected"], true);
    let agenda = text(
        &app.call(&token, "get_agenda", json!({ "from": "2030-01-08" }))
            .await,
    );
    assert_eq!(agenda["blocks"][0]["title"], "Write report");
    assert_eq!(agenda["due"][0]["title"], "Write report");
}

#[tokio::test]
async fn an_assistant_can_build_a_template_and_apply_it() {
    let app = App::new();
    let (_, token) = app
        .state
        .db
        .write(|w| tokens::create(w, "assistant", TokenKind::Agent))
        .unwrap();
    let text = |result: &Value| -> Value {
        assert_eq!(result["isError"], false, "{result}");
        serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap()
    };

    let list = text(
        &app.call(
            &token,
            "create_list",
            json!({ "name": "Packing", "template": true }),
        )
        .await,
    );
    assert_eq!(list["template"], true);
    let list_id = list["id"].as_str().unwrap();
    text(
        &app.call(
            &token,
            "create_task",
            json!({ "title": "Passport", "list_id": list_id, "minutes": 5 }),
        )
        .await,
    );
    let applied = text(
        &app.call(
            &token,
            "apply_template",
            json!({ "id": list_id, "date": "2030-02-01", "start": "18:00" }),
        )
        .await,
    );
    assert_eq!(applied["tasks"][0]["title"], "Passport");
    assert_eq!(applied["tasks"][0]["due_date"], "2030-02-01");
    assert_eq!(applied["tasks"][0]["created_by"], "assistant");
    assert_eq!(applied["blocks"][0]["minutes"], 5);

    let routine = text(
        &app.call(
            &token,
            "update_list",
            json!({ "id": list_id, "recurrence": "every year on feb 1", "start_time": "18:00" }),
        )
        .await,
    );
    assert_eq!(routine["recurrence"], "every year on feb 1");
    assert_eq!(routine["start_time"], "18:00");
    assert!(routine["next_run"].is_string());

    let not_a_template = app
        .call(
            &token,
            "apply_template",
            json!({ "id": "nope", "date": "2030-02-01" }),
        )
        .await;
    assert_eq!(not_a_template["isError"], true);
}
