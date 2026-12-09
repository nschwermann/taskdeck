# Security

Taskdeck is built for one person and the agents working for them. This page says what it protects, what it trusts, and where the edges are.

## Reporting a vulnerability

Please use GitHub's private vulnerability reporting ("Report a vulnerability" on the Security tab) rather than a public issue.

## The model

- **Every API route needs a token**, except `GET /healthz`. Tokens are 256 random bits from the OS, shown once, and stored only as a SHA-256 hash. They can be revoked by name. The apps keep theirs in the Keychain (this device only); the CLI reads `TASKDECK_TOKEN` or the Keychain and refuses a token in its config file.
- **Device and agent tokens have the same powers.** The kind records who made a change (every write is attributed in the task's history) and decides whether the curator tidies a new task. It is not a permission boundary: an agent token can delete lists too. Give agents their own tokens so their changes are visible and revocable, and don't hand a token to anything you wouldn't let edit your tasks.
- **Transport is HTTPS.** The server expects to sit behind a TLS-terminating proxy (Railway's, or your own). The CLI, the apps and the backup client refuse plain `http://` except to localhost.
- **Input is bounded:** request bodies to 128 KiB, titles to 500 characters, notes to 20,000, client event data to 4 KiB. All SQL is parameterised.
- **Errors don't leak internals.** Database errors are logged and returned as a bare 500.

## The curator

If `TASKDECK_CURATOR_API_KEY` is set, tasks typed on a device are sent to the Claude API, with your list, project, category and tag names, so it can fill in dates, reminders and labels. Turn it off by leaving the key unset.

Task text is treated as data, not instructions. The model's reply must match a fixed schema, and the server re-checks every field: it only fills fields that are empty, only uses lists, projects and categories that already exist, and skips a task that changed in the meantime. The worst a hostile task can do is give itself an odd title; the original stays in its history. Replies are not logged.

## Backups

Snapshots go to an S3-compatible bucket you configure. They are not encrypted by Taskdeck, so keep the bucket private. They contain token hashes, not secrets. A restore checks integrity and the schema version before replacing anything.

## The apps

- The `taskdeck://dictate` link (used by the widget) opens the app listening for a task, and adds what it hears after a pause. Any app can open it, and a web page can after the browser asks. It reads nothing; the worst case is an unwanted task, with the system's microphone indicator showing while it listens.
- The Siri "Add Task" shortcut adds a task without unlocking the device, like Reminders does. It can only add, not read.

## Known limits

- One process and one SQLite database: there is no rate limiting beyond what the proxy in front provides, and list endpoints are not paginated.
- A leaked device token could add tasks that the curator then sends to the Claude API, up to `TASKDECK_CURATOR_DAILY_LIMIT` (200) a day. Revoke it with `taskdeck-server token revoke <name>`, and set a spend limit on the API key too.
