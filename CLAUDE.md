# Taskdeck

A self-hosted task system: a Rust server (axum + SQLite), a `taskdeck` CLI for people and agents, and native SwiftUI apps for macOS and iOS. Notes for coding agents and contributors; the README is the user-facing overview and `docs/architecture.md` the design.

- **The OpenAPI spec is generated.** `api/openapi.yaml` comes from the server code. After changing the API, regenerate it with `cargo run -p taskdeck-server -- openapi > api/openapi.yaml`, then the MCP tools with `cargo run -p taskdeck-server -- mcp-tools > api/mcp-tools.json`; tests fail if either drifts. Never hand-edit them. The Swift client is generated from the same file at build time.
- **The server must stay low-RAM.** It idles under 2 MiB on purpose: one thread, one SQLite connection, no sidecars. Don't add a dependency, runtime thread or background task without measuring idle RSS before and after.
- **Never write tokens or keys to files.** The CLI reads `TASKDECK_TOKEN` or the Keychain, the apps use the Keychain, and the server reads secrets from the environment.
- **Keep personal setup out of the repo.** Signing teams and bundle ids go in the gitignored `apple/Config/Local.xcconfig`; servers, tokens and keys go in env vars or local config. No names, emails, hostnames or paths in code, tests, fixtures or docs.
- **Before committing,** run `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` and `make -C apple test`. Clippy runs at pedantic level and `unsafe` is forbidden.
- **Security-sensitive changes** (auth, the curator's validation, backups, URL handling) should keep `SECURITY.md` true.
