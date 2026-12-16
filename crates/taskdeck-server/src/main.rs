//! `taskdeck-server`: run the API, manage tokens and OAuth grants, or print the
//! OpenAPI document.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use clap::{Parser, Subcommand};
use taskdeck_server::backup::{self, BackupConfig, Backups};
use taskdeck_server::curator::claude::Claude;
use taskdeck_server::curator::{Curator, CuratorConfig};
use taskdeck_server::db::Db;
use taskdeck_server::db::oauth as grants;
use taskdeck_server::db::tokens::{self, TokenKind};
use taskdeck_server::gcal::GoogleCalendar;
use taskdeck_server::gcal::google::HttpGoogle;
use taskdeck_server::http::{self, AppState};
use taskdeck_server::oauth::{HttpUpstream, OAuth, OAuthConfig};
use taskdeck_server::planner::Planner;
use taskdeck_server::{config, mcp, openapi};

#[derive(Parser)]
#[command(version, about = "The Taskdeck API server")]
struct Cli {
    /// The SQLite database file. Created and migrated if it doesn't exist.
    #[arg(long, env = "TASKDECK_DB", default_value = "taskdeck.db", global = true)]
    db: PathBuf,

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Serve the API (the default).
    Serve {
        /// The address to listen on. Defaults to [::]:$PORT, or [::]:8080.
        #[arg(long, env = "TASKDECK_ADDR")]
        addr: Option<SocketAddr>,
    },
    /// Create, list or revoke API tokens.
    Token {
        #[command(subcommand)]
        action: TokenAction,
    },
    /// List or revoke the MCP clients people have signed in with OAuth.
    Oauth {
        #[command(subcommand)]
        action: OauthAction,
    },
    /// Back up or restore the database (needs `TASKDECK_BACKUP_*`).
    Backup {
        #[command(subcommand)]
        action: BackupAction,
    },
    /// Print the OpenAPI document (YAML).
    Openapi,
    /// Print the MCP tool definitions (JSON), generated from the OpenAPI document.
    McpTools,
}

#[derive(Subcommand)]
enum BackupAction {
    /// Take a snapshot now, whether or not anything changed.
    Now,
    /// List the snapshots in the bucket, oldest first.
    List,
    /// Replace the database with a snapshot. Stop the server first.
    Restore {
        /// The snapshot's key. Defaults to the newest.
        key: Option<String>,
        /// Replace an existing database.
        #[arg(long)]
        force: bool,
    },
}

#[derive(Subcommand)]
enum OauthAction {
    /// List grants, newest first (never their tokens).
    List,
    /// Revoke a grant and its tokens; the client must sign in again.
    Revoke {
        /// The grant's id, or its first few characters.
        id: String,
    },
}

#[derive(Subcommand)]
enum TokenAction {
    /// Create a token and print its secret, which is shown only once.
    Create {
        /// A unique name, recorded on everything the token does (e.g. `mac`, `claude`).
        name: String,
        /// `device` for a person's app, `agent` for a coding agent.
        #[arg(long, default_value = "device")]
        kind: TokenKind,
    },
    /// List tokens (never their secrets).
    List,
    /// Revoke the active token with this name.
    Revoke {
        /// The token's name.
        name: String,
    },
}

fn main() -> ExitCode {
    let level = std::env::var("TASKDECK_LOG")
        .ok()
        .and_then(|level| level.parse().ok())
        .unwrap_or(tracing::Level::INFO);
    tracing_subscriber::fmt()
        .with_max_level(level)
        .with_target(false)
        .with_ansi(false)
        .init();
    let cli = Cli::parse();
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> Result<(), String> {
    let command = cli.command.unwrap_or(Command::Serve { addr: None });
    let backup_config = BackupConfig::from_env().map_err(|e| e.to_string())?;
    match command {
        Command::Openapi => {
            print!("{}", openapi::yaml());
            Ok(())
        }
        Command::McpTools => {
            print!("{}", mcp::tools_json());
            Ok(())
        }
        Command::Backup { action } => {
            let config = backup_config.ok_or(
                "backups are off: set TASKDECK_BACKUP_BUCKET and the other TASKDECK_BACKUP_* variables",
            )?;
            manage_backups(&cli.db, &config, action)
        }
        Command::Serve { addr } => {
            let port = std::env::var("PORT").ok();
            let addr = config::listen_addr(addr, port.as_deref())?;
            let backups = match &backup_config {
                Some(config) => Some(prepare_backups(&cli.db, config).map_err(|e| e.to_string())?),
                None => None,
            };
            let curator = CuratorConfig::from_env().map_err(|e| e.to_string())?;
            let oauth = OAuthConfig::from_env()?;
            let zone_name = std::env::var("TASKDECK_TIME_ZONE").ok().filter(|z| !z.is_empty());
            let zone = config::time_zone(zone_name.as_deref())?;
            let db = open(&cli.db)?.with_time_zone(zone);
            serve(db, &cli.db, addr, backups, curator, oauth).map_err(|e| e.to_string())
        }
        Command::Token { action } => manage_tokens(&open(&cli.db)?, action).map_err(|e| e.to_string()),
        Command::Oauth { action } => manage_grants(&open(&cli.db)?, action).map_err(|e| e.to_string()),
    }
}

fn open(path: &Path) -> Result<Db, String> {
    Db::open(path).map_err(|e| format!("opening {}: {e}", path.display()))
}

/// Connects to the backup bucket and, if the database file is missing,
/// restores the newest snapshot so a lost volume comes back on its own.
///
/// A missing database with an unreachable bucket is an error: starting empty
/// would hide the data that is still in the bucket.
fn prepare_backups(
    db_path: &Path,
    config: &BackupConfig,
) -> Result<(Backups, std::time::Duration), backup::BackupError> {
    let backups = Backups::new(config)?;
    if !db_path.exists() {
        if let Some(snapshot) = backups.latest()? {
            tracing::warn!(key = %snapshot.key, "no database found; restoring the newest backup");
            backups.restore(&snapshot, db_path)?;
        } else {
            tracing::info!("no database and no backups yet; starting fresh");
        }
    }
    Ok((backups, config.interval))
}

fn manage_backups(db_path: &Path, config: &BackupConfig, action: BackupAction) -> Result<(), String> {
    let backups = Backups::new(config).map_err(|e| e.to_string())?;
    match action {
        BackupAction::Now => {
            let snapshot = backups
                .take(&open(db_path)?, db_path)
                .map_err(|e| e.to_string())?;
            println!("{}", snapshot.key);
        }
        BackupAction::List => {
            for snapshot in backups.snapshots().map_err(|e| e.to_string())? {
                println!("{}", snapshot.key);
            }
        }
        BackupAction::Restore { key, force } => {
            if db_path.exists() && !force {
                return Err(format!(
                    "{} exists; pass --force to replace it (stop the server first)",
                    db_path.display()
                ));
            }
            let snapshots = backups.snapshots().map_err(|e| e.to_string())?;
            let snapshot = match key {
                Some(key) => snapshots
                    .into_iter()
                    .find(|s| s.key == key)
                    .ok_or_else(|| format!("no snapshot `{key}`"))?,
                None => snapshots
                    .into_iter()
                    .next_back()
                    .ok_or("the bucket has no snapshots")?,
            };
            backups.restore(&snapshot, db_path).map_err(|e| e.to_string())?;
            eprintln!("Restored {} (revision {}).", snapshot.key, snapshot.rev);
        }
    }
    Ok(())
}

fn manage_tokens(db: &Db, action: TokenAction) -> taskdeck_server::error::AppResult<()> {
    match action {
        TokenAction::Create { name, kind } => {
            let (info, secret) = db.write(|w| tokens::create(w, &name, kind))?;
            eprintln!(
                "Created {} token `{}`. Store the secret now; it can't be shown again:",
                info.kind, info.name
            );
            println!("{secret}");
        }
        TokenAction::List => {
            for token in db.read(tokens::all)? {
                let state = match (&token.revoked_at, &token.last_used_at) {
                    (Some(at), _) => format!("revoked {at}"),
                    (None, Some(at)) => format!("last used {at}"),
                    (None, None) => "never used".to_owned(),
                };
                println!(
                    "{:<24} {:<7} created {}  {state}",
                    token.name, token.kind, token.created_at
                );
            }
        }
        TokenAction::Revoke { name } => {
            db.write(|w| tokens::revoke(w, &name))?;
            eprintln!("Revoked `{name}`.");
        }
    }
    Ok(())
}

fn manage_grants(db: &Db, action: OauthAction) -> taskdeck_server::error::AppResult<()> {
    match action {
        OauthAction::List => {
            for grant in db.read(grants::all)? {
                let state = match (&grant.revoked_at, &grant.last_used_at) {
                    (Some(at), _) => format!("revoked {at}"),
                    (None, Some(at)) => format!("last used {at}"),
                    (None, None) => "never used".to_owned(),
                };
                println!(
                    "{}  {:<20} {:<28} created {}  {state}\n          {}",
                    &grant.id[..8.min(grant.id.len())],
                    grant.client_name,
                    grant.subject,
                    grant.created_at,
                    grant.client_id
                );
            }
        }
        OauthAction::Revoke { id } => {
            let grant = db.write(|w| grants::revoke(w, &id))?;
            eprintln!("Revoked {} ({}).", grant.client_name, grant.id);
        }
    }
    Ok(())
}

/// Serves the API on a single-threaded runtime until SIGINT or SIGTERM,
/// backing up in the background if `backups` is set and tidying new tasks if
/// `curator` is.
///
/// One thread is all one person's traffic needs, and every extra worker
/// thread would cost memory. Backups and the curator borrow a blocking thread
/// only while a request is in flight.
fn serve(
    db: Db,
    db_path: &Path,
    addr: SocketAddr,
    backups: Option<(Backups, std::time::Duration)>,
    curator: Option<CuratorConfig>,
    oauth: Option<OAuthConfig>,
) -> std::io::Result<()> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()?;
    runtime.block_on(async {
        let mut state = AppState::new(db);
        if let Ok(zone) = std::env::var("TASKDECK_TIME_ZONE") {
            state = state.with_time_zone(zone);
        }
        if let Some(config) = oauth {
            tracing::info!(public_url = %config.public_url, allowed = config.allowed_emails.len(), "OAuth on");
            let upstream = Arc::new(HttpUpstream::new(&config));
            // Google Calendar connects through the same Google client.
            let google = Arc::new(HttpGoogle::new(&config.google_client_id, &config.google_client_secret));
            let calendar = GoogleCalendar::new(Arc::clone(&state.db), google);
            tokio::spawn(Arc::clone(&calendar).run());
            state = state.with_oauth(OAuth::new(config, upstream)).with_calendar(calendar);
        }
        if let Some(config) = curator {
            tracing::info!(model = %config.model, time_zone = ?config.time_zone.iana_name(), "curator and planner on");
            // One client serves both.
            let claude = Arc::new(Claude::new(&config));
            let curator = Curator::start(
                Arc::clone(&state.db),
                claude.clone(),
                config.time_zone,
                config.daily_limit,
            );
            state = state
                .with_curator(curator)
                .with_planner(Planner::new(claude, config.plan_daily_limit));
        }
        if let Some((backups, interval)) = backups {
            tokio::spawn(backup::run(
                Arc::new(backups),
                Arc::clone(&state.db),
                db_path.to_owned(),
                interval,
            ));
        }
        let listener = tokio::net::TcpListener::bind(addr).await?;
        tracing::info!(%addr, version = env!("CARGO_PKG_VERSION"), "taskdeck-server listening");
        axum::serve(listener, http::router(state))
            .with_graceful_shutdown(shutdown_signal())
            .await?;
        tracing::info!("shut down cleanly");
        Ok(())
    })
}

async fn shutdown_signal() {
    let interrupt = async {
        tokio::signal::ctrl_c().await.ok();
    };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        () = interrupt => {},
        () = terminate => {},
    }
}
