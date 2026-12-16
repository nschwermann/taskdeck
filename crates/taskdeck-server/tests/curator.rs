//! The curator, end to end: real router and database, a stand-in model.

mod support;

use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use axum::http::Method;
use jiff::tz::TimeZone;
use serde_json::{Value, json};
use support::TestApp;
use taskdeck_server::curator::{self, Brief, Curator, CuratorError, Model, Outcome, Suggestion};
use taskdeck_server::db::tokens::TokenKind;

/// Answers every task the same way, and remembers the titles it was shown.
/// With a gate, each answer waits until the test lets it through.
struct Scripted {
    answer: Mutex<Suggestion>,
    seen: Mutex<Vec<String>>,
    gate: Option<Mutex<mpsc::Receiver<()>>>,
}

impl Model for Scripted {
    fn suggest(&self, brief: &Brief) -> Result<Suggestion, CuratorError> {
        self.seen.lock().unwrap().push(brief.task.title.clone());
        if let Some(gate) = &self.gate {
            gate.lock().unwrap().recv().unwrap();
        }
        Ok(self.answer.lock().unwrap().clone())
    }
}

fn app_with(model: Arc<Scripted>) -> TestApp {
    TestApp::with(|state| {
        let curator = Curator::start(state.db.clone(), model, TimeZone::UTC, 100);
        state.with_curator(curator)
    })
}

fn tidy() -> Suggestion {
    Suggestion {
        title: Some("Call the dentist".into()),
        due_date: Some("2026-12-10".into()),
        due_time: Some("15:00".into()),
        priority: Some(3),
        ..Suggestion::default()
    }
}

/// Waits until the curator has edited task `id`.
async fn curated(app: &TestApp, id: &str) -> Value {
    for _ in 0..500 {
        let events = app.get(&format!("/v1/tasks/{id}/events")).await;
        if events.as_array().unwrap().iter().any(|e| e["actor"] == "curator") {
            return app.get(&format!("/v1/tasks/{id}")).await;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("task {id} was never curated");
}

#[tokio::test]
async fn tasks_typed_on_a_device_get_tidied() {
    let model = Arc::new(Scripted {
        answer: Mutex::new(tidy()),
        seen: Mutex::default(),
        gate: None,
    });
    let app = app_with(model.clone());
    let id = app
        .task(json!({ "title": "call the dentist thursday 3pm URGENT" }))
        .await;

    let task = curated(&app, &id).await;
    assert_eq!(task["title"], "Call the dentist");
    assert_eq!(task["due_date"], "2026-12-10");
    assert_eq!(task["due_time"], "15:00");
    assert_eq!(task["priority"], 3);
    // Gaining a due time brings the default reminder, at that time.
    assert_eq!(task["remind_before"], 0);

    let events = app.get(&format!("/v1/tasks/{id}/events")).await;
    let edit = events.as_array().unwrap().last().unwrap();
    assert_eq!(edit["kind"], "updated");
    assert_eq!(edit["data"]["title_was"], "call the dentist thursday 3pm URGENT");
    assert_eq!(
        edit["data"]["fields"],
        json!([
            "title",
            "due_date",
            "due_time",
            "remind_at",
            "remind_before",
            "priority"
        ])
    );
}

#[tokio::test]
async fn agents_and_imports_are_left_alone() {
    let model = Arc::new(Scripted {
        answer: Mutex::new(tidy()),
        seen: Mutex::default(),
        gate: None,
    });
    let app = app_with(model.clone());
    let agent = app.token("claude", TokenKind::Agent);
    let (status, _) = app
        .send_as(
            Some(&agent),
            Method::POST,
            "/v1/tasks",
            Some(json!({ "title": "from an agent" })),
        )
        .await;
    assert!(status.is_success());
    app.task(json!({ "title": "imported", "external_id": "g:1" }))
        .await;

    // The curator works in order, so once this one is done the others would
    // have been too.
    let id = app.task(json!({ "title": "typed" })).await;
    curated(&app, &id).await;
    assert_eq!(*model.seen.lock().unwrap(), ["typed"]);
}

#[tokio::test]
async fn an_edit_while_claude_thinks_wins() {
    let (open_gate, gate) = mpsc::channel();
    let model = Arc::new(Scripted {
        answer: Mutex::new(tidy()),
        seen: Mutex::default(),
        gate: Some(Mutex::new(gate)),
    });
    let app = app_with(model.clone());
    let first = app.task(json!({ "title": "dentist thurs" })).await;
    // Edit only once the curator has read the task and is waiting on Claude.
    while model.seen.lock().unwrap().is_empty() {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    app.patch(
        &format!("/v1/tasks/{first}"),
        json!({ "title": "Dentist (mine)" }),
    )
    .await;
    open_gate.send(()).unwrap();

    let second = app.task(json!({ "title": "second" })).await;
    open_gate.send(()).unwrap();
    curated(&app, &second).await;

    let task = app.get(&format!("/v1/tasks/{first}")).await;
    assert_eq!(task["title"], "Dentist (mine)");
    assert_eq!(task["due_date"], Value::Null);
}

#[tokio::test]
async fn reminders_and_a_better_list() {
    let model = Arc::new(Scripted {
        answer: Mutex::default(),
        seen: Mutex::default(),
        gate: None,
    });
    let app = app_with(model.clone());
    // The first list is the default; give the task somewhere better to go.
    app.post("/v1/lists", json!({ "name": "Inbox" })).await;
    let shopping = support::id(&app.post("/v1/lists", json!({ "name": "Shopping" })).await);
    *model.answer.lock().unwrap() = Suggestion {
        title: Some("Buy milk".into()),
        remind_date: Some("2099-01-01".into()),
        list_id: Some(shopping.clone()),
        ..Suggestion::default()
    };

    let id = app
        .task(json!({ "title": "remind me to buy milk, shopping list" }))
        .await;
    let task = curated(&app, &id).await;
    assert_eq!(task["title"], "Buy milk");
    assert_eq!(task["remind_at"], "2099-01-01T09:00:00.000Z");
    assert_eq!(task["list_id"], shopping);

    let events = app.get(&format!("/v1/tasks/{id}/events")).await;
    let by_curator: Vec<&Value> = events
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["actor"] == "curator")
        .map(|e| &e["kind"])
        .collect();
    assert_eq!(by_curator, [&json!("updated"), &json!("moved")]);
}

#[tokio::test]
async fn a_repeat_becomes_a_rule_starting_on_its_first_day() {
    let model = Arc::new(Scripted {
        answer: Mutex::new(Suggestion {
            title: Some("Water the plants".into()),
            recurrence: Some("every sunday".into()),
            ..Suggestion::default()
        }),
        seen: Mutex::default(),
        gate: None,
    });
    let app = app_with(model);
    let id = app
        .task(json!({ "title": "add a task to water the plants every sunday" }))
        .await;

    let task = curated(&app, &id).await;
    assert_eq!(task["title"], "Water the plants");
    assert_eq!(task["recurrence"], "every week on sun");
    // With no date given, the series starts on the first Sunday from today.
    let due: jiff::civil::Date = task["due_date"].as_str().unwrap().parse().unwrap();
    let today = jiff::Timestamp::now().to_zoned(TimeZone::UTC).date();
    assert_eq!(due.weekday(), jiff::civil::Weekday::Sunday);
    assert!(due >= today && due < today + jiff::Span::new().days(7));
}

#[tokio::test]
async fn template_tasks_are_never_dated_and_nothing_moves_into_a_template() {
    let model = Arc::new(Scripted {
        answer: Mutex::new(tidy()),
        seen: Mutex::default(),
        gate: None,
    });
    let app = app_with(model.clone());
    let template = support::id(
        &app.post("/v1/lists", json!({ "name": "Morning", "template": true }))
            .await,
    );
    let item = app
        .task(json!({ "title": "stretch tomorrow 3pm urgent", "list_id": template }))
        .await;
    // Point Claude at the template for the next task: it must stay put.
    *model.answer.lock().unwrap() = Suggestion {
        list_id: Some(template.clone()),
        ..tidy()
    };
    let typed = app.task(json!({ "title": "typed" })).await;
    let task = curated(&app, &typed).await;
    assert_ne!(task["list_id"], template.as_str());
    assert_eq!(
        *model.seen.lock().unwrap(),
        ["typed"],
        "the template's task never went to Claude"
    );

    let untouched = app.get(&format!("/v1/tasks/{item}")).await;
    assert_eq!(untouched["title"], "stretch tomorrow 3pm urgent");
    assert_eq!(untouched["due_date"], Value::Null);

    // Even handed one directly, the curator leaves it alone.
    let as_model: Arc<dyn Model> = model.clone();
    let outcome = curator::curate(&app.state.db, &as_model, &TimeZone::UTC, &item)
        .await
        .unwrap();
    assert!(matches!(outcome, Outcome::Skipped), "{outcome:?}");
    assert_eq!(model.seen.lock().unwrap().len(), 1);
}
