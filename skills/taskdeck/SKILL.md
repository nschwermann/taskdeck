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
taskdeck done <id>                            # also: reopen, rm; a repeating task moves to its next date
taskdeck lists | projects | categories

taskdeck add "Water plants" --due today --repeat "every 3 days after done"
taskdeck skip <id>                            # a repeating task's next occurrence, without doing this one
taskdeck agenda [today|tomorrow|DATE] [--days N]   # blocks and calendar events by time, then what's due
taskdeck block add <task-id> --on tomorrow --start 09:00 --length 3h [--repeat "every weekday"]
taskdeck block add --title Focus --start 14:00 --length 90m   # a block without a task
taskdeck block ls | edit <id> | rm <id> | skip <id> <date>

taskdeck templates                            # template lists, and when each routine runs next
taskdeck apply <template> [--date D] [--at 07:00] [--list NAME]   # copy its open tasks onto a day
taskdeck list add Morning --template [--repeat "every weekday" --at 07:00]   # also: list edit <list>
```

- **Ids:** the 8-character short id from `ls` works anywhere an id does.
- **`--json`** prints the API's own objects. Use it whenever you need to read results, not just show them.
- **Title short, detail in `--notes`.** Put the why, any links or file paths, and what "done" means in the notes.
- **Dates:** `--due` is a day (`YYYY-MM-DD`, `today`, `tomorrow`); add `--time HH:MM` only when the user gave a time. A task with a time is reminded at that time by default; `--remind-before 10m` (or `1h`, `1d`) moves it earlier, `--no-remind` turns it off, and `--remind` takes a fixed local `"YYYY-MM-DD HH:MM"`. Don't invent deadlines or reminders.
- **Repeating:** `--repeat` takes a phrase: `every day`, `every weekday`, `every 2 weeks on mon,fri`, `every month on day 15` / `on last day` / `on 2nd tue`, `every year on dec 24`, plus `after done` (count from completion) or `until YYYY-MM-DD`. `--no-repeat` stops it. Only top-level tasks with a due date repeat.
- **Due date vs time block:** the due date is when it must be done; a block is when the user will work on it (local time, ending by midnight). Blocks for priority-3 tasks are protected time unless `--no-protect`. Check `taskdeck agenda` before planning a day: with Google Calendar connected it shows the user's meetings, and marks a block that "clashes with" one, which should move. Ask before filling someone's calendar. Don't run `taskdeck calendar connect` or `disconnect` yourself; those are the user's.
- **Project, category and tags** are slugs. Run `taskdeck projects` / `categories` and use one that exists; don't guess. Tags are free (`-t`, repeatable).
- **The list** defaults to the inbox (the first list that isn't a template). Use `--list NAME` only when the user names a list.
- **Templates** are lists of tasks to copy, not to do: a morning routine, a packing list. `apply` copies a template's open tasks (with subtasks) onto a day; `--at` also lays out a time block for each, as long as its `--minutes`, or 30. A template with `--repeat` is a routine: the server applies it by itself on those days and removes the previous run's unfinished copies. Don't date a template's tasks or treat them as due.
- **Ask before completing, deleting or bulk-adding.** Adding the one task the user asked for is fine. Don't mark tasks done, delete them, or add a batch without their OK.

## Setup and the token

The CLI reads the server URL from `TASKDECK_URL` or `url = "https://…"` in `~/.config/taskdeck/config.toml`, and the token from `TASKDECK_TOKEN` or, on macOS, the Keychain (service `taskdeck`, account `cli`).

An agent uses its own **agent** token, so its changes are recorded under its name. The server's admin creates one with `taskdeck-server token create <name> --kind agent`. Never print a token, put it on a command line, or write it to a file.
