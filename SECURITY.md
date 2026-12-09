# Security

Taskdeck is built for one person and the agents working for them. This page says what it protects, what it trusts, and where the edges are.

## Reporting a vulnerability

Please use GitHub's private vulnerability reporting ("Report a vulnerability" on the Security tab) rather than a public issue.

## The model

- **Every API route needs a token**, except `GET /healthz` and, when OAuth is on, the sign-in endpoints (`/.well-known/oauth-*` and `/oauth/*`). Tokens are 256 random bits from the OS, shown once, and stored only as a SHA-256 hash. They can be revoked by name. The apps keep theirs in the Keychain (this device only); the CLI reads `TASKDECK_TOKEN` or the Keychain and refuses a token in its config file.
- **Device and agent tokens have the same powers.** The kind records who made a change (every write is attributed in the task's history) and decides whether the curator tidies a new task. It is not a permission boundary: an agent token can delete lists too. Give agents their own tokens so their changes are visible and revocable, and don't hand a token to anything you wouldn't let edit your tasks.
- **Transport is HTTPS.** The server expects to sit behind a TLS-terminating proxy (Railway's, or your own). The CLI, the apps and the backup client refuse plain `http://` except to localhost.
- **Input is bounded:** request bodies to 128 KiB, titles to 500 characters, notes to 20,000, client event data to 4 KiB. All SQL is parameterised.
- **Errors don't leak internals.** Database errors are logged and returned as a bare 500.

## The curator

If `TASKDECK_CURATOR_API_KEY` is set, tasks typed on a device are sent to the Claude API, with your list, project, category and tag names, so it can fill in dates, reminders and labels. Turn it off by leaving the key unset.

Task text is treated as data, not instructions. The model's reply must match a fixed schema, and the server re-checks every field: it only fills fields that are empty, only uses lists, projects and categories that already exist, and skips a task that changed in the meantime. The worst a hostile task can do is give itself an odd title; the original stays in its history. Replies are not logged.

## MCP and OAuth

`/mcp` offers the same powers as an agent token: an assistant connected to it can read, change and delete tasks. It accepts an API token, or an OAuth access token issued for `/mcp`; the REST API doesn't accept OAuth tokens.

OAuth is off unless the Google variables are set. When it is on:

- **Only the addresses in `TASKDECK_OAUTH_ALLOWED_EMAILS` can approve a client**, and only after Google confirms the address is verified.
- **Only listed clients can sign in.** By default that's Claude's apps and Claude Code, named by the exact URLs of their metadata documents. `TASKDECK_OAUTH_CLIENTS` changes the list. Setting it to `*` lets any client start a sign-in by naming its own metadata URL, which the server then fetches. That URL must be HTTPS on a name that looks public (no IP addresses, local names or ports); the check is on the spelling only, since DNS could still point it anywhere. Fetches have no redirects, a 16 KiB cap and an 8-second timeout, at most two run at once, and documents are cached for ten minutes.
- **The consent page says who is asking.** It shows the client's own name, which it chooses itself, then the URL it really comes from and where the browser will go back to. It warns when that's only this computer. Approve only a sign-in you started. The page can't be framed. Approving requires this server's `Origin`. Google's answer is accepted only in the browser that approved: a `__Host-` cookie bound to the sign-in, which a sibling subdomain can't plant. So a link alone can't approve on your behalf.
- **Sign-ins in progress keep no server state.** The request travels in the consent form and in Google's `state`, signed with a key made at startup, and expires after ten minutes. Starting sign-ins costs the server nothing, and can't crowd out yours.
- **Codes and tokens:** codes last a minute and work once, and need the client's PKCE verifier. Access tokens last an hour. Refresh tokens rotate on every use. A used one presented again within a minute is refused (a client retrying); after that, it revokes the whole grant. Only hashes are stored. Revoke a client with `taskdeck-server oauth revoke <id>`.
- **Changes are attributed** to the client's self-declared name (or the token's name), not verified beyond its metadata URL.

## Backups

Snapshots go to an S3-compatible bucket you configure. They are not encrypted by Taskdeck, so keep the bucket private. They contain token hashes, not secrets. A restore checks integrity and the schema version before replacing anything.

## The apps

- The `taskdeck://dictate` link (used by the widget) opens the app listening for a task, and adds what it hears after a pause. Any app can open it, and a web page can after the browser asks. It reads nothing; the worst case is an unwanted task, with the system's microphone indicator showing while it listens.
- The Siri "Add Task" shortcut adds a task without unlocking the device, like Reminders does. It can only add, not read.

## Known limits

- One process and one SQLite database: there is no rate limiting beyond what the proxy in front provides, and list endpoints are not paginated. A flood of sign-in requests can keep the two client-document fetch slots busy, delaying a new sign-in, but not existing clients.
- A leaked device token could add tasks that the curator then sends to the Claude API, up to `TASKDECK_CURATOR_DAILY_LIMIT` (200) a day. Revoke it with `taskdeck-server token revoke <name>`, and set a spend limit on the API key too.
