//! Repeating tasks, time blocks and the agenda, end to end.

mod support;

use axum::http::{Method, StatusCode};
use jiff::civil::Date;
use serde_json::{Value, json};
use support::{TestApp, id};

/// Today in the server's time zone, as the agenda reports it.
async fn today(app: &TestApp) -> Date {
    let agenda = app.get("/v1/agenda").await;
    agenda["today"].as_str().unwrap().parse().unwrap()
}

fn plus(day: Date, days: i64) -> String {
    day.checked_add(jiff::Span::new().days(days)).unwrap().to_string()
}

async fn events(app: &TestApp, task: &str) -> Vec<Value> {
    app.get(&format!("/v1/tasks/{task}/events"))
        .await
        .as_array()
        .unwrap()
        .clone()
}

async fn invalid(app: &TestApp, method: Method, uri: &str, body: Value) -> String {
    let (status, problem) = app.send(method, uri, Some(body)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{uri}: {problem}");
    problem["field"].as_str().unwrap_or_default().to_owned()
}

// ---------------------------------------------------------------------------
// Repeating tasks

#[tokio::test]
async fn completing_a_repeating_task_moves_it_on_once() {
    let app = TestApp::new();
    let today = today(&app).await;
    let task = app
        .post(
            "/v1/tasks",
            json!({ "title": "Stretch", "due_date": today.to_string(), "recurrence": "daily" }),
        )
        .await;
    assert_eq!(task["recurrence"], "every day");
    assert_eq!(task["next_due_date"], plus(today, 1));
    let task = id(&task);

    let done = app
        .post(
            &format!("/v1/tasks/{task}/complete"),
            json!({ "occurrence": today.to_string() }),
        )
        .await;
    assert_eq!(done["status"], "open");
    assert_eq!(done["due_date"], plus(today, 1));
    assert_eq!(done["next_due_date"], plus(today, 2));

    // A second device completing the same occurrence changes nothing.
    let again = app
        .post(
            &format!("/v1/tasks/{task}/complete"),
            json!({ "occurrence": today.to_string() }),
        )
        .await;
    assert_eq!(again["due_date"], plus(today, 1));

    let skipped = app
        .post(
            &format!("/v1/tasks/{task}/skip"),
            json!({ "occurrence": plus(today, 1) }),
        )
        .await;
    assert_eq!(skipped["due_date"], plus(today, 2));

    let history = events(&app, &task).await;
    let kinds: Vec<&str> = history.iter().map(|e| e["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["created", "completed", "skipped"]);
    assert_eq!(
        history[1]["data"],
        json!({ "occurrence": today.to_string(), "next": plus(today, 1) })
    );
}

#[tokio::test]
async fn a_client_that_sends_no_body_still_completes() {
    let app = TestApp::new();
    let task = app.task(json!({ "title": "x" })).await;
    let (status, done) = app
        .send(Method::POST, &format!("/v1/tasks/{task}/complete"), None)
        .await;
    assert_eq!((status, done["status"].as_str()), (StatusCode::OK, Some("done")));
}

#[tokio::test]
async fn early_completion_waits_for_the_next_slot() {
    let app = TestApp::new();
    let today = today(&app).await;
    let due = plus(today, 10);
    let task = app
        .task(json!({ "title": "Review", "due_date": due, "recurrence": "every week" }))
        .await;
    let done = app.post(&format!("/v1/tasks/{task}/complete"), json!({})).await;
    assert_eq!(done["due_date"], plus(today, 17));
    // `every week` was pinned to the due date's weekday.
    assert!(done["recurrence"].as_str().unwrap().starts_with("every week on "));
}

#[tokio::test]
async fn a_new_rule_starts_on_a_day_it_names() {
    let app = TestApp::new();
    let today = today(&app).await;
    // No due date: the first matching day from today.
    let daily = app
        .post(
            "/v1/tasks",
            json!({ "title": "Journal", "recurrence": "every day" }),
        )
        .await;
    assert_eq!(daily["due_date"], today.to_string());
    // A due date the rule doesn't name moves forward to one it does.
    let first = app
        .post(
            "/v1/tasks",
            json!({ "title": "Rent", "due_date": "2030-01-03", "recurrence": "every month on day 15" }),
        )
        .await;
    assert_eq!(first["due_date"], "2030-01-15");
}

#[tokio::test]
async fn repeating_tasks_follow_the_rules() {
    let app = TestApp::new();
    let parent = app.task(json!({ "title": "Parent" })).await;
    let field = invalid(
        &app,
        Method::POST,
        "/v1/tasks",
        json!({ "title": "Sub", "parent_id": parent, "recurrence": "daily" }),
    )
    .await;
    assert_eq!(field, "recurrence");
    // A rule that doesn't parse is refused like a bad date, with a hint.
    let (status, problem) = app
        .send(
            Method::POST,
            "/v1/tasks",
            Some(json!({ "title": "x", "recurrence": "sometimes" })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(problem["detail"].as_str().unwrap().contains("every"), "{problem}");

    let task = app
        .task(json!({ "title": "Gym", "due_date": "2030-01-07", "recurrence": "every mon,wed,fri" }))
        .await;
    let field = invalid(
        &app,
        Method::POST,
        &format!("/v1/tasks/{task}/move"),
        json!({ "parent_id": parent }),
    )
    .await;
    assert_eq!(field, "parent_id");

    // Clearing the due date ends the series.
    let cleared = app
        .patch(&format!("/v1/tasks/{task}"), json!({ "due_date": null }))
        .await;
    assert_eq!(cleared["recurrence"], Value::Null);

    // Only a repeating task can be skipped.
    let field = invalid(&app, Method::POST, &format!("/v1/tasks/{task}/skip"), json!({})).await;
    assert_eq!(field, "id");
}

#[tokio::test]
async fn the_last_occurrence_closes_the_task() {
    let app = TestApp::new();
    let today = today(&app).await;
    let task = app
        .task(json!({
            "title": "Course",
            "due_date": today.to_string(),
            "recurrence": format!("every day until {today}"),
        }))
        .await;
    let done = app.post(&format!("/v1/tasks/{task}/complete"), json!({})).await;
    assert_eq!(done["status"], "done");
    assert_eq!(events(&app, &task).await[1]["data"]["next"], Value::Null);
}

#[tokio::test]
async fn after_done_counts_from_today() {
    let app = TestApp::new();
    let today = today(&app).await;
    let task = app
        .post(
            "/v1/tasks",
            json!({ "title": "Water", "due_date": "2020-01-01", "recurrence": "every 3 days after done" }),
        )
        .await;
    assert_eq!(task["next_due_date"], Value::Null);
    let done = app
        .post(&format!("/v1/tasks/{}/complete", id(&task)), json!({}))
        .await;
    assert_eq!(done["due_date"], plus(today, 3));
}

#[tokio::test]
async fn the_reminder_keeps_its_clock_time_across_daylight_saving() {
    let app = TestApp::in_zone("America/Chicago");
    // Monday 4 March 2030 at 9:00 CST; clocks go forward on 10 March.
    let task = app
        .task(json!({
            "title": "Standup notes",
            "due_date": "2030-03-04",
            "recurrence": "every week",
            "remind_at": "2030-03-04T15:00:00Z",
        }))
        .await;
    let done = app.post(&format!("/v1/tasks/{task}/complete"), json!({})).await;
    assert_eq!(done["due_date"], "2030-03-11");
    // 9:00 CDT.
    assert_eq!(done["remind_at"], "2030-03-11T14:00:00.000Z");
}

#[tokio::test]
async fn subtasks_reopen_and_move_with_their_task() {
    let app = TestApp::new();
    let task = app
        .task(json!({ "title": "Weekly review", "due_date": "2030-01-07", "recurrence": "every week" }))
        .await;
    let sub = app
        .task(json!({ "title": "Inbox zero", "parent_id": task, "due_date": "2030-01-07" }))
        .await;
    app.post(&format!("/v1/tasks/{sub}/complete"), json!({})).await;
    app.post(&format!("/v1/tasks/{task}/complete"), json!({})).await;
    let sub = app.get(&format!("/v1/tasks/{sub}")).await;
    assert_eq!(sub["status"], "open");
    assert_eq!(sub["due_date"], "2030-01-14");
}

#[tokio::test]
async fn reopening_with_the_occurrence_undoes_a_completion() {
    let app = TestApp::new();
    let task = app
        .task(json!({ "title": "Pay card", "due_date": "2030-01-15", "recurrence": "monthly" }))
        .await;
    let done = app
        .post(
            &format!("/v1/tasks/{task}/complete"),
            json!({ "occurrence": "2030-01-15" }),
        )
        .await;
    assert_eq!(done["due_date"], "2030-02-15");
    // The wrong occurrence changes nothing.
    let wrong = app
        .post(
            &format!("/v1/tasks/{task}/reopen"),
            json!({ "occurrence": "2029-12-15" }),
        )
        .await;
    assert_eq!(wrong["due_date"], "2030-02-15");
    let undone = app
        .post(
            &format!("/v1/tasks/{task}/reopen"),
            json!({ "occurrence": "2030-01-15" }),
        )
        .await;
    assert_eq!(undone["due_date"], "2030-01-15");
    // Only once.
    let twice = app
        .post(
            &format!("/v1/tasks/{task}/reopen"),
            json!({ "occurrence": "2030-01-15" }),
        )
        .await;
    assert_eq!(twice["due_date"], "2030-01-15");
}

// ---------------------------------------------------------------------------
// Time blocks

#[tokio::test]
async fn blocks_belong_to_a_task_or_have_a_title() {
    let app = TestApp::new();
    let base = json!({ "date": "2030-01-07", "start": "09:00", "minutes": 60 });
    let field = invalid(&app, Method::POST, "/v1/blocks", base.clone()).await;
    assert_eq!(field, "title");

    let mut focus = base.clone();
    focus["title"] = json!("Focus");
    let block = app.post("/v1/blocks", focus).await;
    assert_eq!(block["title"], "Focus");
    assert_eq!(block["is_protected"], false);

    let mut late = base.clone();
    late["title"] = json!("Late");
    late["start"] = json!("23:30");
    assert_eq!(invalid(&app, Method::POST, "/v1/blocks", late).await, "minutes");

    let mut orphan = base;
    orphan["task_id"] = json!("nope");
    assert_eq!(invalid(&app, Method::POST, "/v1/blocks", orphan).await, "task_id");
}

#[tokio::test]
async fn high_priority_tasks_get_protected_time_unless_told_otherwise() {
    let app = TestApp::new();
    let urgent = app.task(json!({ "title": "Board deck", "priority": 3 })).await;
    let block = app
        .post(
            "/v1/blocks",
            json!({ "task_id": urgent, "date": "2030-01-07", "start": "09:00", "minutes": 180 }),
        )
        .await;
    assert_eq!(
        (block["protected"].clone(), block["is_protected"].clone()),
        (Value::Null, json!(true))
    );
    let opened = app
        .patch(
            &format!("/v1/blocks/{}", id(&block)),
            json!({ "protected": false }),
        )
        .await;
    assert_eq!(opened["is_protected"], false);
    let auto = app
        .patch(
            &format!("/v1/blocks/{}", id(&block)),
            json!({ "protected": null }),
        )
        .await;
    assert_eq!(auto["is_protected"], true);
}

#[tokio::test]
async fn the_agenda_expands_repeating_blocks_and_lists_what_is_due() {
    let app = TestApp::new();
    let report = app
        .task(json!({ "title": "Write report", "due_date": "2030-01-09", "priority": 2 }))
        .await;
    // Three hours every weekday until it's done; 2030-01-05 is a Saturday,
    // so the series starts on Monday the 7th.
    let block = app
        .post(
            "/v1/blocks",
            json!({
                "task_id": report, "date": "2030-01-05", "start": "09:00", "minutes": 180,
                "recurrence": "every weekday",
            }),
        )
        .await;
    assert_eq!(block["date"], "2030-01-07");
    let block = id(&block);
    app.post(
        "/v1/blocks",
        json!({ "title": "Gym", "date": "2030-01-08", "start": "07:00", "minutes": 60 }),
    )
    .await;
    app.post(
        &format!("/v1/blocks/{block}/skip"),
        json!({ "date": "2030-01-08" }),
    )
    .await;

    let agenda = app.get("/v1/agenda?from=2030-01-07&to=2030-01-09").await;
    let blocks: Vec<(String, String, String)> = agenda["blocks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| {
            (
                b["date"].as_str().unwrap().to_owned(),
                format!("{}-{}", b["start"].as_str().unwrap(), b["end"].as_str().unwrap()),
                b["title"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    let expected = [
        ("2030-01-07", "09:00-12:00", "Write report"),
        ("2030-01-08", "07:00-08:00", "Gym"),
        ("2030-01-09", "09:00-12:00", "Write report"),
    ];
    assert_eq!(
        blocks,
        expected.map(|(a, b, c)| (a.to_owned(), b.to_owned(), c.to_owned()))
    );
    let due: Vec<&str> = agenda["due"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["title"].as_str().unwrap())
        .collect();
    assert_eq!(due, ["Write report"]);
    // The range doesn't include today, so nothing is listed as overdue.
    assert_eq!(agenda["overdue"], json!([]));

    // Skipping a day the block doesn't happen on is refused.
    let field = invalid(
        &app,
        Method::POST,
        &format!("/v1/blocks/{block}/skip"),
        json!({ "date": "2030-01-12" }),
    )
    .await;
    assert_eq!(field, "date");

    let too_long = invalid(
        &app,
        Method::GET,
        "/v1/agenda?from=2030-01-01&to=2030-06-01",
        Value::Null,
    )
    .await;
    assert_eq!(too_long, "to");
}

#[tokio::test]
async fn the_agenda_for_today_lists_overdue_tasks() {
    let app = TestApp::new();
    app.task(json!({ "title": "Late", "due_date": "2020-01-01" }))
        .await;
    let agenda = app.get("/v1/agenda").await;
    assert_eq!(agenda["overdue"][0]["title"], "Late");
}

#[tokio::test]
async fn finishing_a_task_ends_its_repeating_blocks_and_deleting_removes_them() {
    let app = TestApp::new();
    let today = today(&app).await;
    let task = app.task(json!({ "title": "Thesis" })).await;
    let past = app
        .post(
            "/v1/blocks",
            json!({
                "task_id": task, "date": plus(today, -7), "start": "09:00", "minutes": 120,
                "recurrence": "every day",
            }),
        )
        .await;
    let future = app
        .post(
            "/v1/blocks",
            json!({
                "task_id": task, "date": plus(today, 7), "start": "09:00", "minutes": 120,
                "recurrence": "every day",
            }),
        )
        .await;
    let since = app.get("/v1/changes").await["cursor"].as_i64().unwrap();
    app.post(&format!("/v1/tasks/{task}/complete"), json!({})).await;

    let ended = app.get(&format!("/v1/blocks/{}", id(&past))).await;
    assert_eq!(ended["recurrence"], format!("every day until {today}"));
    let (status, _) = app
        .send(Method::GET, &format!("/v1/blocks/{}", id(&future)), None)
        .await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "a series not yet started goes away"
    );

    let changes = app.get(&format!("/v1/changes?since={since}")).await;
    assert_eq!(changes["blocks"].as_array().unwrap().len(), 2);

    app.send(Method::DELETE, &format!("/v1/tasks/{task}"), None).await;
    let changes = app.get("/v1/changes").await;
    assert!(
        changes["blocks"]
            .as_array()
            .unwrap()
            .iter()
            .all(|b| !b["deleted_at"].is_null())
    );
}

#[tokio::test]
async fn blocks_need_a_token() {
    let app = TestApp::new();
    for (method, uri) in [
        (Method::GET, "/v1/blocks"),
        (Method::POST, "/v1/blocks"),
        (Method::PATCH, "/v1/blocks/x"),
        (Method::DELETE, "/v1/blocks/x"),
        (Method::POST, "/v1/blocks/x/skip"),
        (Method::POST, "/v1/tasks/x/skip"),
        (Method::GET, "/v1/agenda"),
    ] {
        let (status, _) = app.send_as(None, method.clone(), uri, None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{method} {uri}");
    }
}
