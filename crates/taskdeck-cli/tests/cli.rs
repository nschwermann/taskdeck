//! End-to-end: the real `taskdeck` binary against the real server router,
//! served on a loopback port from an in-memory database.

use std::net::SocketAddr;
use std::process::{Command, Output};

use serde_json::Value;
use taskdeck_core::Slug;
use taskdeck_core::api::NewProject;
use taskdeck_server::db::tokens::{self, TokenKind};
use taskdeck_server::db::{Db, lists, projects};
use taskdeck_server::http::{AppState, router};

struct Server {
    addr: SocketAddr,
    token: String,
}

impl Server {
    /// Starts a server on a free port with an agent token and one project.
    fn start() -> Self {
        let state = AppState::new(Db::open_in_memory().unwrap());
        let (_, token) = state
            .db
            .write(|w| tokens::create(w, "claude", TokenKind::Agent))
            .unwrap();
        state
            .db
            .write(|w| {
                projects::create(
                    w,
                    NewProject {
                        slug: Slug::parse("home").unwrap(),
                        name: Some("Home".into()),
                        color: None,
                    },
                )?;
                lists::create(w, "Errands")
            })
            .unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            runtime.block_on(async move {
                let listener = tokio::net::TcpListener::from_std(listener).unwrap();
                axum::serve(listener, router(state)).await.unwrap();
            });
        });
        Self { addr, token }
    }

    /// Runs `taskdeck <args>` against this server.
    fn run(&self, args: &[&str]) -> Output {
        self.run_with_token(&self.token, args)
    }

    fn run_with_token(&self, token: &str, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_taskdeck"))
            .args(args)
            .env("TASKDECK_URL", format!("http://{}", self.addr))
            .env("TASKDECK_TOKEN", token)
            .output()
            .unwrap()
    }

    /// Runs a command that must succeed and returns its stdout.
    fn ok(&self, args: &[&str]) -> String {
        let output = self.run(args);
        assert!(
            output.status.success(),
            "taskdeck {args:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    }

    /// Runs a command with `--json` and parses its stdout.
    fn json(&self, args: &[&str]) -> Value {
        let mut with_json = args.to_vec();
        with_json.push("--json");
        serde_json::from_str(&self.ok(&with_json)).unwrap()
    }

    /// Runs a command that must fail and returns its stderr.
    fn fails(&self, args: &[&str]) -> String {
        let output = self.run(args);
        assert!(!output.status.success(), "taskdeck {args:?} should have failed");
        String::from_utf8(output.stderr).unwrap()
    }
}

fn short(id: &Value) -> String {
    let id = id.as_str().unwrap();
    id[id.len() - 8..].to_owned()
}

#[test]
fn add_list_edit_complete_and_delete() {
    let server = Server::start();

    let task = server.json(&[
        "add",
        "Buy",
        "milk",
        "--notes",
        "Oat, not dairy.",
        "--due",
        "2026-12-24",
        "--time",
        "09:30",
        "-p",
        "2",
        "--project",
        "home",
        "-t",
        "errand",
    ]);
    assert_eq!(task["title"], "Buy milk");
    assert_eq!(task["due_date"], "2026-12-24");
    assert_eq!(task["due_time"], "09:30");
    assert_eq!(task["priority"], 2);
    assert_eq!(task["tags"], serde_json::json!(["errand"]));
    assert_eq!(task["created_by"], "claude");
    let id = short(&task["id"]);

    let ls = server.ok(&["ls"]);
    assert!(ls.starts_with("Inbox\n"), "{ls}");
    assert!(
        ls.contains(&format!(
            "{id}  [ ] !!  2026-12-24 09:30  Buy milk  +home #errand"
        )),
        "{ls}"
    );

    let sub = server.json(&["add", "Check the date", "--parent", &id]);
    assert_eq!(sub["parent_id"], task["id"]);
    let show = server.ok(&["show", &id]);
    assert!(show.contains("  project   home\n"), "{show}");
    assert!(show.contains("subtasks\n"), "{show}");
    assert!(show.ends_with("  notes\n    Oat, not dairy.\n"), "{show}");

    let edited = server.json(&[
        "edit",
        &id,
        "-p",
        "3",
        "--add-tag",
        "shop",
        "--no-time",
        "--list",
        "errands",
    ]);
    assert_eq!(edited["priority"], 3);
    assert_eq!(edited["tags"], serde_json::json!(["errand", "shop"]));
    assert_eq!(edited["due_time"], Value::Null);
    assert!(server.ok(&["ls", "--list", "Errands"]).contains("Buy milk"));
    assert!(
        server
            .ok(&["ls", "--tag", "shop", "--due", "2026-12-31"])
            .contains("Buy milk")
    );
    assert_eq!(server.ok(&["ls", "--due", "overdue"]), "No tasks.\n");

    assert_eq!(server.ok(&["done", &id]), format!("Done {id}  Buy milk\n"));
    assert!(!server.ok(&["ls"]).contains("Buy milk"));
    assert!(server.ok(&["ls", "--all"]).contains(&format!("{id}  [x]")));
    assert_eq!(server.json(&["reopen", &id])["status"], "open");

    assert_eq!(server.json(&["rm", &id])["deleted"], task["id"]);
    assert_eq!(server.json(&["ls", "--all"]), serde_json::json!([]));
}

#[test]
fn lists_projects_and_categories() {
    let server = Server::start();
    let lists = server.ok(&["lists"]);
    assert!(lists.starts_with("Inbox "), "{lists}");
    assert!(lists.contains("\nErrands "), "{lists}");
    assert_eq!(server.ok(&["projects"]), "home  Home\n");
    assert_eq!(server.ok(&["categories"]), "No categories.\n");
    assert_eq!(server.json(&["projects"])[0]["slug"], "home");
}

#[test]
fn errors_say_what_to_fix() {
    let server = Server::start();
    assert!(server.fails(&["show", "ffffffff"]).contains("no task with id"));
    assert!(
        server
            .fails(&["add", "x", "--project", "nope"])
            .contains("no project `nope`")
    );
    assert!(
        server
            .fails(&["ls", "--list", "Nope"])
            .contains("no list named `Nope`")
    );
    let id = short(&server.json(&["add", "x"])["id"]);
    assert!(server.fails(&["edit", &id]).contains("nothing to change"));

    let denied = server.run_with_token("not-a-token", &["ls"]);
    assert!(!denied.status.success());
    let stderr = String::from_utf8(denied.stderr).unwrap();
    assert!(stderr.contains("TASKDECK_TOKEN"), "{stderr}");
}

#[test]
fn missing_configuration_is_explained() {
    let empty = std::env::temp_dir().join(format!("taskdeck-cli-test-{}", std::process::id()));
    std::fs::create_dir_all(&empty).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_taskdeck"))
        .arg("ls")
        .env_remove("TASKDECK_URL")
        .env_remove("TASKDECK_TOKEN")
        .env("XDG_CONFIG_HOME", &empty)
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("no server URL"), "{stderr}");
}

#[test]
fn templates_are_built_marked_and_applied() {
    let server = Server::start();
    let list = server.json(&["list", "add", "Packing", "--template"]);
    assert_eq!(list["template"], true);
    let first = short(&server.json(&["add", "Passport", "--list", "Packing", "--minutes", "10"])["id"]);
    assert!(server.ok(&["show", &first]).contains("  length    10m\n"));
    server.ok(&["add", "Charger", "--list", "Packing"]);
    assert!(server.ok(&["lists"]).contains("(template)"));
    assert!(server.ok(&["templates"]).contains("Packing"));

    let out = server.ok(&["apply", "packing", "--date", "2030-03-01", "--at", "18:00"]);
    assert!(
        out.starts_with("Applied Packing to 2030-03-01: 2 tasks, 2 blocks\n"),
        "{out}"
    );
    assert!(out.contains("Charger  18:00-18:30"), "{out}");
    let applied = server.json(&["apply", "Packing", "--date", "2030-03-02", "--list", "Errands"]);
    assert_eq!(applied["tasks"][0]["title"], "Charger");
    assert_eq!(applied["blocks"], serde_json::json!([]));
    assert!(server.fails(&["apply", "Errands"]).contains("isn't a template"));

    let routine = server.json(&[
        "list",
        "edit",
        "Packing",
        "--repeat",
        "every saturday",
        "--at",
        "08:00",
    ]);
    assert_eq!(routine["recurrence"], "every week on sat");
    assert_eq!(routine["start_time"], "08:00");
    assert!(
        server
            .ok(&["templates"])
            .contains("every week on sat at 08:00, next ")
    );
    let plain = server.json(&["list", "edit", "Packing", "--no-template"]);
    assert_eq!(plain["recurrence"], Value::Null);
    assert!(server.ok(&["templates"]).starts_with("No templates."));
}
