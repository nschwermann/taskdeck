//! Task length, template lists and routines, end to end.

mod support;

use axum::http::{Method, StatusCode};
use jiff::civil::Date;
use serde_json::{Value, json};
use support::{TestApp, id};
use taskdeck_server::db::templates;

/// Today in the server's time zone, as the agenda reports it.
async fn today(app: &TestApp) -> Date {
    let agenda = app.get("/v1/agenda").await;
    agenda["today"].as_str().unwrap().parse().unwrap()
}

fn plus(day: Date, days: i64) -> Date {
    day.checked_add(jiff::Span::new().days(days)).unwrap()
}

/// The status and problem's `field` of a request that must fail.
async fn refused(app: &TestApp, method: Method, uri: &str, body: Value) -> (StatusCode, String) {
    let (status, problem) = app.send(method, uri, Some(body)).await;
    assert!(status.is_client_error(), "{uri}: {status} {problem}");
    (status, problem["field"].as_str().unwrap_or_default().to_owned())
}

async fn inbox(app: &TestApp) -> String {
    id(&app.get("/v1/lists").await[0])
}

/// Open tasks with `routine_id` set to `routine`, as `(title, due_date)`.
async fn copies(app: &TestApp, routine: &str) -> Vec<(String, String)> {
    app.get("/v1/tasks")
        .await
        .as_array()
        .unwrap()
        .iter()
        .filter(|t| t["routine_id"] == routine)
        .map(|t| {
            (
                t["title"].as_str().unwrap().to_owned(),
                t["due_date"].as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect()
}

/// A template called `name` with three tasks: "Stretch" (10 minutes, with
/// a subtask), "Coffee" (no length) and "Standup" (at 09:30, 15 minutes).
async fn morning(app: &TestApp, name: &str, extra: Value) -> String {
    let mut body = json!({ "name": name, "template": true });
    body.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    let list = id(&app.post("/v1/lists", body).await);
    // New tasks go first, so add them last to first.
    let anyday = "2026-01-01";
    app.task(
        json!({ "title": "Standup", "list_id": list, "due_date": anyday, "due_time": "09:30",
        "minutes": 15, "remind_before": 5 }),
    )
    .await;
    app.task(json!({ "title": "Coffee", "list_id": list, "priority": 2, "tags": ["home"] }))
        .await;
    let stretch = app
        .task(
            json!({ "title": "Stretch", "list_id": list, "minutes": 10, "notes": "Hips too",
            "due_date": anyday, "recurrence": "every day" }),
        )
        .await;
    app.task(json!({ "title": "Neck", "parent_id": stretch })).await;
    let done = app
        .task(json!({ "title": "Done sub", "parent_id": stretch }))
        .await;
    app.post(&format!("/v1/tasks/{done}/complete"), json!({})).await;
    list
}

// ---------------------------------------------------------------------------
// Task length

#[tokio::test]
async fn a_task_has_an_optional_length() {
    let app = TestApp::new();
    let task = app
        .post("/v1/tasks", json!({ "title": "Read", "minutes": 45 }))
        .await;
    assert_eq!(task["minutes"], 45);
    let task = id(&task);

    let changed = app
        .patch(&format!("/v1/tasks/{task}"), json!({ "minutes": 90 }))
        .await;
    assert_eq!(changed["minutes"], 90);
    // Leaving it out keeps it; `null` clears it.
    let kept = app
        .patch(&format!("/v1/tasks/{task}"), json!({ "title": "Read more" }))
        .await;
    assert_eq!(kept["minutes"], 90);
    let cleared = app
        .patch(&format!("/v1/tasks/{task}"), json!({ "minutes": null }))
        .await;
    assert_eq!(cleared["minutes"], Value::Null);

    for minutes in [0, 4, 1441] {
        let (status, field) = refused(
            &app,
            Method::POST,
            "/v1/tasks",
            json!({ "title": "x", "minutes": minutes }),
        )
        .await;
        assert_eq!(
            (status, field.as_str()),
            (StatusCode::UNPROCESSABLE_ENTITY, "minutes"),
            "{minutes}"
        );
    }
    let events = app.get(&format!("/v1/tasks/{task}/events")).await;
    assert_eq!(events[1]["data"]["fields"], json!(["minutes"]));
}

// ---------------------------------------------------------------------------
// Templates

#[tokio::test]
async fn applying_a_template_copies_its_open_tasks_in_order() {
    let app = TestApp::new();
    let inbox = inbox(&app).await;
    let template = morning(&app, "Morning", json!({})).await;
    let day = plus(today(&app).await, 3).to_string();

    let (status, applied) = app
        .send(
            Method::POST,
            &format!("/v1/lists/{template}/apply"),
            Some(json!({ "date": day })),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{applied}");
    let tasks = applied["tasks"].as_array().unwrap();
    let titles: Vec<&str> = tasks.iter().map(|t| t["title"].as_str().unwrap()).collect();
    assert_eq!(
        titles,
        ["Stretch", "Neck", "Coffee", "Standup"],
        "done subtasks stay behind"
    );
    assert_eq!(applied["blocks"], json!([]), "no start, no blocks");

    let stretch = &tasks[0];
    assert_eq!(stretch["list_id"], inbox);
    assert_eq!(stretch["due_date"], day);
    assert_eq!(stretch["recurrence"], Value::Null);
    assert_eq!(stretch["notes"], "Hips too");
    assert_eq!(stretch["minutes"], 10);
    assert_eq!(stretch["created_by"], "test");
    assert_eq!(stretch["routine_id"], Value::Null);
    assert_eq!(tasks[1]["parent_id"], stretch["id"]);
    assert_eq!(
        tasks[1]["due_date"],
        Value::Null,
        "an undated subtask stays undated"
    );
    assert_eq!(tasks[2]["priority"], 2);
    assert_eq!(tasks[2]["tags"], json!(["home"]));
    assert_eq!(tasks[3]["due_time"], "09:30");
    assert_eq!(tasks[3]["remind_before"], 5);

    // In the inbox they keep the template's order.
    let inbox_titles = app.titles(&format!("list_id={inbox}")).await;
    assert_eq!(inbox_titles, ["Stretch", "Neck", "Coffee", "Standup"]);
    // The template is untouched.
    assert_eq!(app.titles(&format!("list_id={template}")).await.len(), 4);

    let history = app.get(&format!("/v1/tasks/{}/events", id(stretch))).await;
    assert_eq!(history[0]["data"]["template"], template);
}

#[tokio::test]
async fn applying_with_a_start_lays_out_blocks_until_midnight() {
    let app = TestApp::new();
    let template = morning(&app, "Morning", json!({})).await;
    let day = plus(today(&app).await, 1).to_string();

    let applied = app
        .post(
            &format!("/v1/lists/{template}/apply"),
            json!({ "date": day, "start": "07:00" }),
        )
        .await;
    let blocks: Vec<(String, String, u64)> = applied["blocks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| {
            (
                b["task_id"].as_str().unwrap().to_owned(),
                b["start"].as_str().unwrap().to_owned(),
                b["minutes"].as_u64().unwrap(),
            )
        })
        .collect();
    let task = |n: usize| applied["tasks"][n]["id"].as_str().unwrap().to_owned();
    // Stretch for its 10 minutes, then Coffee for the default 30; Standup
    // has its own time, and subtasks get no block.
    assert_eq!(
        blocks,
        [(task(0), "07:00".into(), 10), (task(2), "07:10".into(), 30)]
    );
    assert_eq!(applied["blocks"][0]["date"], day);

    // Late in the day the blocks stop at midnight.
    let late = app
        .post(
            &format!("/v1/lists/{template}/apply"),
            json!({ "date": day, "start": "23:45" }),
        )
        .await;
    assert_eq!(late["blocks"].as_array().unwrap().len(), 1, "{late}");
    assert_eq!(late["blocks"][0]["start"], "23:45");
    assert_eq!(
        late["tasks"].as_array().unwrap().len(),
        4,
        "every task is still copied"
    );
}

#[tokio::test]
async fn only_templates_apply_and_only_into_ordinary_lists() {
    let app = TestApp::new();
    let inbox = inbox(&app).await;
    let template = morning(&app, "Morning", json!({})).await;
    let other = id(&app
        .post("/v1/lists", json!({ "name": "Packing", "template": true }))
        .await);
    let errands = id(&app.post("/v1/lists", json!({ "name": "Errands" })).await);
    let day = json!({ "date": "2030-01-01" });

    let (status, field) = refused(
        &app,
        Method::POST,
        &format!("/v1/lists/{inbox}/apply"),
        day.clone(),
    )
    .await;
    assert_eq!((status, field.as_str()), (StatusCode::UNPROCESSABLE_ENTITY, "id"));
    let into_template = json!({ "date": "2030-01-01", "list_id": other });
    let (status, field) = refused(
        &app,
        Method::POST,
        &format!("/v1/lists/{template}/apply"),
        into_template,
    )
    .await;
    assert_eq!(
        (status, field.as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, "list_id")
    );
    let (status, _) = app
        .send(Method::POST, "/v1/lists/nope/apply", Some(day.clone()))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // An explicit target, then the default: the first list that isn't a
    // template, even when a template comes first.
    let applied = app
        .post(
            &format!("/v1/lists/{template}/apply"),
            json!({ "date": "2030-01-01", "list_id": errands }),
        )
        .await;
    assert_eq!(applied["tasks"][0]["list_id"], errands);
    app.patch(&format!("/v1/lists/{inbox}"), json!({ "template": true }))
        .await;
    let applied = app.post(&format!("/v1/lists/{template}/apply"), day).await;
    assert_eq!(applied["tasks"][0]["list_id"], errands);
    let plain = app.post("/v1/tasks", json!({ "title": "Where?" })).await;
    assert_eq!(
        plain["list_id"], errands,
        "new tasks go to the inbox, not a template"
    );

    // The last ordinary list can't become a template, or be deleted.
    let (status, _) = refused(
        &app,
        Method::PATCH,
        &format!("/v1/lists/{errands}"),
        json!({ "template": true }),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = app
        .send(Method::DELETE, &format!("/v1/lists/{errands}"), None)
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn template_tasks_are_never_due() {
    let app = TestApp::new();
    let template = morning(&app, "Morning", json!({})).await;
    let today = today(&app).await;
    let past = plus(today, -2).to_string();
    app.task(json!({ "title": "Old template item", "list_id": template, "due_date": past }))
        .await;
    app.task(json!({ "title": "Real overdue", "due_date": past }))
        .await;

    let agenda = app.get("/v1/agenda").await;
    let overdue: Vec<&str> = agenda["overdue"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["title"].as_str().unwrap())
        .collect();
    assert_eq!(overdue, ["Real overdue"]);
    assert_eq!(app.titles(&format!("due_by={today}")).await, ["Real overdue"]);
    // Listing the template itself still shows them.
    assert_eq!(app.titles(&format!("list_id={template}")).await.len(), 5);
}

#[tokio::test]
async fn list_fields_are_checked_and_synced() {
    let app = TestApp::new();
    let inbox = inbox(&app).await;
    let (_, field) = refused(
        &app,
        Method::POST,
        "/v1/lists",
        json!({ "name": "x", "recurrence": "daily" }),
    )
    .await;
    assert_eq!(field, "recurrence", "only a template repeats");
    let (_, field) = refused(
        &app,
        Method::POST,
        "/v1/lists",
        json!({ "name": "x", "start_time": "07:00" }),
    )
    .await;
    assert_eq!(field, "start_time");
    let after_done = json!({ "name": "x", "template": true, "recurrence": "every 2 days after done" });
    let (_, field) = refused(&app, Method::POST, "/v1/lists", after_done).await;
    assert_eq!(field, "recurrence");

    let cursor = app.get("/v1/changes").await["cursor"].as_i64().unwrap();
    let list = app
        .post("/v1/lists", json!({ "name": "Packing", "template": true }))
        .await;
    assert_eq!(list["template"], true);
    assert_eq!(list["next_run"], Value::Null);
    let changes = app.get(&format!("/v1/changes?since={cursor}")).await;
    assert_eq!(changes["lists"][0]["template"], true);

    // Unmarking a template ends its routine.
    let list = id(&list);
    let routine = app
        .patch(
            &format!("/v1/lists/{list}"),
            json!({ "recurrence": "every saturday", "start_time": "08:00" }),
        )
        .await;
    assert_eq!(routine["recurrence"], "every week on sat");
    let plain = app
        .patch(&format!("/v1/lists/{list}"), json!({ "template": false }))
        .await;
    assert_eq!(
        (
            &plain["template"],
            &plain["recurrence"],
            &plain["start_time"],
            &plain["next_run"]
        ),
        (&json!(false), &Value::Null, &Value::Null, &Value::Null)
    );
    assert_eq!(app.get(&format!("/v1/lists/{inbox}")).await["template"], false);
}

// ---------------------------------------------------------------------------
// Routines

/// Makes a daily "Morning" routine with blocks from 07:00, and lets the
/// next read run it. Returns the routine, today and the feed's cursor from
/// just before the run.
async fn ran_today(app: &TestApp) -> (String, Date, i64) {
    let today = today(app).await;
    let cursor = app.get("/v1/changes").await["cursor"].as_i64().unwrap();
    let routine = morning(
        app,
        "Morning",
        json!({ "recurrence": "every day", "start_time": "07:00" }),
    )
    .await;
    let list = app.get(&format!("/v1/lists/{routine}")).await;
    assert_eq!(list["recurrence"], "every day");
    assert_eq!(list["next_run"], today.to_string(), "it starts today");
    app.get("/v1/tasks").await;
    (routine, today, cursor)
}

/// The routine's copies, as `(title, due_date)`, each due on `day` but the
/// undated subtask.
fn fresh(day: Date) -> Vec<(String, String)> {
    let day = day.to_string();
    vec![
        ("Stretch".to_owned(), day.clone()),
        ("Neck".to_owned(), String::new()),
        ("Coffee".to_owned(), day.clone()),
        ("Standup".to_owned(), day),
    ]
}

#[tokio::test]
async fn a_routine_runs_once_on_its_day() {
    let app = TestApp::new();
    let (routine, today, _) = ran_today(&app).await;

    // Copies due today in the inbox, made by the routine, with blocks.
    assert_eq!(copies(&app, &routine).await, fresh(today));
    let created = app.get("/v1/tasks").await;
    let stretch = created
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["routine_id"] == routine && t["title"] == "Stretch")
        .unwrap()
        .clone();
    assert_eq!(stretch["created_by"], templates::ACTOR);
    let cursor = app.get("/v1/changes").await["cursor"].as_i64().unwrap();
    let agenda = app.get("/v1/agenda").await;
    let starts: Vec<&str> = agenda["blocks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["start"].as_str().unwrap())
        .collect();
    assert_eq!(starts, ["07:00", "07:10"]);
    let list = app.get(&format!("/v1/lists/{routine}")).await;
    assert_eq!(list["next_run"], plus(today, 1).to_string());

    // Reads that follow, the agenda's and the feed's included, don't run it again.
    app.get("/v1/agenda").await;
    let changes = app.get(&format!("/v1/changes?since={cursor}")).await;
    assert_eq!(changes["tasks"], json!([]));
    assert_eq!(copies(&app, &routine).await.len(), 4);

    // Changing the rule the day it ran starts it tomorrow, not again today.
    let list = app
        .patch(
            &format!("/v1/lists/{routine}"),
            json!({ "recurrence": "every 2 days" }),
        )
        .await;
    assert_eq!(list["next_run"], plus(today, 1).to_string());
    app.get("/v1/tasks").await;
    assert_eq!(copies(&app, &routine).await.len(), 4);
}

#[tokio::test]
async fn the_next_run_clears_the_leftovers() {
    let app = TestApp::new();
    let (routine, today, cursor) = ran_today(&app).await;

    // Tomorrow: Coffee was done; the rest of today's copies are left over.
    let coffee = app
        .get("/v1/tasks")
        .await
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["routine_id"] == routine && t["title"] == "Coffee")
        .map(id)
        .unwrap();
    app.post(&format!("/v1/tasks/{coffee}/complete"), json!({})).await;
    let tomorrow = plus(today, 1);
    let runs = app.state.db.write(|w| templates::run_due(w, tomorrow)).unwrap();
    assert_eq!((runs.len(), runs[0].removed, runs[0].created), (1, 2, 4));
    assert_eq!(
        copies(&app, &routine).await,
        fresh(tomorrow),
        "only the new copies are open"
    );
    let done = app.get(&format!("/v1/tasks/{coffee}")).await;
    assert_eq!(done["status"], "done", "a finished copy stays");

    // The feed reports the deletions, subtasks and blocks included.
    let changes = app.get(&format!("/v1/changes?since={cursor}")).await;
    let mut deleted: Vec<&str> = changes["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|t| !t["deleted_at"].is_null())
        .map(|t| t["title"].as_str().unwrap())
        .collect();
    deleted.sort_unstable();
    assert_eq!(deleted, ["Neck", "Standup", "Stretch"]);
    assert!(
        changes["blocks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|b| !b["deleted_at"].is_null())
    );
    assert_eq!(
        app.get(&format!("/v1/lists/{routine}")).await["next_run"],
        plus(today, 2).to_string()
    );

    // Run again the same day: nothing happens.
    let again = app.state.db.write(|w| templates::run_due(w, tomorrow)).unwrap();
    assert_eq!(again, []);
}

#[tokio::test]
async fn missed_days_are_not_back_filled() {
    let app = TestApp::new();
    let today = today(&app).await;
    let routine = morning(&app, "Morning", json!({ "recurrence": "every day" })).await;
    app.get("/v1/tasks").await;
    assert_eq!(copies(&app, &routine).await.len(), 4);

    // Nobody asks for five days.
    let later = plus(today, 5);
    let runs = app.state.db.write(|w| templates::run_due(w, later)).unwrap();
    assert_eq!((runs[0].removed, runs[0].created), (3, 4));
    let dues: Vec<String> = copies(&app, &routine)
        .await
        .into_iter()
        .map(|(_, due)| due)
        .collect();
    assert_eq!(
        dues,
        [
            later.to_string(),
            String::new(),
            later.to_string(),
            later.to_string()
        ]
    );
    assert_eq!(
        app.get(&format!("/v1/lists/{routine}")).await["next_run"],
        plus(today, 6).to_string()
    );
}

#[tokio::test]
async fn a_day_the_rule_skips_only_clears_leftovers() {
    let app = TestApp::new();
    let today = today(&app).await;
    let routine = morning(&app, "Morning", json!({ "recurrence": "every 2 days" })).await;
    app.get("/v1/changes").await;
    assert_eq!(copies(&app, &routine).await.len(), 4);

    let tomorrow = plus(today, 1);
    // Nothing is due tomorrow (next_run is the day after), so nothing runs.
    let runs = app.state.db.write(|w| templates::run_due(w, tomorrow)).unwrap();
    assert_eq!(runs, []);

    // Three days on, past the run on day 2: the leftovers go, then day 3
    // isn't a day the rule names, so nothing new comes.
    let day3 = plus(today, 3);
    let runs = app.state.db.write(|w| templates::run_due(w, day3)).unwrap();
    assert_eq!((runs[0].removed, runs[0].created), (3, 0));
    assert_eq!(copies(&app, &routine).await, []);
    assert_eq!(
        app.get(&format!("/v1/lists/{routine}")).await["next_run"],
        plus(today, 4).to_string()
    );
}

#[tokio::test]
async fn a_routine_that_runs_out_stops() {
    let app = TestApp::new();
    let today = today(&app).await;
    let rule = format!("every day until {today}");
    let routine = morning(&app, "Once", json!({ "recurrence": rule })).await;
    app.get("/v1/agenda").await;
    assert_eq!(copies(&app, &routine).await.len(), 4);
    let list = app.get(&format!("/v1/lists/{routine}")).await;
    assert_eq!(list["next_run"], Value::Null);
    assert_eq!(list["recurrence"], rule);
}

#[tokio::test]
async fn two_reads_at_once_run_a_routine_once() {
    let app = TestApp::new();
    let routine = morning(&app, "Morning", json!({ "recurrence": "every day" })).await;
    let db = &app.state.db;
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| templates::catch_up(db));
        }
    });
    assert_eq!(copies(&app, &routine).await.len(), 4);
}
