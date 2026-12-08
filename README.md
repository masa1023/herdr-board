# herdr-board

A herdr popup that lists every agent session on one screen, ordered by who needs you.

![The board popup: one session expanded with its questions, tasks and waiting work, the others on one line each](docs/screenshot.png)

Two kinds of information are shown:

- **Collected automatically**: agent status, workspace/tab, repository, branch, pull request (state, CI, review) and listening ports.
- **Written by the agents**: goals, tasks, waiting work and open questions, through the bundled `herdr-board` command.

The second part is what makes it useful with many sessions. Each agent writes its questions down instead of only asking them in its own pane, so nothing is lost when several sessions are waiting for you at once.

## Requirements

- macOS (ports are read with `lsof`)
- herdr 0.9.1 or later
- A Rust toolchain (`cargo`), to build the plugin when it is installed or updated. [rustup](https://rustup.rs) or `mise use -g rust` both work
- A [Nerd Font](https://www.nerdfonts.com/) in your terminal, for the column icons
- Optional: `gh` (pull request column), `docker` (ports of compose services)

## Install

```sh
herdr plugin install masa1023/herdr-board
```

The install builds a single binary with `cargo build --release` (see `build.sh`); it takes well under a minute.

Bind the popup to a key in `~/.config/herdr/config.toml`:

```toml
[[keys.command]]
key = "prefix+o"
type = "plugin_action"
command = "masa.board.open"
description = "open board popup"
```

Put `herdr-board` on your `PATH` so agents can call it:

```sh
root=$(herdr plugin list --json | jq -r '.. | objects | select(.plugin_id? == "masa.board") | .plugin_root')
ln -sf "$root/target/release/herdr-board" ~/.local/bin/herdr-board
```

The plugin directory can move when you run `herdr plugin update`. If `herdr-board` stops working after an update, run the two lines again.

## Keys

| Key | Action |
|---|---|
| `/` | Search sessions by workspace, tab, directory, branch, title, goals, tasks and questions. Type to narrow, `↑`/`↓` to move, `Enter` to go, `Esc` to clear |
| `j` / `k`, arrows | Move the selection |
| `Space` | Expand or collapse the selected session |
| `Enter` on a session | Focus that agent and close the popup |
| `Enter` on a question, task or waiting item | Type it into that agent's prompt (not submitted) and focus the agent |
| `x` | Mark the selected task, question or waiting item done / not done |
| `d` | Show the last finished goals of expanded sessions |
| `i` | Show or hide idle sessions |
| `r` | Refresh git, pull request and port information now |
| `q`, `Esc` | Close (`Esc` clears the search first) |

The popup opens with the session you were looking at selected and expanded.

## Teaching agents to use it

Agents only write to the board if you tell them to. Add something like this to your agent instructions (`CLAUDE.md`, `AGENTS.md`, …):

```markdown
## board

When running inside herdr (`HERDR_ENV=1`), report the state of your session with `herdr-board`.
The user watches all sessions on one board and answers from there.
Run `herdr-board` for the command list and `herdr-board show` for the current notes and their numbers.

- **Goals**: if a request continues the current goal, add tasks to it; if it is a different topic, add a goal with `goal add`. Do not create a goal for something that takes one or two tool calls.
- **Tasks**: before starting, split the work into 3–7 tasks with `task add`, and run `task done` as each one finishes.
- **Waiting**: work that cannot start yet because it waits for something other than the user (another task, a merge, a deploy, someone else) goes in with `wait` and what it waits for, not with `task add`. When the wait is over, `unwait` turns it into a task. Waiting for the user's answer or OK is a question (`ask`), never `wait`.
- **Questions**: write a question with `ask` before asking the user. Keep working on whatever does not depend on the answer. Use `--assume` when you proceed on an assumption and `--blocks` when some work cannot proceed. Stop only when everything is waiting. Record the reply with `answer`.
- **Finishing**: when all tasks and questions are settled, run `goal done`; if the goal is abandoned, `goal drop`.
- If `herdr-board` is missing or fails, carry on without it.
```

## `herdr-board`

```
herdr-board show                              print the current notes with their numbers
herdr-board goal add "<goal>"                 add a goal
herdr-board goal hold <g> "<reason>"          put it on hold
herdr-board goal resume <g>                   make it active again
herdr-board goal done <g> "<result>"          finished (moved to the archive file)
herdr-board goal drop <g> "<reason>"          abandoned (moved to the archive file)
herdr-board task add <g> "<task>"
herdr-board task done <g> <n>
herdr-board wait <g> "<work>" "<what it waits for>"
                                              work that waits for something other than the user
                                              (a merge, a deploy, another task, someone else)
herdr-board unwait <g> <n>                    the wait is over; it becomes a task
herdr-board ask <g> "<question>" [--assume "<working assumption>"] [--blocks "<work that is waiting>"]
herdr-board answer <g> <n> "<answer>"
herdr-board path
```

The session is taken from `CLAUDE_CODE_SESSION_ID`, or from the agent session herdr reports for the current pane. `--session <id>` overrides both.

Waiting for the user's answer or OK is a question (`ask`), not `wait`. The board shows open questions under "Needs you"; waiting work is only listed inside its goal.

## Where the notes live

One Markdown file per agent session in `~/.local/state/herdr-board/` (override with `HERDR_BOARD_DIR`):

- `<session-id>.md` — active and on-hold goals
- `<session-id>.done.md` — finished and dropped goals
- `board.log` — the herdr commands the board ran and their errors

Notes of sessions that no longer exist are deleted after 30 days without changes.

## Development

```sh
cargo build --release   # what the install runs; `herdr plugin link .` does not build for you
cargo test              # needs macOS: the board is run in a terminal made by script(1)
```

`herdr-board board` is the popup (`--once` prints one frame and exits) and `herdr-board open` is the action that opens it.

The tests replay fixed scenarios (`tests/*-scenario.sh`) against stub `herdr`, `git`, `gh`, `lsof` and `docker` commands and compare the output with the transcripts in `tests/expected/`. Those were recorded from the original Node.js implementation, so the command's output, the file format and the screen stay what they were. When you change the behaviour on purpose, record the transcript again (the commands are at the top of `tests/scenarios.rs`) and review the diff.

## License

MIT
