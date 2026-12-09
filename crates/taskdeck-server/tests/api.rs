//! End-to-end tests of the HTTP API, run against the real router and an
//! in-memory database.

mod support;

use axum::http::{Method, StatusCode};
use serde_json::json;
use support::{TestApp, id};
use taskdeck_server::db::tokens::TokenKind;

// ---------------------------------------------------------------------------
// Auth and errors

#[tokio::test]
async fn health_needs_no_token_but_v1_does() {
    let app = TestApp::new();
    let (status, body) = app.send_as(None, Method::GET, "/healthz", None).await;
    assert_eq!((status, body.as_str()), (StatusCode::OK, Some("ok")));

    let (status, body) = app.send_as(None, Method::GET, "/v1/lists", None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["status"], 401);

    let (status, _) = app
        .send_as(Some("tdk_nope"), Method::GET, "/v1/lists", None)
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn every_v1_route_needs_a_token() {
    let app = TestApp::new();
    let routes = [
        (Method::GET, "/v1/lists"),
        (Method::POST, "/v1/lists"),
        (Method::GET, "/v1/lists/x"),
        (Method::PATCH, "/v1/lists/x"),
        (Method::DELETE, "/v1/lists/x"),
        (Method::GET, "/v1/tasks"),
        (Method::POST, "/v1/tasks"),
        (Method::GET, "/v1/tasks/x"),
        (Method::PATCH, "/v1/tasks/x"),
        (Method::DELETE, "/v1/tasks/x"),
        (Method::POST, "/v1/tasks/x/complete"),
        (Method::POST, "/v1/tasks/x/reopen"),
        (Method::POST, "/v1/tasks/x/move"),
        (Method::GET, "/v1/tasks/x/events"),
        (Method::POST, "/v1/tasks/x/events"),
        (Method::GET, "/v1/projects"),
        (Method::POST, "/v1/projects"),
        (Method::GET, "/v1/projects/x"),
        (Method::PATCH, "/v1/projects/x"),
        (Method::DELETE, "/v1/projects/x"),
        (Method::GET, "/v1/categories"),
        (Method::POST, "/v1/categories"),
        (Method::GET, "/v1/categories/x"),
        (Method::PATCH, "/v1/categories/x"),
        (Method::DELETE, "/v1/categories/x"),
        (Method::GET, "/v1/changes?since=0"),
    ];
    for (method, uri) in routes {
        let body = (method == Method::POST || method == Method::PATCH).then(|| json!({}));
        let (status, _) = app.send_as(None, method.clone(), uri, body).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{method} {uri}");
    }
}

#[tokio::test]
async fn oversized_input_is_refused() {
    let app = TestApp::new();
    // Too big to read at all: refused before it's parsed.
    let (status, body) = app
        .send(
            Method::POST,
            "/v1/tasks",
            Some(json!({ "title": "x".repeat(200_000) })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(
        body["detail"]
            .as_str()
            .unwrap_or_default()
            .contains("length limit"),
        "{body}"
    );

    let (status, _) = app
        .send(
            Method::POST,
            "/v1/tasks",
            Some(json!({ "title": "Imported", "external_id": "x".repeat(600) })),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    let task = app.task(json!({ "title": "Launch me" })).await;
    let (status, _) = app
        .send(
            Method::POST,
            &format!("/v1/tasks/{task}/events"),
            Some(json!({ "kind": "agent_launched", "data": { "blob": "x".repeat(5000) } })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn errors_are_problem_details() {
    let app = TestApp::new();
    let (status, body) = app.send(Method::GET, "/v1/tasks/missing", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["title"], "Not Found");
    assert_eq!(body["detail"], "task not found");

    let (status, body) = app
        .send(Method::POST, "/v1/tasks", Some(json!({ "title": "   " })))
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["field"], "title");

    let (status, _) = app
        .send(
            Method::POST,
            "/v1/tasks",
            Some(json!({ "title": "x", "due_date": "2026-02-30" })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, _) = app.send(Method::GET, "/nowhere", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

// ---------------------------------------------------------------------------
// Lists

#[tokio::test]
async fn a_new_database_has_an_inbox_and_keeps_at_least_one_list() {
    let app = TestApp::new();
    let lists = app.get("/v1/lists").await;
    assert_eq!(lists.as_array().unwrap().len(), 1);
    assert_eq!(lists[0]["name"], "Inbox");

    let inbox = id(&lists[0]);
    let (status, _) = app
        .send(Method::DELETE, &format!("/v1/lists/{inbox}"), None)
        .await;
    assert_eq!(status, StatusCode::CONFLICT);

    let errands = id(&app.post("/v1/lists", json!({ "name": "Errands" })).await);
    app.task(json!({ "title": "Buy stamps", "list_id": errands }))
        .await;
    let (status, _) = app
        .send(Method::DELETE, &format!("/v1/lists/{errands}"), None)
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(
        app.titles("status=all").await.is_empty(),
        "the list's tasks go with it"
    );
}

// ---------------------------------------------------------------------------
// Tasks

#[tokio::test]
async fn new_tasks_go_first_and_subtasks_go_last() {
    let app = TestApp::new();
    let older = app.task(json!({ "title": "older" })).await;
    app.task(json!({ "title": "newer" })).await;
    app.task(json!({ "title": "step 1", "parent_id": older })).await;
    app.task(json!({ "title": "step 2", "parent_id": older })).await;

    assert_eq!(app.titles("").await, ["newer", "older", "step 1", "step 2"]);
}

#[tokio::test]
async fn created_tasks_record_who_made_them() {
    let app = TestApp::new();
    let agent = app.token("claude", TokenKind::Agent);
    let (status, task) = app
        .send_as(
            Some(&agent),
            Method::POST,
            "/v1/tasks",
            Some(json!({ "title": "Draft the README" })),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(task["created_by"], "claude");
    assert_eq!(task["status"], "open");
    assert_eq!(task["priority"], 0);
    assert_eq!(task["tags"], json!([]));
}

#[tokio::test]
async fn patch_sets_clears_and_leaves_alone() {
    let app = TestApp::new();
    let task = app
        .task(json!({
            "title": "Dentist", "notes": "Bring the form",
            "due_date": "2026-12-24", "due_time": "09:30", "priority": 2,
            "tags": ["health", "health", "call"]
        }))
        .await;
    let uri = format!("/v1/tasks/{task}");
    assert_eq!(
        app.get(&uri).await["tags"],
        json!(["health", "call"]),
        "duplicates dropped"
    );

    // Absent fields stay; clearing the date also clears the time.
    let after = app.patch(&uri, json!({ "due_date": null })).await;
    assert_eq!(after["due_date"], json!(null));
    assert_eq!(after["due_time"], json!(null));
    assert_eq!(after["notes"], "Bring the form");
    assert_eq!(after["priority"], 2);

    // A time without a date breaks a rule.
    let (status, body) = app
        .send(Method::PATCH, &uri, Some(json!({ "due_time": "10:00" })))
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["field"], "due_time");

    // A patch that changes nothing writes nothing.
    let rev = app.get(&uri).await["rev"].clone();
    let same = app.patch(&uri, json!({ "title": "Dentist" })).await;
    assert_eq!(same["rev"], rev);
}

#[tokio::test]
async fn completing_and_reopening_is_recorded_in_history() {
    let app = TestApp::new();
    let task = app.task(json!({ "title": "Ship it" })).await;

    let done = app.post(&format!("/v1/tasks/{task}/complete"), json!(null)).await;
    assert_eq!(done["status"], "done");
    assert!(done["completed_at"].is_string());
    assert!(app.titles("").await.is_empty(), "open is the default filter");
    assert_eq!(app.titles("status=done").await, ["Ship it"]);

    let open = app.post(&format!("/v1/tasks/{task}/reopen"), json!(null)).await;
    assert_eq!(open["completed_at"], json!(null));

    app.post(
        &format!("/v1/tasks/{task}/events"),
        json!({ "kind": "agent_launched", "data": { "workspace": "app" } }),
    )
    .await;
    let history = app.get(&format!("/v1/tasks/{task}/events")).await;
    let kinds: Vec<_> = history
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["kind"].clone())
        .collect();
    assert_eq!(
        kinds,
        [
            json!("created"),
            json!("completed"),
            json!("reopened"),
            json!("agent_launched")
        ]
    );
    assert_eq!(history[3]["actor"], "test");
    assert_eq!(history[3]["data"]["workspace"], "app");
}

#[tokio::test]
async fn subtasks_nest_one_level_deep() {
    let app = TestApp::new();
    let parent = app.task(json!({ "title": "parent" })).await;
    let child = app.task(json!({ "title": "child", "parent_id": parent })).await;

    let (status, body) = app
        .send(
            Method::POST,
            "/v1/tasks",
            Some(json!({ "title": "grandchild", "parent_id": child })),
        )
        .await;
    assert_eq!(
        (status, body["field"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("parent_id"))
    );

    let other = app.task(json!({ "title": "other" })).await;
    let (status, _) = app
        .send(
            Method::POST,
            &format!("/v1/tasks/{parent}/move"),
            Some(json!({ "parent_id": other })),
        )
        .await;
    assert_eq!(
        status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "a parent can't become a subtask"
    );
}

#[tokio::test]
async fn moving_places_after_a_sibling_and_survives_crowding() {
    let app = TestApp::new();
    let anchor = app.task(json!({ "title": "anchor" })).await;
    let mut moved = Vec::new();
    // Each move lands directly after the anchor, halving the gap there. Twenty
    // of them exhaust it, which forces at least one re-spacing of the group.
    for n in 0..20 {
        let task = app.task(json!({ "title": format!("t{n}") })).await;
        app.post(&format!("/v1/tasks/{task}/move"), json!({ "after": anchor }))
            .await;
        moved.push(format!("t{n}"));
    }
    let mut expected = vec!["anchor".to_owned()];
    expected.extend(moved.into_iter().rev());
    assert_eq!(app.titles("").await, expected);

    // No `after` means first.
    let last = app.titles("").await.last().cloned().unwrap();
    let tasks = app.get("/v1/tasks").await;
    let last_id = id(tasks
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["title"] == last)
        .unwrap());
    app.post(&format!("/v1/tasks/{last_id}/move"), json!({})).await;
    assert_eq!(app.titles("").await[0], last);
}

#[tokio::test]
async fn subtasks_follow_their_parent_to_another_list() {
    let app = TestApp::new();
    let work = id(&app.post("/v1/lists", json!({ "name": "Work" })).await);
    let parent = app.task(json!({ "title": "parent" })).await;
    let child = app.task(json!({ "title": "child", "parent_id": parent })).await;

    app.post(&format!("/v1/tasks/{parent}/move"), json!({ "list_id": work }))
        .await;
    assert_eq!(
        app.get(&format!("/v1/tasks/{child}")).await["list_id"],
        work.as_str()
    );
    assert_eq!(app.titles(&format!("list_id={work}")).await, ["parent", "child"]);
}

#[tokio::test]
async fn deleting_a_task_deletes_its_subtasks() {
    let app = TestApp::new();
    let parent = app.task(json!({ "title": "parent" })).await;
    let child = app.task(json!({ "title": "child", "parent_id": parent })).await;
    let (status, _) = app
        .send(Method::DELETE, &format!("/v1/tasks/{parent}"), None)
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = app.send(Method::GET, &format!("/v1/tasks/{child}"), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn filters_combine() {
    let app = TestApp::new();
    let project = id(&app
        .post("/v1/projects", json!({ "slug": "app", "color": "blue" }))
        .await);
    app.task(json!({ "title": "a", "project_id": project, "tags": ["urgent"], "due_date": "2026-12-01" }))
        .await;
    app.task(json!({ "title": "b", "project_id": project, "due_date": "2026-12-31" }))
        .await;
    app.task(json!({ "title": "c", "tags": ["urgent"] })).await;

    assert_eq!(app.titles(&format!("project_id={project}")).await, ["b", "a"]);
    assert_eq!(app.titles("tag=urgent").await, ["c", "a"]);
    assert_eq!(app.titles("due_by=2026-12-08").await, ["a"]);
    assert_eq!(
        app.titles(&format!("project_id={project}&tag=urgent")).await,
        ["a"]
    );
}

#[tokio::test]
async fn external_ids_are_unique_and_findable() {
    let app = TestApp::new();
    app.task(json!({ "title": "imported", "external_id": "google:abc" }))
        .await;
    let (status, _) = app
        .send(
            Method::POST,
            "/v1/tasks",
            Some(json!({ "title": "again", "external_id": "google:abc" })),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(app.titles("external_id=google:abc").await, ["imported"]);
}

// ---------------------------------------------------------------------------
// Projects and categories

#[tokio::test]
async fn label_slugs_are_unique_and_deleting_a_label_untags_tasks() {
    let app = TestApp::new();
    let admin = app
        .post("/v1/categories", json!({ "slug": "admin", "color": "orange" }))
        .await;
    assert_eq!(admin["name"], "admin", "name defaults to the slug");
    let (status, _) = app
        .send(Method::POST, "/v1/categories", Some(json!({ "slug": "admin" })))
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = app
        .send(Method::POST, "/v1/categories", Some(json!({ "slug": "Admin" })))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let admin = id(&admin);
    let task = app.task(json!({ "title": "taxes", "category_id": admin })).await;
    let (status, _) = app
        .send(Method::DELETE, &format!("/v1/categories/{admin}"), None)
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(
        app.get(&format!("/v1/tasks/{task}")).await["category_id"],
        json!(null)
    );

    // The slug is free again.
    app.post("/v1/categories", json!({ "slug": "admin" })).await;
}

#[tokio::test]
async fn tasks_can_only_reference_live_labels() {
    let app = TestApp::new();
    let (status, body) = app
        .send(
            Method::POST,
            "/v1/tasks",
            Some(json!({ "title": "x", "project_id": "nope" })),
        )
        .await;
    assert_eq!(
        (status, body["field"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("project_id"))
    );
}

// ---------------------------------------------------------------------------
// Sync

#[tokio::test]
async fn changes_feed_returns_writes_after_the_cursor_including_deletions() {
    let app = TestApp::new();
    let full = app.get("/v1/changes").await;
    assert_eq!(full["lists"].as_array().unwrap().len(), 1, "the Inbox");
    let cursor = full["cursor"].as_i64().unwrap();

    let nothing = app.get(&format!("/v1/changes?since={cursor}")).await;
    assert_eq!(nothing["cursor"], cursor);
    assert_eq!(nothing["tasks"], json!([]));

    let keep = app.task(json!({ "title": "keep" })).await;
    let drop = app.task(json!({ "title": "drop" })).await;
    app.send(Method::DELETE, &format!("/v1/tasks/{drop}"), None).await;

    let delta = app.get(&format!("/v1/changes?since={cursor}")).await;
    assert!(delta["cursor"].as_i64().unwrap() > cursor);
    let tasks = delta["tasks"].as_array().unwrap();
    assert_eq!(tasks.len(), 2);
    let deleted = tasks.iter().find(|t| t["id"] == drop.as_str()).unwrap();
    assert!(deleted["deleted_at"].is_string());
    let kept = tasks.iter().find(|t| t["id"] == keep.as_str()).unwrap();
    assert_eq!(kept["deleted_at"], json!(null));

    let again = app.get(&format!("/v1/changes?since={}", delta["cursor"])).await;
    assert_eq!(again["tasks"], json!([]));
}
