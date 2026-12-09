---
name: taskdeck
description: Add, list, edit and complete the user's own to-dos in Taskdeck with the `taskdeck` CLI. Use whenever the user asks to add something to their to-do list, task list or todos, says "remind me to…", asks what's on their list, what's due today or overdue, or wants a task marked done. Only for things the user has to do themselves, never to track an agent's own work.
---

# Taskdeck

The user's to-dos live on their Taskdeck server and show up in the Taskdeck apps, which fire the reminders. Use the `taskdeck` CLI; `taskdeck <command> --help` lists every flag.

```bash
taskdeck ls                                   # open tasks, grouped by list
taskdeck ls --due today                       # due today or overdue (also: overdue, upcoming, tomorrow, a date)
taskdeck ls --project <slug> --tag <tag>      # filters combine
taskdeck add "Short title" --notes "Why, links, done-when" --due 2026-12-24 --time 09:30
taskdeck add "Call the bank" --remind "2026-12-09 08:00" -p 2 --project <slug> --category <slug> -t errand
taskdeck show <id>                            # notes, subtasks, reminder
taskdeck edit <id> --due tomorrow --add-tag waiting    # --no-due, --no-remind, --no-project… clear a field
taskdeck done <id>                            # also: reopen, rm
taskdeck lists | projects | categories
```

- **Ids:** the 8-character short id from `ls` works anywhere an id does.
- **`--json`** prints the API's own objects. Use it whenever you need to read results, not just show them.
- **Title short, detail in `--notes`.** Put the why, any links or file paths, and what "done" means in the notes.
- **Dates:** `--due` is a day (`YYYY-MM-DD`, `today`, `tomorrow`); add `--time HH:MM` only when the user gave a time. `--remind` takes the user's local `"YYYY-MM-DD HH:MM"`. Don't invent deadlines or reminders.
- **Project, category and tags** are slugs. Run `taskdeck projects` / `categories` and use one that exists; don't guess. Tags are free (`-t`, repeatable).
- **The list** defaults to the first one (the inbox). Use `--list NAME` only when the user names a list.
- **Ask before completing, deleting or bulk-adding.** Adding the one task the user asked for is fine. Don't mark tasks done, delete them, or add a batch without their OK.

## Setup and the token

The CLI reads the server URL from `TASKDECK_URL` or `url = "https://…"` in `~/.config/taskdeck/config.toml`, and the token from `TASKDECK_TOKEN` or, on macOS, the Keychain (service `taskdeck`, account `cli`).

An agent uses its own **agent** token, so its changes are recorded under its name. The server's admin creates one with `taskdeck-server token create <name> --kind agent`. Never print a token, put it on a command line, or write it to a file.
