//! Planning a day, end to end: real router and database, a stand-in model.

mod support;

use std::sync::{Arc, Mutex};

use axum::http::{Method, StatusCode};
use jiff::civil::Date;
use serde_json::{Value, json};
use support::{TestApp, id};
use taskdeck_server::curator::CuratorError;
use taskdeck_server::planner::{DayBrief, DayModel, Planner, Proposal, Standing};

/// Answers with whatever `answer` makes of the brief, and keeps each brief.
struct Scripted {
    answer: fn(&DayBrief) -> Result<Value, CuratorError>,
    seen: Mutex<Vec<DayBrief>>,
}

impl DayModel for Scripted {
    fn plan_day(&self, brief: &DayBrief) -> Result<Proposal, CuratorError> {
        self.seen.lock().unwrap().push(brief.clone());
        let value = (self.answer)(brief)?;
        Ok(serde_json::from_value(value).unwrap())
    }
}

fn app_with(answer: fn(&DayBrief) -> Result<Value, CuratorError>, limit: u32) -> (TestApp, Arc<Scripted>) {
    let model = Arc::new(Scripted {
        answer,
        seen: Mutex::default(),
    });
    let planner = Planner::new(model.clone(), limit);
    (TestApp::with(|state| state.with_planner(planner)), model)
}

async fn today(app: &TestApp) -> Date {
    app.get("/v1/agenda").await["today"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap()
}

fn plus(day: Date, days: i64) -> String {
    day.checked_add(jiff::Span::new().days(days)).unwrap().to_string()
}

/// The id of the brief's task titled `title`.
fn task_id(brief: &DayBrief, title: &str) -> String {
    brief
        .tasks
        .iter()
        .find(|t| t.task.title == title)
        .unwrap_or_else(|| panic!("no task {title} in the brief"))
        .task
        .id
        .clone()
}

/// A plan for tomorrow that uses the tasks it was shown, and some nonsense.
#[allow(clippy::unnecessary_wraps)] // It stands in for a model, which can fail.
fn tomorrows_plan(brief: &DayBrief) -> Result<Value, CuratorError> {
    let report = task_id(brief, "Write report");
    let call = task_id(brief, "Call the bank");
    let later = plus(brief.date, 3);
    Ok(json!({
        "summary": "Report first, then calls.",
        "blocks": [
            { "task_id": report, "title": null, "start_time": "09:00", "minutes": 90, "reason": "overdue" },
            { "task_id": null, "title": "Lunch", "start_time": "12:00", "minutes": 45, "reason": "break" },
            // An id the model made up, a malformed time, a block past midnight,
            // and a block with neither task nor title: all dropped.
            { "task_id": "made-up", "title": null, "start_time": "13:00", "minutes": 30, "reason": "" },
            { "task_id": call, "title": null, "start_time": "1pm", "minutes": 30, "reason": "" },
            { "task_id": null, "title": "Late", "start_time": "23:45", "minutes": 30, "reason": "" },
            { "task_id": null, "title": null, "start_time": "15:00", "minutes": 30, "reason": "" },
        ],
        "defer": [
            { "task_id": call, "to_date": later, "reason": "no room" },
            { "task_id": report, "to_date": later, "reason": "already planned" },
            { "task_id": call, "to_date": brief.date.to_string(), "reason": "not later" },
        ],
    }))
}

#[tokio::test]
async fn without_a_key_planning_is_unavailable() {
    let app = TestApp::new();
    assert_eq!(app.get("/v1/plan").await, json!({ "available": false }));
    let (status, problem) = app
        .send(Method::POST, "/v1/plan", Some(json!({ "date": "2030-01-01" })))
        .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(problem["status"], 503);
    assert!(
        problem["detail"]
            .as_str()
            .unwrap()
            .contains("TASKDECK_CURATOR_API_KEY")
    );
}

#[tokio::test]
async fn a_plan_round_trips_and_keeps_only_what_holds_up() {
    let (app, model) = app_with(tomorrows_plan, 50);
    assert_eq!(app.get("/v1/plan").await, json!({ "available": true }));
    let today = today(&app).await;
    let tomorrow_day = today.tomorrow().unwrap();
    let tomorrow = tomorrow_day.to_string();
    app.task(json!({ "title": "Write report", "due_date": plus(today, -1), "priority": 3, "minutes": 90 }))
        .await;
    app.task(json!({ "title": "Call the bank", "due_date": tomorrow }))
        .await;

    let plan = app
        .post(
            "/v1/plan",
            json!({ "date": tomorrow, "guidance": "  calls after lunch  " }),
        )
        .await;
    let brief = model.seen.lock().unwrap()[0].clone();
    let report = task_id(&brief, "Write report");
    let call = task_id(&brief, "Call the bank");
    assert_eq!(
        plan,
        json!({
            "summary": "Report first, then calls.",
            "blocks": [
                { "task_id": report, "title": null, "start_time": "09:00", "minutes": 90, "reason": "overdue" },
                { "task_id": null, "title": "Lunch", "start_time": "12:00", "minutes": 45, "reason": "break" },
            ],
            "defer": [
                { "task_id": call, "to_date": plus(tomorrow_day, 3), "reason": "no room" },
            ],
        })
    );
    // What Claude was told: the day, the guidance, and no current time for
    // a day that isn't today.
    assert_eq!(brief.date, tomorrow_day);
    assert_eq!(brief.guidance.as_deref(), Some("calls after lunch"));
    assert_eq!(brief.now, None);
    assert!(brief.calendar_note.is_some(), "no calendar is connected");
    let prompt = brief.prompt();
    assert!(prompt.contains(r#""standing":"overdue""#), "{prompt}");
    assert!(prompt.contains(r#""minutes":90"#));
    // Nothing was written.
    assert_eq!(app.get("/v1/blocks").await, json!([]));
    assert_eq!(app.titles("").await, ["Call the bank", "Write report"]);
}

#[tokio::test]
async fn template_and_done_tasks_stay_out_of_the_brief() {
    let (app, model) = app_with(|_| Ok(json!({ "summary": "", "blocks": [], "defer": [] })), 50);
    let today = today(&app).await;
    let template = id(&app
        .post("/v1/lists", json!({ "name": "Morning", "template": true }))
        .await);
    app.task(json!({ "title": "Stretch", "list_id": template, "due_date": today.to_string() }))
        .await;
    app.task(json!({ "title": "Stretch later", "list_id": template }))
        .await;
    let done = app
        .task(json!({ "title": "Already done", "due_date": today.to_string() }))
        .await;
    app.post(&format!("/v1/tasks/{done}/complete"), json!({})).await;
    app.task(json!({ "title": "Old thing", "due_date": plus(today, -2) }))
        .await;
    app.task(json!({ "title": "Due today", "due_date": today.to_string(), "priority": 2 }))
        .await;
    app.task(json!({ "title": "Next week", "due_date": plus(today, 5) }))
        .await;
    app.task(json!({ "title": "Far off", "due_date": plus(today, 30) }))
        .await;
    app.task(json!({ "title": "Someday" })).await;

    app.post("/v1/plan", json!({ "date": today.to_string() })).await;
    let brief = model.seen.lock().unwrap()[0].clone();
    let seen: Vec<(&str, Standing)> = brief
        .tasks
        .iter()
        .map(|t| (t.task.title.as_str(), t.standing))
        .collect();
    assert_eq!(
        seen,
        [
            ("Old thing", Standing::Overdue),
            ("Due today", Standing::Due),
            ("Next week", Standing::Upcoming),
            ("Someday", Standing::Undated),
        ]
    );
    // Planning today tells Claude the time, so nothing lands in the past.
    assert!(brief.now.is_some());
}

#[tokio::test]
async fn bad_requests_failures_and_the_daily_limit() {
    let (app, _) = app_with(|_| Err(CuratorError::Reply("not JSON".into())), 2);
    let today = today(&app).await;

    let (status, problem) = app
        .send(Method::POST, "/v1/plan", Some(json!({ "date": plus(today, -1) })))
        .await;
    assert_eq!(
        (status, problem["field"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("date"))
    );
    let long = "x".repeat(2001);
    let (status, problem) = app
        .send(
            Method::POST,
            "/v1/plan",
            Some(json!({ "date": today.to_string(), "guidance": long })),
        )
        .await;
    assert_eq!(
        (status, problem["field"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("guidance"))
    );
    let (status, _) = app
        .send(Method::POST, "/v1/plan", Some(json!({ "date": "tomorrow" })))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // The model fails: 502, and the call still counts.
    for _ in 0..2 {
        let (status, problem) = app
            .send(
                Method::POST,
                "/v1/plan",
                Some(json!({ "date": today.to_string() })),
            )
            .await;
        assert_eq!(status, StatusCode::BAD_GATEWAY);
        assert!(problem["detail"].as_str().unwrap().contains("unusable reply"));
    }
    let (status, problem) = app
        .send(
            Method::POST,
            "/v1/plan",
            Some(json!({ "date": today.to_string() })),
        )
        .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert!(
        problem["detail"]
            .as_str()
            .unwrap()
            .contains("TASKDECK_PLAN_DAILY_LIMIT")
    );
}
