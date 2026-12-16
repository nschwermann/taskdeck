# Security

Taskdeck is built for one person and the agents working for them. This page says what it protects, what it trusts, and where the edges are.

## Reporting a vulnerability

Please use GitHub's private vulnerability reporting ("Report a vulnerability" on the Security tab) rather than a public issue.

## The model

- **Every API route needs a token**, except `GET /healthz` and, when OAuth is on, the sign-in endpoints (`/.well-known/oauth-*` and `/oauth/*`). Tokens are 256 random bits from the OS, shown once, and stored only as a SHA-256 hash. They can be revoked by name. The apps keep theirs in the Keychain (this device only); the CLI reads `TASKDECK_TOKEN` or the Keychain and refuses a token in its config file.
- **Device and agent tokens have the same powers over tasks.** The kind records who made a change (every write is attributed in the task's history) and decides whether the curator tidies a new task. It is not a permission boundary for your data: an agent token can delete lists too. The one exception is the Google Calendar connection: only a device token can disconnect it or choose calendars. Any token can start connecting, but a person has to sign in to Google with an allowed account to finish. Give agents their own tokens so their changes are visible and revocable, and don't hand a token to anything you wouldn't let edit your tasks.
- **Transport is HTTPS.** The server expects to sit behind a TLS-terminating proxy (Railway's, or your own). The CLI, the apps and the backup client refuse plain `http://` except to localhost.
- **Input is bounded:** request bodies to 128 KiB, titles to 500 characters, notes to 20,000, client event data to 4 KiB. All SQL is parameterised.
- **Errors don't leak internals.** Database errors are logged and returned as a bare 500.

## The curator

If `TASKDECK_CURATOR_API_KEY` is set, tasks typed on a device are sent to the Claude API, with your list, project, category and tag names, so it can fill in dates, reminders and labels. Turn it off by leaving the key unset.

Tasks in template lists are never sent: a template's tasks aren't to-dos, and the curator neither tidies them nor moves anything into a template.

Task text is treated as data, not instructions. The model's reply must match a fixed schema, and the server re-checks every field: it only fills fields that are empty, only uses lists, projects and categories that already exist, and skips a task that changed in the meantime. The worst a hostile task can do is give itself an odd title; the original stays in its history. Replies are not logged.

## Planning a day

The same key lets any token ask for a plan (`POST /v1/plan`). That sends the Claude API the day's date and current time, your guidance, the day's calendar events (titles, times, busy or free; not their descriptions or guests) and time blocks, and up to 60 open tasks (title, priority, due date and time, length, list and project names, whether it repeats; not notes). Template tasks and done tasks are never sent.

Task titles and event titles are treated as data, not instructions; only the guidance is. The reply must match a fixed schema, and the server keeps only blocks of open tasks that exist outside the templates (or with a title of their own), inside the day and not before now, and deferrals of such tasks to a later day. Nothing is written: the plan is a proposal the app shows. One plan is made at a time, at most `TASKDECK_PLAN_DAILY_LIMIT` (50) a day; past that the server answers 429. Replies are not logged.

## MCP and OAuth

`/mcp` offers the same powers as an agent token: an assistant connected to it can read, change and delete tasks. It accepts an API token, or an OAuth access token issued for `/mcp`; the REST API doesn't accept OAuth tokens.

OAuth is off unless the Google variables are set. When it is on:

- **Only the addresses in `TASKDECK_OAUTH_ALLOWED_EMAILS` can approve a client**, and only after Google confirms the address is verified.
- **Only listed clients can sign in.** By default that's Claude's apps and Claude Code, named by the exact URLs of their metadata documents. `TASKDECK_OAUTH_CLIENTS` changes the list. Setting it to `*` lets any client start a sign-in by naming its own metadata URL, which the server then fetches. That URL must be HTTPS on a name that looks public (no IP addresses, local names or ports); the check is on the spelling only, since DNS could still point it anywhere. Fetches have no redirects, a 16 KiB cap and an 8-second timeout, at most two run at once, and documents are cached for ten minutes.
- **The consent page says who is asking.** It shows the client's own name, which it chooses itself, then the URL it really comes from and where the browser will go back to. It warns when that's only this computer. Approve only a sign-in you started. The page can't be framed. Approving requires this server's `Origin`. Google's answer is accepted only in the browser that approved: a `__Host-` cookie bound to the sign-in, which a sibling subdomain can't plant. So a link alone can't approve on your behalf.
- **Sign-ins in progress keep no server state.** The request travels in the consent form and in Google's `state`, signed with a key made at startup, and expires after ten minutes. Starting sign-ins costs the server nothing, and can't crowd out yours.
- **Codes and tokens:** codes last a minute and work once, and need the client's PKCE verifier. Access tokens last an hour. Refresh tokens rotate on every use. A used one presented again within a minute is refused (a client retrying); after that, it revokes the whole grant. Only hashes are stored. Revoke a client with `taskdeck-server oauth revoke <id>`.
- **Changes are attributed** to the client's self-declared name (or the token's name), not verified beyond its metadata URL.

## Google Calendar

Connecting Google Calendar (in the app's Settings, or with `taskdeck calendar connect`) uses the same Google OAuth client as sign-in, so it is off unless OAuth is on. The server asks Google for:

- `calendar.calendarlist.readonly` and `calendar.events.readonly`, to read your calendar list and events. Events are fetched on demand, kept in memory for a minute, and never written to the database or to backups. What is read and passed on to your apps: each event's title, times, busy or free, calendar, web link, join link, location, description (as plain text, at most 8,000 characters) and guests (names, email addresses, answers, who organised it; meeting rooms left out). The MCP agenda leaves out descriptions and guests.
- `calendar.app.created`, to create one calendar of its own ("Taskdeck") and write time blocks to it. It can't change or delete events on any other calendar.

What it protects:

- **Only an allowed account can connect.** The Google account must be in `TASKDECK_OAUTH_ALLOWED_EMAILS` and verified by Google, whichever token started the connection. The connect URL is signed with the startup key, expires after ten minutes and uses PKCE.
- **The refresh token is stored in the database in plain text**, because the server needs it to act while you're away. On its own it is useless: using it also takes the OAuth client secret, which lives only in the server's environment. Backups contain it, which is one more reason to keep the bucket private. Disconnecting (`taskdeck calendar disconnect`) revokes it at Google and deletes it. You can also remove Taskdeck's access from your Google account's security settings at any time.
- **Access tokens stay in memory** and never reach a log.
- **What is written to Google** is each block's title (or its task's title), times and repeat rule. Nothing else about your tasks leaves the server.
- **Join links** on events are trusted only from Google's own fields (`hangoutLink`, and a `video` entry point that Meet or a conferencing add-on put in `conferenceData`), or, from the free-text location and description, only when the link is to a known meeting service: `zoom.us` and its subdomains, `meet.google.com`, `teams.microsoft.com`, `teams.live.com`, subdomains of `webex.com`, `whereby.com`, `around.co`, `meet.comeet.co`, `meet.jit.si`, GoTo's `meet.goto.com`, `app.gotomeeting.com` and `global.gotomeeting.com`, `app.chime.aws`, `bluejeans.com` and `join.skype.com`. Anyone who can invite you can write an event's description, so a "Join" button must not open an arbitrary site from it. Every link must be `https`, with no user name or port. This vouches for the site, not the meeting: an invite can still point to a real Zoom call someone else runs.
- **Descriptions are text, not markup.** The server turns a description's HTML into plain lines (keeping a link's address in brackets) and drops every tag, so an app shows it as text and never renders it. Its links are the inviter's, not vetted like join links: an app that makes them tappable should treat them as it would a link in an email.

## Backups

Snapshots go to an S3-compatible bucket you configure. They are not encrypted by Taskdeck, so keep the bucket private. They contain token hashes, not secrets, except for the Google Calendar refresh token when a calendar is connected (see above). A restore checks integrity and the schema version before replacing anything.

## The apps

- The `taskdeck://dictate` link (used by the widget) opens the app listening for a task, and adds what it hears after a pause. Any app can open it, and a web page can after the browser asks. It reads nothing; the worst case is an unwanted task, with the system's microphone indicator showing while it listens.
- The Siri "Add Task" shortcut adds a task without unlocking the device, like Reminders does. It can only add, not read.

## Known limits

- One process and one SQLite database: there is no rate limiting beyond what the proxy in front provides, and list endpoints are not paginated. A flood of sign-in requests can keep the two client-document fetch slots busy, delaying a new sign-in, but not existing clients.
- A leaked device token could add tasks that the curator then sends to the Claude API, up to `TASKDECK_CURATOR_DAILY_LIMIT` (200) a day, and any leaked token could ask for plans, up to `TASKDECK_PLAN_DAILY_LIMIT` (50) a day. Revoke it with `taskdeck-server token revoke <name>`, and set a spend limit on the API key too.
