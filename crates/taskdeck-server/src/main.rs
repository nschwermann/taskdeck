//! `taskdeck-server`: run the API, manage tokens, or print the OpenAPI document.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use taskdeck_server::db::Db;
use taskdeck_server::db::tokens::{self, TokenKind};
use taskdeck_server::http::{self, AppState};
use taskdeck_server::{config, openapi};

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
    /// Print the OpenAPI document (YAML).
    Openapi,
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
    if let Command::Openapi = command {
        print!("{}", openapi::yaml());
        return Ok(());
    }

    let db = Db::open(&cli.db).map_err(|e| format!("opening {}: {e}", cli.db.display()))?;
    match command {
        Command::Serve { addr } => {
            let port = std::env::var("PORT").ok();
            let addr = config::listen_addr(addr, port.as_deref())?;
            serve(db, addr).map_err(|e| e.to_string())
        }
        Command::Token { action } => manage_tokens(&db, action).map_err(|e| e.to_string()),
        Command::Openapi => unreachable!("handled above"),
    }
}

fn manage_tokens(db: &Db, action: TokenAction) -> taskdeck_server::error::AppResult<()> {
    db.read(|conn| {
        match action {
            TokenAction::Create { name, kind } => {
                let (info, secret) = tokens::create(conn, &name, kind)?;
                eprintln!(
                    "Created {} token `{}`. Store the secret now; it can't be shown again:",
                    info.kind, info.name
                );
                println!("{secret}");
            }
            TokenAction::List => {
                for token in tokens::all(conn)? {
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
                tokens::revoke(conn, &name)?;
                eprintln!("Revoked `{name}`.");
            }
        }
        Ok(())
    })
}

/// Serves the API on a single-threaded runtime until SIGINT or SIGTERM.
///
/// One thread is all one person's traffic needs, and every extra worker
/// thread would cost memory.
fn serve(db: Db, addr: SocketAddr) -> std::io::Result<()> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .build()?;
    runtime.block_on(async {
        let listener = tokio::net::TcpListener::bind(addr).await?;
        tracing::info!(%addr, version = env!("CARGO_PKG_VERSION"), "taskdeck-server listening");
        axum::serve(listener, http::router(AppState::new(db)))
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
