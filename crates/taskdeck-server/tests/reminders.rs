//! Reminders relative to the due time, end to end.

mod support;

use axum::http::{Method, StatusCode};
use serde_json::json;
use support::TestApp;

async fn invalid(app: &TestApp, method: Method, uri: &str, body: serde_json::Value) -> String {
    let (status, problem) = app.send(method, uri, Some(body)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{uri}: {problem}");
    problem["field"].as_str().unwrap_or_default().to_owned()
}

#[tokio::test]
async fn a_task_with_a_due_time_is_reminded_at_it_by_default() {
    let app = TestApp::in_zone("America/Chicago");
    let task = app
        .post(
            "/v1/tasks",
            json!({ "title": "Call the vet", "due_date": "2030-01-10", "due_time": "15:00" }),
        )
        .await;
    assert_eq!(task["remind_before"], 0);
    assert_eq!(task["remind_at"], "2030-01-10T21:00:00.000Z");

    // No time, no reminder.
    let task = app
        .post(
            "/v1/tasks",
            json!({ "title": "Buy stamps", "due_date": "2030-01-10" }),
        )
        .await;
    assert!(task["remind_before"].is_null());
    assert!(task["remind_at"].is_null());
}

#[tokio::test]
async fn null_or_a_fixed_reminder_overrides_the_default() {
    let app = TestApp::in_zone("America/Chicago");
    let none = app
        .post(
            "/v1/tasks",
            json!({ "title": "A", "due_date": "2030-01-10", "due_time": "15:00", "remind_before": null }),
        )
        .await;
    assert!(none["remind_at"].is_null());
    let fixed = app
        .post(
            "/v1/tasks",
            json!({ "title": "B", "due_date": "2030-01-10", "due_time": "15:00",
                    "remind_at": "2030-01-09T15:00:00Z" }),
        )
        .await;
    assert_eq!(fixed["remind_at"], "2030-01-09T15:00:00.000Z");
    assert!(fixed["remind_before"].is_null());
}

#[tokio::test]
async fn a_relative_reminder_follows_the_due_time() {
    let app = TestApp::in_zone("America/Chicago");
    let task = app
        .task(
            json!({ "title": "Dentist", "due_date": "2030-01-10", "due_time": "15:00",
                      "remind_before": 10 }),
        )
        .await;
    let uri = format!("/v1/tasks/{task}");
    assert_eq!(app.get(&uri).await["remind_at"], "2030-01-10T20:50:00.000Z");

    let moved = app
        .patch(&uri, json!({ "due_date": "2030-01-11", "due_time": "09:30" }))
        .await;
    assert_eq!(moved["remind_before"], 10);
    assert_eq!(moved["remind_at"], "2030-01-11T15:20:00.000Z");

    // A fixed reminder replaces it, and stays put when the task moves.
    let fixed = app
        .patch(&uri, json!({ "remind_at": "2030-01-11T14:00:00Z" }))
        .await;
    assert!(fixed["remind_before"].is_null());
    let moved = app.patch(&uri, json!({ "due_time": "10:00" })).await;
    assert_eq!(moved["remind_at"], "2030-01-11T14:00:00.000Z");

    // Back to relative, then off.
    let relative = app.patch(&uri, json!({ "remind_before": 60 })).await;
    assert_eq!(relative["remind_at"], "2030-01-11T15:00:00.000Z");
    let off = app.patch(&uri, json!({ "remind_before": null })).await;
    assert!(off["remind_at"].is_null());
    assert!(off["remind_before"].is_null());

    // Changing the time of a task with no reminder doesn't add one.
    let moved = app.patch(&uri, json!({ "due_time": "11:00" })).await;
    assert!(moved["remind_at"].is_null());
}

#[tokio::test]
async fn gaining_a_due_time_adds_the_default_and_losing_it_drops_a_relative_one() {
    let app = TestApp::in_zone("America/Chicago");
    let task = app
        .task(json!({ "title": "Pick up the cake", "due_date": "2030-01-10" }))
        .await;
    let uri = format!("/v1/tasks/{task}");
    let timed = app.patch(&uri, json!({ "due_time": "17:00" })).await;
    assert_eq!(timed["remind_before"], 0);
    assert_eq!(timed["remind_at"], "2030-01-10T23:00:00.000Z");

    let untimed = app.patch(&uri, json!({ "due_time": null })).await;
    assert!(untimed["remind_before"].is_null());
    assert!(untimed["remind_at"].is_null());

    // Gaining a time along with an explicit "no reminder" keeps it off.
    let off = app
        .patch(&uri, json!({ "due_time": "17:00", "remind_before": null }))
        .await;
    assert!(off["remind_at"].is_null());
}

#[tokio::test]
async fn a_relative_reminder_moves_with_a_repeating_task() {
    let app = TestApp::in_zone("America/Chicago");
    // 9:00 CST on Monday 4 March 2030; clocks go forward on 10 March.
    let task = app
        .task(
            json!({ "title": "Standup", "due_date": "2030-03-04", "due_time": "09:00",
                      "recurrence": "every week", "remind_before": 15 }),
        )
        .await;
    let done = app.post(&format!("/v1/tasks/{task}/complete"), json!({})).await;
    assert_eq!(done["due_date"], "2030-03-11");
    // 8:45 CDT.
    assert_eq!(done["remind_at"], "2030-03-11T13:45:00.000Z");
}

#[tokio::test]
async fn bad_relative_reminders_are_rejected() {
    let app = TestApp::new();
    for body in [
        json!({ "title": "A", "due_date": "2030-01-10", "remind_before": 10 }),
        json!({ "title": "A", "due_date": "2030-01-10", "due_time": "09:00", "remind_before": 50000 }),
        json!({ "title": "A", "due_date": "2030-01-10", "due_time": "09:00", "remind_before": 5,
                "remind_at": "2030-01-10T08:00:00Z" }),
    ] {
        assert_eq!(
            invalid(&app, Method::POST, "/v1/tasks", body).await,
            "remind_before"
        );
    }
    let task = app.task(json!({ "title": "B", "due_date": "2030-01-10" })).await;
    let uri = format!("/v1/tasks/{task}");
    assert_eq!(
        invalid(&app, Method::PATCH, &uri, json!({ "remind_before": 5 })).await,
        "remind_before"
    );
}
