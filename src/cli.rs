// herdr-board: the command agents use to write the notes of their own session.
use crate::exec::{exec, herdr_bin};
use crate::notes::{self, Goal, Item};
use serde_json::Value;
use std::process::exit;
use std::time::Duration;

const USAGE: &str = r#"herdr-board — write the goals, tasks, waiting work and questions shown on the board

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

Waiting for the user's answer or OK is a question (ask), not wait.
<g> is the goal number and <n> the item number inside it (see show).
The session comes from CLAUDE_CODE_SESSION_ID or the herdr pane; --session <id> overrides it."#;

fn fail(msg: &str) -> ! {
    eprintln!("herdr-board: {msg}");
    exit(1);
}

/// Takes `--name <value>` out of the arguments, wherever it is.
fn opt(args: &mut Vec<String>, name: &str) -> Option<String> {
    let at = args.iter().position(|a| *a == format!("--{name}"))?;
    let mut taken = args.drain(at..(at + 2).min(args.len()));
    taken.nth(1)
}

fn session_id(args: &mut Vec<String>) -> String {
    let explicit = opt(args, "session").or_else(|| std::env::var("CLAUDE_CODE_SESSION_ID").ok());
    if let Some(id) = explicit.filter(|id| !id.is_empty()) {
        return id;
    }
    if let Some(pane) = std::env::var("HERDR_PANE_ID").ok().filter(|p| !p.is_empty()) {
        let out = exec(&herdr_bin(), &["pane", "get", &pane], None, Duration::from_secs(60));
        eprint!("{}", out.stderr);
        let id = serde_json::from_str::<Value>(&out.stdout).ok().filter(|_| out.ok).and_then(|v| Some(v["result"]["pane"]["agent_session"]["value"].as_str()?.to_string()));
        if let Some(id) = id.filter(|id| !id.is_empty()) {
            return id;
        }
    }
    fail("cannot determine the session; pass --session <id>");
}

/// A 1-based number from the command line as an index.
fn index(n: Option<&String>) -> Option<usize> {
    let n: f64 = notes::trim(n?).parse().ok()?;
    (n.fract() == 0.0 && (1.0..1e15).contains(&n)).then(|| n as usize - 1)
}

fn shown(n: Option<&String>) -> &str {
    n.map_or("undefined", String::as_str)
}

fn goal_at(goals: &[Goal], n: Option<&String>) -> usize {
    match index(n) {
        Some(at) if at < goals.len() => at,
        _ => fail(&format!("no goal {} (check the numbers with show)", shown(n))),
    }
}

fn item_at(list: &[Item], n: Option<&String>, what: &str) -> usize {
    match index(n) {
        Some(at) if at < list.len() => at,
        _ => fail(&format!("no {what} {} (check the numbers with show)", shown(n))),
    }
}

fn need<'a>(value: Option<&'a String>, what: &str) -> &'a str {
    match value {
        Some(value) => value,
        None => fail(&format!("missing {what}\n\n{USAGE}")),
    }
}

fn show(goals: &[Goal]) {
    if goals.is_empty() {
        println!("(no goals)");
        return;
    }
    let mut out = String::new();
    for (gi, goal) in goals.iter().enumerate() {
        out.push_str(&format!("{}. {}: {}\n", gi + 1, goal.state, goal.name));
        for note in &goal.notes {
            out.push_str(&format!("     {note}\n"));
        }
        for (label, list) in [("task", &goal.tasks), ("waiting", &goal.waiting), ("question", &goal.questions)] {
            for (i, item) in list.iter().enumerate() {
                out.push_str(&format!("   {label} {} [{}] {}\n", i + 1, if item.done { "x" } else { " " }, item.text));
                for note in &item.notes {
                    out.push_str(&format!("       {note}\n"));
                }
            }
        }
    }
    print!("{out}");
}

fn check<T>(result: std::io::Result<T>) -> T {
    result.unwrap_or_else(|e| fail(&format!("cannot write the notes: {e}")))
}

pub fn main(mut args: Vec<String>) {
    let id = session_id(&mut args);
    let assume = opt(&mut args, "assume");
    let blocks = opt(&mut args, "blocks");
    let cmd = args.first().map(String::as_str);
    let rest: Vec<&String> = args.iter().skip(1).collect();
    let arg = |at: usize| rest.get(at).copied();
    let mut goals = notes::load(&id);

    match cmd {
        Some("show") => return show(&goals),
        Some("path") => return println!("{}", notes::path_for(&id)),
        Some("raw") => return print!("{}", notes::serialize(&goals)),
        Some("goal") => match arg(0).map(String::as_str) {
            Some("add") => goals.push(Goal::new("active", need(arg(1), "goal"))),
            Some("hold") => {
                let at = goal_at(&goals, arg(1));
                let goal = &mut goals[at];
                goal.state = "on hold".to_string();
                goal.notes.push(format!("reason: {}", need(arg(2), "reason")));
            }
            Some("resume") => {
                let at = goal_at(&goals, arg(1));
                goals[at].state = "active".to_string();
            }
            Some(sub @ ("done" | "drop")) => {
                let at = goal_at(&goals, arg(1));
                let (state, label) = if sub == "done" { ("done", "result") } else { ("dropped", "reason") };
                let result = format!("{label}: {}", need(arg(2), label));
                check(notes::archive(&id, &mut goals, at, state, &result));
                return show(&goals);
            }
            sub => fail(&format!("unknown: goal {}\n\n{USAGE}", sub.unwrap_or(""))),
        },
        Some("task") => match arg(0).map(String::as_str) {
            Some("add") => {
                let at = goal_at(&goals, arg(1));
                goals[at].tasks.push(Item::new(need(arg(2), "task")));
            }
            Some("done") => {
                let at = goal_at(&goals, arg(1));
                let goal = &mut goals[at];
                let at = item_at(&goal.tasks, arg(2), "task");
                goal.tasks[at].done = true;
            }
            sub => fail(&format!("unknown: task {}\n\n{USAGE}", sub.unwrap_or(""))),
        },
        // block / unblock are the old names; sessions started with the old instructions still call them.
        Some("wait" | "block") => {
            let at = goal_at(&goals, arg(0));
            let mut item = Item::new(need(arg(1), "work"));
            item.notes.push(format!("waiting for: {}", need(arg(2), "what it waits for")));
            goals[at].waiting.push(item);
        }
        Some("unwait" | "unblock") => {
            let at = goal_at(&goals, arg(0));
            let goal = &mut goals[at];
            let at = item_at(&goal.waiting, arg(1), "waiting item");
            let waited = goal.waiting.remove(at);
            goal.tasks.push(Item::new(&waited.text));
        }
        Some("ask") => {
            let mut question = Item::new(need(arg(1), "question"));
            question.notes.extend(assume.filter(|a| !a.is_empty()).map(|a| format!("assuming: {a}")));
            question.notes.extend(blocks.filter(|b| !b.is_empty()).map(|b| format!("blocks: {b}")));
            let at = goal_at(&goals, arg(0));
            goals[at].questions.push(question);
        }
        Some("answer") => {
            let at = goal_at(&goals, arg(0));
            let goal = &mut goals[at];
            let at = item_at(&goal.questions, arg(1), "question");
            goal.questions[at].done = true;
            goal.questions[at].notes.push(format!("answer: {}", need(arg(2), "answer")));
        }
        _ => {
            println!("{USAGE}");
            exit(if cmd.is_some_and(|c| !c.is_empty()) { 1 } else { 0 });
        }
    }
    check(notes::save(&id, &goals));
    show(&goals);
}
