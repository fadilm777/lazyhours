# lazyhours

lazyhours is a fully AI-generated terminal work log for contracting hours, built with Rust and Ratatui. Track the weekday,
date, start/end times, total worked time, and a description of your work.

## Run

Install stable Rust (1.88 or newer), then:

```sh
cargo run --release
```

Every launch opens a searchable TUI project picker, including when only one
project exists. The first match is highlighted automatically:

- **↑ / ↓** or **Tab / Shift+Tab** cycle through projects and the **+ New project** row.
- **Enter** opens the highlighted project. No typing is required.
- Type to filter by project name or hours-folder path. Matching is case-insensitive
  and fuzzy: `plr` can find `Polar Aerospace`. Separate search words with spaces.
- **Ctrl+U** clears the search; **Backspace** edits it.
- **Ctrl+N**, or selecting **+ New project**, opens the creation form.
- **Esc** quits the picker. Letters such as `n`, `q`, `j`, and `k` are search text.

The preview shows the selected project's name and hours-folder path. In the
creation form, enter a name and path, use **Tab / Shift+Tab** to change fields,
and press **Enter** on the path field or **F2** to create the project.
**Esc** cancels creation; errors preserve the form. Missing hours folders are
created on save, and project names and folders must be unique.

Folder paths may be absolute or relative to the current directory; `~/` is
supported. Paths entered in the form do not need quotes, even with spaces.
The selected project's name appears in the daily work log's header.

To install the command:

```sh
cargo install --path . --locked
lazyhours
```

Use a terminal at least 70 columns wide and 24 rows tall.

At a glance shows today’s hours, this week’s hours (Monday–Sunday), this month’s
hours, and the number of logged days for the selected project. Weekly totals
include the full calendar week, even when it crosses a month or year boundary.

The compact, left-aligned Workdays table shows one row per session: day, date,
start, end, and worked time. Full work notes
appear in the separate panel below. Start, End, and the automatic Total are
stacked vertically in the entry form.

## Daily workflow

1. Press **n** to open a new session. The date always defaults to today, with its weekday derived automatically.
2. Enter a complete start/end pair. If that date already has logs, its shared work description loads automatically for editing. The session total updates automatically.
3. Press **Tab / Shift+Tab** to move between fields. **Enter** advances through
   the date and time fields and inserts a newline in the work description.
4. Press **F2** to save. Validation errors keep your input intact.
5. Use **↑ / ↓** (or **j / k**) to browse sessions, **Enter / e** to edit the selected session and shared day notes, **d** to delete a session with confirmation, and **q** to quit.

**Esc** cancels an entry, with confirmation when there are unsaved changes.
Within a field, **← / →**, **Home / End**, **Backspace**, and **Delete** edit text.
**Ctrl+U** clears the current field. Up/down arrows move between fields. Clipboard paste is supported in terminals
that provide bracketed paste.

Dates use `YYYY-MM-DD`; the weekday is derived automatically. Times use 24-hour
`HH:MM`. An end time earlier than the start means the following day; the entry
belongs to its starting date. Equal start/end times are rejected.

The total is calculated automatically from start/end times and shown as **HH:MM**
(for example `01:45` for one hour and 45 minutes). It is read-only and skipped by
Tab navigation. The same format is used in Workdays, At a glance, and saved JSON;
day/weekly/monthly totals can exceed 24 hours (for example `125:30`). No decimal-hour
input or conversion is required.

There is one JSON file per date, containing one or more complete sessions and
one shared work description. Saving a new log for an existing date appends its
start/end pair and updates that day's description. Changing the date in a new
form loads the matching day's notes (or clears the notes for an unlogged date).
The Work done panel displays those shared notes for every session of that day.

At a glance sums every session, while Logged days counts unique dates, not
sessions. Editing a selected session changes only that pair of times; editing
its description changes the shared day notes. Deleting a session keeps the
other sessions and shared notes. Deleting the final session removes the day's
file and notes, with an explicit confirmation.

Existing saved session totals are preserved when editing notes. Changing a
start/end time recalculates that session from its entire time span. An existing
session cannot be moved to another date; add a new log on the desired date.

The interface has no persistent status panels. Validation and storage failures
appear in an error dialog; **Enter / Esc** dismisses it without discarding input.

## Projects and local storage

SQLite stores each project's name and absolute hours-folder path in local
application storage. `lazyhours --help` prints the resolved database path;
on Linux it is normally `~/.local/share/lazyhours/projects.sqlite3`.
Daily work entries stay in that project's JSON hours folder.

Use an isolated project database for testing:

```sh
cargo run -- --project-db ./test-projects.sqlite3
```

Switch projects by quitting and reopening the app. Existing hours folders can
be registered as new projects; their existing daily JSON files are loaded.
Back up both the project database (with the app closed) and the hours folders.
If the project database is lost, existing hours folders can be registered again.

## Hours folder

Files use full English month names and unpadded day numbers:

- `hours/2026/October/1.json`
- `hours/2026/October/4.json`
- `hours/2026/December/31.json`

A single session is saved with all four fields at the top level.

```json
{
  "start_time": "09:30",
  "end_time": "11:15",
  "total_time": "01:45",
  "work_done": "Onboarding"
}
```

Adding a second session on the same date puts both sessions in a list and
keeps one total and one description for the day.

```json
{
  "sessions": [
    {"start_time": "09:30", "end_time": "11:15", "total_time": "01:45"},
    {"start_time": "13:00", "end_time": "15:30", "total_time": "02:30"}
  ],
  "total_time": "04:15",
  "work_done": "Onboarding and implementation"
}
```

Each session must have both a valid start and a valid end. Durations use HH:MM;
the day total must match the sum of session totals. The date comes from the
file path. Deleting sessions until one remains restores the single-session
format. Existing one-item lists also load and use the flat format on their next save.

JSON must be valid, without a trailing comma. Invalid files or incomplete
sessions are reported with their path and left unchanged. Unrelated files and
folders outside the year/month/day layout are ignored.

Saves write a temporary file in the same month folder and atomically replace
the saved day. Appending reads the latest file before adding the new session,
so previously saved sessions remain intact. Back up your hours folders as needed.
Avoid simultaneous edits from multiple app instances; the last successful edit
wins. File changes made outside the app appear after restarting or loading
that date in a new log form.

This version focuses on manual session tracking. Timers, invoices, hourly rates,
and exports are outside its current scope.

## Development

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

The modules separate time validation (`model`), project metadata in SQLite (`projects`), daily JSON persistence (`store`),
the searchable picker (`picker`), daily input and application state (`app`), and Ratatui rendering (`ui`). Tests exercise
time validation, exact file format, persistence, project selection and isolation,
keyboard workflows, and rendering.
