// Lists every herdr agent, ordered: needs you → working → idle.
// Status, branch, PR and ports are collected automatically; goals, tasks, waiting work and questions come from the notes agents write with herdr-board.
use crate::exec::{exec, herdr_bin, run};
use crate::notes::{self, Goal, Kind};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::io::{IsTerminal, Read, Write};
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(15);
const TTL_HERDR: Duration = Duration::from_secs(2);
const TTL_GIT: Duration = Duration::from_secs(10);
const TTL_PORTS: Duration = Duration::from_secs(15);
const TTL_PR: Duration = Duration::from_secs(120);

struct Section {
    title: &'static str,
    statuses: &'static [&'static str],
}
const SECTIONS: [Section; 3] = [Section { title: "Needs you", statuses: &["blocked", "done"] }, Section { title: "Working", statuses: &["working"] }, Section { title: "Idle", statuses: &["idle"] }];

fn glyph(status: &str) -> (&'static str, &'static str) {
    match status {
        "blocked" => ("⚠", "33"),
        "done" => ("✓", "32"),
        "working" => ("●", "36"),
        "idle" => ("○", "90"),
        _ => ("?", "0"),
    }
}

// Nerd Font icons. They label each value in place of a column header row.
const ICON_REPO: &str = "\u{f401}";
const ICON_BRANCH: &str = "\u{e0a0}";
const ICON_PR: &str = "\u{f407}";
const ICON_PORTS: &str = "\u{f1e6}";
const ICON_TASKS: &str = "\u{f0ae}";
const ICON_OPEN: &str = "?";
const ICON_GOAL: &str = "\u{f140}";

// ---- state ----
struct Agent {
    pane_id: String,
    tab_id: Option<String>,
    workspace_id: Option<String>,
    cwd: Option<String>,
    status: String,
    session: Option<String>,
    title: String,
}

#[derive(Clone)]
struct Git {
    at: Instant,
    top: Option<String>,
    branch: Option<String>,
}

struct Pr {
    at: Instant,
    label: String,
}

/// What the refresh thread collects and the screen reads.
#[derive(Default)]
struct Data {
    agents: Vec<Agent>,
    tabs: HashMap<String, String>,
    workspaces: HashMap<String, String>,
    git: HashMap<String, Git>,
    pr: HashMap<String, Pr>,
    ports_at: Option<Instant>,
    ports: Vec<(u64, String)>,
    error: Option<&'static str>,
    pruned: bool,
}

type Shared = Arc<Mutex<Data>>;

fn lock(data: &Shared) -> MutexGuard<'_, Data> {
    data.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// What the keys change.
struct Ui {
    selected: usize,
    sel_key: Option<String>,
    show_idle: bool,
    expanded: Option<String>,
    show_done: bool,
    flash: Option<String>,
    query: String,
    searching: bool,
}

fn text(value: &Value) -> Option<String> {
    value.as_str().filter(|s| !s.is_empty()).map(str::to_string)
}

fn herdr_json(herdr: &str, args: &[&str]) -> Option<Value> {
    let out = run(herdr, args, None, TIMEOUT)?;
    let result = serde_json::from_str::<Value>(&out).ok()?["result"].take();
    (!result.is_null()).then_some(result)
}

fn labels(result: Option<Value>, list: &str, id: &str) -> Option<HashMap<String, String>> {
    let result = result?;
    let entries = result[list].as_array()?;
    Some(entries.iter().filter_map(|e| Some((e[id].as_str()?.to_string(), e["label"].as_str()?.to_string()))).collect())
}

fn refresh_herdr(data: &Shared, herdr: &str) {
    let (agents, tabs, workspaces) = thread::scope(|s| {
        let tabs = s.spawn(|| herdr_json(herdr, &["tab", "list"]));
        let workspaces = s.spawn(|| herdr_json(herdr, &["workspace", "list"]));
        (herdr_json(herdr, &["agent", "list"]), tabs.join().ok().flatten(), workspaces.join().ok().flatten())
    });
    let mut d = lock(data);
    let Some(agents) = agents.as_ref().and_then(|a| a["agents"].as_array()) else {
        d.error = Some("Cannot reach herdr");
        return;
    };
    d.error = None;
    d.agents = agents
        .iter()
        .map(|a| Agent {
            pane_id: a["pane_id"].as_str().unwrap_or("").to_string(),
            tab_id: text(&a["tab_id"]),
            workspace_id: text(&a["workspace_id"]),
            cwd: text(&a["cwd"]),
            status: a["agent_status"].as_str().unwrap_or("").to_string(),
            session: text(&a["agent_session"]["value"]),
            title: a["terminal_title_stripped"].as_str().unwrap_or("").to_string(),
        })
        .collect();
    if !d.pruned {
        d.pruned = true;
        notes::prune(&d.agents.iter().filter_map(|a| a.session.clone()).collect::<HashSet<_>>());
    }
    if let Some(tabs) = labels(tabs, "tabs", "tab_id") {
        d.tabs = tabs;
    }
    if let Some(workspaces) = labels(workspaces, "workspaces", "workspace_id") {
        d.workspaces = workspaces;
    }
}

fn refresh_git(data: &Shared, cwd: &str) {
    {
        let mut d = lock(data);
        let now = Instant::now();
        match d.git.get_mut(cwd) {
            Some(cached) if now - cached.at < TTL_GIT => return,
            Some(cached) => cached.at = now,
            None => {
                d.git.insert(cwd.to_string(), Git { at: now, top: None, branch: None });
            }
        }
    }
    let (top, status) = thread::scope(|s| {
        let status = s.spawn(|| run("git", &["-C", cwd, "status", "--porcelain=v2", "--branch"], None, TIMEOUT));
        (run("git", &["-C", cwd, "rev-parse", "--show-toplevel"], None, TIMEOUT), status.join().ok().flatten())
    });
    let mut info = Git { at: Instant::now(), top: None, branch: None };
    if let (Some(top), Some(status)) = (top.filter(|t| !t.is_empty()), status.filter(|s| !s.is_empty())) {
        info.top = Some(top.trim().to_string());
        info.branch = status.split('\n').filter_map(|line| line.strip_prefix("# branch.head ")).next_back().map(str::to_string);
    }
    lock(data).git.insert(cwd.to_string(), info);
}

fn pr_label(pr: &Value) -> String {
    if !pr.is_object() {
        return String::new();
    }
    let no_checks = Vec::new();
    let checks = pr["statusCheckRollup"].as_array().unwrap_or(&no_checks);
    let failed = checks.iter().any(|c| {
        let outcome = if c["conclusion"].is_null() { &c["state"] } else { &c["conclusion"] };
        matches!(outcome.as_str(), Some("FAILURE" | "ERROR" | "TIMED_OUT" | "CANCELLED"))
    });
    let pending = checks.iter().any(|c| c["conclusion"].as_str().unwrap_or("").is_empty() && c["status"] != "COMPLETED" && c["state"] != "SUCCESS");
    let ci = match (checks.is_empty(), failed, pending) {
        (true, _, _) => "",
        (_, true, _) => " ✗CI",
        (_, _, true) => " …CI",
        _ => " ✓CI",
    };
    let kind = match pr["state"].as_str() {
        Some("MERGED") => "merged",
        Some("CLOSED") => "closed",
        _ if pr["isDraft"] == true => "draft",
        _ => "open",
    };
    let review = match pr["reviewDecision"].as_str() {
        Some("APPROVED") => " ✓approved",
        Some("CHANGES_REQUESTED") => " ✗changes",
        _ => "",
    };
    format!("#{} {kind}{ci}{review}", pr["number"])
}

fn pr_key(top: &str, branch: &str) -> String {
    format!("{top}\0{branch}")
}

/// Marks the pull request of a branch as being fetched; false when it is fresh or the branch has none worth asking for.
fn pr_due(data: &Shared, top: &str, branch: &str) -> bool {
    if branch.is_empty() || ["(detached)", "main", "master", "develop"].contains(&branch) {
        return false;
    }
    let mut d = lock(data);
    let now = Instant::now();
    match d.pr.get_mut(&pr_key(top, branch)) {
        Some(cached) if now - cached.at < TTL_PR => return false,
        Some(cached) => cached.at = now,
        None => {
            d.pr.insert(pr_key(top, branch), Pr { at: now, label: String::new() });
        }
    }
    true
}

fn fetch_pr(data: &Shared, top: &str, branch: &str) {
    let out = run("gh", &["pr", "view", branch, "--json", "number,state,isDraft,reviewDecision,statusCheckRollup"], Some(top), TIMEOUT);
    let pr = out.and_then(|out| serde_json::from_str::<Value>(&out).ok()).unwrap_or(Value::Null);
    lock(data).pr.insert(pr_key(top, branch), Pr { at: Instant::now(), label: pr_label(&pr) });
}

fn is_version(cmd: &str) -> bool {
    let parts: Vec<&str> = cmd.split('.').collect();
    parts.len() == 3 && parts.iter().all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
}

fn refresh_ports(data: &Shared) {
    {
        let mut d = lock(data);
        if d.ports_at.is_some_and(|at| at.elapsed() < TTL_PORTS) {
            return;
        }
        d.ports_at = Some(Instant::now());
    }
    let Some(listen) = run("lsof", &["-nP", "-iTCP", "-sTCP:LISTEN", "-Fpcn"], None, TIMEOUT).filter(|out| !out.is_empty()) else { return };
    struct Proc<'a> {
        pid: &'a str,
        ports: Vec<u64>,
    }
    let mut procs: Vec<Proc> = Vec::new();
    let mut current = false;
    for line in listen.split('\n') {
        if let Some(pid) = line.strip_prefix('p') {
            procs.retain(|p| p.pid != pid);
            procs.push(Proc { pid, ports: Vec::new() });
            current = true;
        } else if let Some(cmd) = line.strip_prefix('c').filter(|_| current) {
            // Claude Code itself (its process name is a version number) listens on internal ports; those are not dev servers.
            if is_version(cmd) {
                procs.pop();
                current = false;
            }
        } else if let Some(name) = line.strip_prefix('n').filter(|_| current) {
            let port = name.rsplit(':').next().filter(|_| name.contains(':')).and_then(|p| if p.bytes().all(|b| b.is_ascii_digit()) { p.parse::<u64>().ok() } else { None });
            if let (Some(port), Some(proc)) = (port, procs.last_mut()) {
                if !proc.ports.contains(&port) {
                    proc.ports.push(port);
                }
            }
        }
    }
    let mut list: Vec<(u64, String)> = Vec::new();
    // Ports of docker compose containers belong to com.docker.backend, so map them through the compose working directory.
    let docker = run("docker", &["ps", "--format", "{{.Label \"com.docker.compose.project.working_dir\"}}\t{{.Ports}}"], None, Duration::from_secs(5));
    for line in docker.unwrap_or_default().split('\n') {
        let mut fields = line.split('\t');
        let (Some(dir), Some(published)) = (fields.next().filter(|d| !d.is_empty()), fields.next().filter(|p| !p.is_empty())) else { continue };
        // Every ":<digits>->" in something like "0.0.0.0:5432->5432/tcp, :::5432->5432/tcp".
        for (at, _) in published.match_indices("->") {
            let digits = published[..at].bytes().rev().take_while(u8::is_ascii_digit).count();
            let start = at - digits;
            if digits > 0 && published[..start].ends_with(':') {
                if let Ok(port) = published[start..at].parse() {
                    list.push((port, dir.to_string()));
                }
            }
        }
    }
    if !procs.is_empty() {
        let pids = procs.iter().map(|p| p.pid).collect::<Vec<_>>().join(",");
        let cwds = run("lsof", &["-a", "-d", "cwd", "-p", &pids, "-Fpn"], None, TIMEOUT).unwrap_or_default();
        let mut proc = None;
        for line in cwds.split('\n') {
            if let Some(pid) = line.strip_prefix('p') {
                proc = procs.iter().find(|p| p.pid == pid);
            } else if let (Some(cwd), Some(proc)) = (line.strip_prefix('n'), proc) {
                list.extend(proc.ports.iter().map(|port| (*port, cwd.to_string())));
            }
        }
    }
    lock(data).ports = list;
}

/// `notify` is called whenever there is something new to draw; `wait_for_prs` makes the pull requests part of this refresh.
fn refresh_all(data: &Shared, herdr: &str, wait_for_prs: bool, notify: &Sender<Event>) {
    refresh_herdr(data, herdr);
    // git and port lookups can take seconds; draw what we already have first.
    let _ = notify.send(Event::Redraw);
    let mut cwds: Vec<String> = Vec::new();
    for cwd in lock(data).agents.iter().filter_map(|a| a.cwd.clone()) {
        if !cwds.contains(&cwd) {
            cwds.push(cwd);
        }
    }
    thread::scope(|s| {
        s.spawn(|| refresh_ports(data));
        for cwd in &cwds {
            s.spawn(|| refresh_git(data, cwd));
        }
    });
    let mut jobs: Vec<(String, String)> = Vec::new();
    {
        let d = lock(data);
        for cwd in &cwds {
            if let Some(Git { top: Some(top), branch, .. }) = d.git.get(cwd) {
                let job = (top.clone(), branch.clone().unwrap_or_default());
                if !jobs.contains(&job) {
                    jobs.push(job);
                }
            }
        }
    }
    jobs.retain(|(top, branch)| pr_due(data, top, branch));
    if wait_for_prs {
        thread::scope(|s| {
            for (top, branch) in &jobs {
                s.spawn(|| fetch_pr(data, top, branch));
            }
        });
    } else {
        for (top, branch) in jobs {
            let (data, notify) = (data.clone(), notify.clone());
            thread::spawn(move || {
                fetch_pr(&data, &top, &branch);
                let _ = notify.send(Event::Redraw);
            });
        }
    }
}

// ---- rendering ----
fn is_wide(c: char) -> bool {
    matches!(c as u32, 0x1100..=0x115f | 0x2e80..=0xa4cf | 0xac00..=0xd7a3 | 0xf900..=0xfaff | 0xfe30..=0xfe4f | 0xff00..=0xff60 | 0xffe0..=0xffe6 | 0x1f300..=0x1faff)
}

fn width(s: &str) -> i64 {
    s.chars().map(|c| if is_wide(c) { 2 } else { 1 }).sum()
}

/// Pads or cuts a string to exactly `w` columns.
fn fit(s: &str, w: i64) -> String {
    if w <= 0 {
        return String::new();
    }
    let total = width(s);
    if total <= w {
        return format!("{s}{}", " ".repeat((w - total) as usize));
    }
    let mut out = String::new();
    let mut n = 0;
    for c in s.chars() {
        let cw = if is_wide(c) { 2 } else { 1 };
        if n + cw > w - 1 {
            break;
        }
        out.push(c);
        n += cw;
    }
    format!("{out}…{}", " ".repeat((w - n - 1) as usize))
}

struct Row {
    pane_id: String,
    status: String,
    session: Option<String>,
    goals: Vec<Goal>,
    open: usize,
    place: String,
    repo: String,
    branch: String,
    pr: String,
    ports: String,
    tasks: String,
    summary: String,
    haystack: String,
}

fn rows(data: &Data) -> Vec<Row> {
    let home = notes::home();
    data.agents
        .iter()
        .map(|a| {
            let git = a.cwd.as_ref().and_then(|cwd| data.git.get(cwd));
            let git_top = git.and_then(|g| g.top.as_deref());
            let branch = git.and_then(|g| g.branch.as_deref()).unwrap_or("");
            let cwd = a.cwd.as_deref().unwrap_or("");
            let top = git_top.unwrap_or(cwd);
            let under = format!("{top}/");
            let mut ports: Vec<u64> = data.ports.iter().filter(|(_, cwd)| cwd == top || cwd.starts_with(&under)).map(|(port, _)| *port).collect();
            ports.sort_unstable();
            ports.dedup();
            let workspace_id = a.workspace_id.as_deref().unwrap_or("");
            let ws = data.workspaces.get(workspace_id).map_or(workspace_id, String::as_str);
            let tab = a.tab_id.as_ref().and_then(|id| data.tabs.get(id)).map_or("", String::as_str);
            let goals = a.session.as_deref().map(notes::load).unwrap_or_default();
            let running: Vec<&Goal> = goals.iter().filter(|g| g.state == "active").collect();
            let (done, total) = goals.iter().flat_map(|g| &g.tasks).fold((0, 0), |(done, total), t| (done + usize::from(t.done), total + 1));
            let summary = match (running.last(), goals.last()) {
                (Some(goal), _) if goals.len() > 1 => format!("[{}] {}", goals.len(), goal.name),
                (Some(goal), _) => goal.name.clone(),
                // Show the goal when there is one; otherwise fall back to the terminal title.
                (None, Some(goal)) => format!("(on hold) {}", goal.name),
                (None, None) => a.title.clone(),
            };
            let mut haystack: Vec<&str> = vec![ws, tab, cwd, branch, &a.title];
            for goal in &goals {
                haystack.push(&goal.name);
                haystack.extend(goal.tasks.iter().chain(&goal.questions).chain(&goal.waiting).map(|item| item.text.as_str()));
            }
            Row {
                pane_id: a.pane_id.clone(),
                status: a.status.clone(),
                session: a.session.clone(),
                open: goals.iter().flat_map(|g| &g.questions).filter(|q| !q.done).count(),
                place: if tab.is_empty() { ws.to_string() } else { format!("{ws}/{tab}") },
                repo: match git_top {
                    Some(top) => top.rsplit('/').next().unwrap_or("").to_string(),
                    None => cwd.replacen(&home, "~", 1),
                },
                branch: branch.to_string(),
                pr: git_top.and_then(|top| data.pr.get(&pr_key(top, branch))).map(|pr| pr.label.clone()).unwrap_or_default(),
                ports: ports.iter().map(|p| format!(":{p}")).collect::<Vec<_>>().join(" "),
                tasks: if total > 0 { format!("{done}/{total}") } else { String::new() },
                summary,
                haystack: haystack.into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n").to_lowercase(),
                goals,
            }
        })
        .collect()
}

/// A line of the screen that can be selected: a session, or a question, task or waiting item of one.
#[derive(Clone)]
struct Entry {
    pane_id: String,
    status: String,
    session: Option<String>,
    item: Option<(Kind, String)>,
}

impl Entry {
    fn key(&self) -> String {
        let (kind, text) = match &self.item {
            Some((Kind::Task, text)) => ("task", text.as_str()),
            Some((Kind::Waiting, text)) => ("waiting", text.as_str()),
            Some((Kind::Question, text)) => ("question", text.as_str()),
            None => ("", ""),
        };
        format!("{}\0{kind}\0{text}", self.pane_id)
    }
}

struct Screen {
    once: bool,
    tty: bool,
}

impl Screen {
    fn size(&self) -> (i64, usize) {
        let mut size: libc::winsize = unsafe { std::mem::zeroed() };
        let known = self.tty && unsafe { libc::ioctl(libc::STDOUT_FILENO, libc::TIOCGWINSZ, &mut size) } == 0;
        let or = |value: u16, default| if known && value > 0 { value as usize } else { default };
        (or(size.ws_col, 120) as i64, or(size.ws_row, 40))
    }

    fn paint(&self, s: &str, code: &str) -> String {
        if self.once && !self.tty {
            s.to_string()
        } else {
            format!("\x1b[{code}m{s}\x1b[0m")
        }
    }

    fn build(&self, data: &Data, ui: &Ui) -> (Vec<String>, Vec<Entry>) {
        // Every space-separated word of the query must appear somewhere in the session.
        let query = ui.query.to_lowercase();
        let words: Vec<&str> = query.split(notes::is_space).filter(|w| !w.is_empty()).collect();
        let all: Vec<Row> = rows(data).into_iter().filter(|r| words.iter().all(|w| r.haystack.contains(w))).collect();
        let cols = self.size().0;
        let mut lines: Vec<String> = Vec::new();
        let mut selectable: Vec<Entry> = Vec::new();
        // Shrink columns in narrow panes and clip the rest (wrapping would break the row layout).
        // where, repo, branch, pr, ports, tasks, open
        let w: [i64; 7] = if cols >= 150 {
            [18, 22, 28, 24, 18, 8, 4]
        } else if cols >= 110 {
            [16, 16, 22, 18, 13, 8, 4]
        } else {
            [14, 12, 16, 12, 8, 8, 4]
        };
        let fixed = 2 + w.iter().map(|w| w + 1).sum::<i64>();
        let title_w = (cols - fixed - 1).max(8);
        let clip = |line: &str| fit(line, cols - 1).trim_end_matches(notes::is_space).to_string();
        // No icon for an empty cell.
        let cell = |icon: &str, text: &str, w: i64| fit(&if text.is_empty() { String::new() } else { format!("{icon} {text}") }, w);
        macro_rules! push {
            ($entry:expr, $line:expr, $color:expr) => {{
                let line = clip(&$line);
                lines.push(if !self.once && selectable.len() == ui.selected { format!("\x1b[7m{line}\x1b[0m") } else { self.paint(&line, $color) });
                selectable.push($entry);
            }};
        }
        macro_rules! sub {
            ($line:expr) => {
                lines.push(self.paint(&clip(&$line), "90"))
            };
        }

        lines
            .push(self.paint(&clip(&format!(" board  {} sessions  │ / search │ j/k select │ Space expand │ Enter go/type │ x done │ d finished goals │ i idle │ r refresh │ q quit", all.len())), "1"));
        if ui.searching || !ui.query.is_empty() {
            let cursor = if ui.searching { "▏" } else { "" };
            let plural = if all.len() == 1 { "" } else { "es" };
            lines.push(self.paint(&clip(&format!(" / {}{cursor}   {} match{plural} │ ↑/↓ select │ Enter go │ Esc clear", ui.query, all.len())), "1;35"));
        }
        if let Some(error) = data.error {
            lines.push(self.paint(&format!(" {error}"), "31"));
        }
        if let Some(flash) = &ui.flash {
            lines.push(self.paint(&clip(&format!(" {flash}")), "32"));
        }

        let needs_me = |r: &Row| r.open > 0 || SECTIONS[0].statuses.contains(&r.status.as_str());
        for (si, section) in SECTIONS.iter().enumerate() {
            let attention = si == 0;
            let items: Vec<&Row> = all.iter().filter(|r| if attention { needs_me(r) } else { !needs_me(r) && section.statuses.contains(&r.status.as_str()) }).collect();
            let collapsed = section.title == "Idle" && !ui.show_idle && ui.query.is_empty();
            let open: usize = items.iter().map(|r| r.open).sum();
            let mut header = format!("{} ({})", section.title, items.len());
            if open > 0 {
                header.push_str(&format!("  {open} open question{}", if open > 1 { "s" } else { "" }));
            }
            if collapsed {
                header.push_str("  — press i to show");
            }
            lines.push(String::new());
            lines.push(self.paint(&header, if attention && !items.is_empty() { "1;33" } else { "1" }));
            if collapsed {
                continue;
            }
            for r in items {
                let entry =
                    |item: Option<(Kind, &str)>| Entry { pane_id: r.pane_id.clone(), status: r.status.clone(), session: r.session.clone(), item: item.map(|(kind, text)| (kind, text.to_string())) };
                let questions = if r.open > 0 { r.open.to_string() } else { String::new() };
                let cells = [
                    fit(&r.place, w[0]),
                    cell(ICON_REPO, &r.repo, w[1]),
                    cell(ICON_BRANCH, &r.branch, w[2]),
                    cell(ICON_PR, &r.pr, w[3]),
                    cell(ICON_PORTS, &r.ports, w[4]),
                    cell(ICON_TASKS, &r.tasks, w[5]),
                    cell(ICON_OPEN, &questions, w[6]),
                    cell(ICON_GOAL, &r.summary, title_w),
                ];
                let (mark, color) = glyph(&r.status);
                push!(entry(None), format!("{mark} {}", cells.join(" ")), color);
                // Collapsed sessions take one line; open questions show only as a count.
                if !self.once && ui.expanded.as_deref() != Some(&r.pane_id) {
                    continue;
                }
                // One frame per goal, split into Questions, Tasks and Waiting.
                for (gi, g) in r.goals.iter().enumerate() {
                    let held = g.state == "on hold";
                    lines.push(self.paint(&clip(&format!("  ┏ Goal {}  {}  {}", gi + 1, g.state, g.name)), if held { "90" } else { "1;36" }));
                    for note in &g.notes {
                        sub!(format!("  ┃   {note}"));
                    }
                    let open: Vec<_> = g.questions.iter().filter(|q| !q.done).collect();
                    if !open.is_empty() {
                        lines.push(self.paint(&clip(&format!("  ┃ Questions {}", open.len())), "1;33"));
                        for q in open {
                            push!(entry(Some((Kind::Question, &q.text))), format!("  ┃   ? {}", q.text), "33");
                            for note in &q.notes {
                                sub!(format!("  ┃       {note}"));
                            }
                        }
                    }
                    if !g.tasks.is_empty() {
                        lines.push(self.paint(&clip(&format!("  ┃ Tasks {}/{}", g.tasks.iter().filter(|t| t.done).count(), g.tasks.len())), "1"));
                        for t in &g.tasks {
                            push!(entry(Some((Kind::Task, &t.text))), format!("  ┃   {} {}", if t.done { "☑" } else { "☐" }, t.text), if t.done { "90" } else { "0" });
                        }
                    }
                    let waiting: Vec<_> = g.waiting.iter().filter(|x| !x.done).collect();
                    if !waiting.is_empty() {
                        lines.push(self.paint(&clip(&format!("  ┃ Waiting {}", waiting.len())), "35"));
                        for b in waiting {
                            push!(entry(Some((Kind::Waiting, &b.text))), format!("  ┃   ◷ {}", b.text), "35");
                            for note in &b.notes {
                                sub!(format!("  ┃       {note}"));
                            }
                        }
                    }
                    lines.push(self.paint("  ┗", if held { "90" } else { "36" }));
                }
                if let Some(id) = r.session.as_deref().filter(|_| ui.show_done) {
                    let done = notes::load_done(id);
                    for g in &done[done.len().saturating_sub(5)..] {
                        let last = g.notes.last().map(|n| format!("  — {n}")).unwrap_or_default();
                        sub!(format!("  ▹ {}: {}{last}", g.state, g.name));
                    }
                    if done.is_empty() {
                        sub!("  ▹ no finished goals yet");
                    }
                }
            }
        }
        (lines, selectable)
    }

    /// Draws the screen and returns the lines that can be selected.
    fn render(&self, data: &Data, ui: &mut Ui) -> Vec<Entry> {
        let (mut lines, mut selectable) = self.build(data, ui);
        // Follow the selected item when rows reorder on refresh (an index alone would end up on another session).
        if let Some(at) = ui.sel_key.as_ref().and_then(|key| selectable.iter().position(|e| e.key() == *key)) {
            if at != ui.selected {
                ui.selected = at;
                (lines, selectable) = self.build(data, ui);
            }
        }
        if ui.selected >= selectable.len() {
            ui.selected = selectable.len().saturating_sub(1);
        }
        ui.sel_key = selectable.get(ui.selected).map(Entry::key);
        // Scroll so the selected row stays on screen.
        let rows_max = self.size().1;
        let sel_line = lines.iter().position(|l| l.starts_with("\x1b[7m")).unwrap_or(0);
        let offset = if sel_line >= rows_max { sel_line - rows_max + 2 } else { 0 };
        let visible: Vec<String> = lines.iter().skip(offset).take(rows_max).map(|l| format!("{l}\x1b[K")).collect();
        write(&format!("\x1b[H{}\x1b[J", visible.join("\n")));
        selectable
    }
}

fn write(s: &str) {
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(s.as_bytes());
    let _ = out.flush();
}

// ---- actions ----
/// Toggle done/undone. Re-read the file before writing because the agent may be writing at the same time.
fn toggle(entry: &Entry) {
    let (Some(id), Some((kind, text))) = (&entry.session, &entry.item) else { return };
    let mut goals = notes::load(id);
    let Some(item) = goals.iter_mut().flat_map(|g| g.list_mut(*kind)).find(|item| item.text == *text) else { return };
    item.done = !item.done;
    let _ = notes::save(id, &goals);
}

/// Runs a herdr command and returns the reason when it fails, so it can be shown.
fn herdr_do(herdr: &str, args: &[&str]) -> Option<String> {
    let out = exec(herdr, args, None, TIMEOUT);
    let error = (!out.ok).then(|| {
        let message = out.spawn_error.unwrap_or_else(|| format!("Command failed: {herdr} {}", args.join(" ")));
        let detail = [out.stderr, out.stdout, message].into_iter().find(|s| !s.is_empty()).unwrap_or_default();
        notes::trim(&detail).rsplit('\n').next().unwrap_or("").to_string()
    });
    let line = format!("{} {} {}\n", notes::timestamp(), args[..args.len().min(3)].join(" "), error.as_deref().unwrap_or("ok"));
    if let Ok(mut log) = std::fs::OpenOptions::new().create(true).append(true).open(notes::join(&[&notes::dir(), "board.log"])) {
        let _ = log.write_all(line.as_bytes());
    }
    error
}

/// Type a question, task or waiting item into the agent's prompt without submitting it, so the user can finish the message.
/// Returns what went wrong, if anything.
fn activate(herdr: &str, target: &Entry) -> Option<String> {
    // Typing into an agent that is blocked on a dialog would pick one of its options.
    if let Some((kind, text)) = target.item.as_ref().filter(|_| target.status != "blocked") {
        let label = match kind {
            Kind::Task => "Task",
            Kind::Waiting => "Waiting",
            Kind::Question => "Question",
        };
        if let Some(error) = herdr_do(herdr, &["pane", "send-text", &target.pane_id, &format!("{label} \"{text}\": ")]) {
            return Some(format!("✗ Typing failed: {error}"));
        }
    }
    herdr_do(herdr, &["agent", "focus", &target.pane_id]).map(|error| format!("✗ Focus failed: {error}"))
}

// ---- terminal ----
enum Event {
    Key(String),
    Resize,
    Quit,
    Redraw,
}

static SIGNAL_PIPE: AtomicI32 = AtomicI32::new(-1);

extern "C" fn on_signal(signal: libc::c_int) {
    let byte = signal as u8;
    unsafe { libc::write(SIGNAL_PIPE.load(Ordering::Relaxed), (&raw const byte).cast(), 1) };
}

/// Signal handlers may do very little, so they write the signal number to a pipe and a thread turns it into an event.
fn watch_signals(events: Sender<Event>) {
    let mut fds = [0; 2];
    if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
        return;
    }
    SIGNAL_PIPE.store(fds[1], Ordering::Relaxed);
    for signal in [libc::SIGINT, libc::SIGTERM, libc::SIGWINCH] {
        unsafe { libc::signal(signal, on_signal as extern "C" fn(libc::c_int) as libc::sighandler_t) };
    }
    thread::spawn(move || loop {
        let mut byte = 0u8;
        if unsafe { libc::read(fds[0], (&raw mut byte).cast(), 1) } != 1 {
            continue;
        }
        let event = if libc::c_int::from(byte) == libc::SIGWINCH { Event::Resize } else { Event::Quit };
        if events.send(event).is_err() {
            break;
        }
    });
}

/// Puts the terminal in raw mode (keys arrive one at a time, unechoed) and returns the settings to restore.
fn raw_mode() -> Option<libc::termios> {
    let mut saved: libc::termios = unsafe { std::mem::zeroed() };
    if unsafe { libc::tcgetattr(libc::STDIN_FILENO, &mut saved) } != 0 {
        return None;
    }
    let mut raw = saved;
    raw.c_iflag &= !(libc::BRKINT | libc::ICRNL | libc::INPCK | libc::ISTRIP | libc::IXON);
    // Output processing stays on: the screen is written with bare newlines.
    raw.c_oflag |= libc::ONLCR;
    raw.c_cflag |= libc::CS8;
    raw.c_lflag &= !(libc::ECHO | libc::ICANON | libc::IEXTEN | libc::ISIG);
    raw.c_cc[libc::VMIN] = 1;
    raw.c_cc[libc::VTIME] = 0;
    unsafe { libc::tcsetattr(libc::STDIN_FILENO, libc::TCSADRAIN, &raw) };
    Some(saved)
}

fn quit(saved: Option<libc::termios>) -> ! {
    if let Some(saved) = saved {
        unsafe { libc::tcsetattr(libc::STDIN_FILENO, libc::TCSADRAIN, &saved) };
    }
    write("\x1b[?25h\x1b[?1049l");
    std::process::exit(0);
}

enum Refresh {
    /// Forget what is cached about git, pull requests and ports first.
    Everything,
}

// ---- startup ----
pub fn main(args: &[String]) {
    let herdr = herdr_bin();
    let data: Shared = Arc::default();
    let screen = Screen { once: args.iter().any(|a| a == "--once"), tty: std::io::stdout().is_terminal() };
    let mut ui = Ui { selected: 0, sel_key: None, show_idle: true, expanded: None, show_done: false, flash: None, query: String::new(), searching: false };
    let (events, inbox) = mpsc::channel();

    if screen.once {
        refresh_all(&data, &herdr, true, &events);
        println!("{}", screen.build(&lock(&data), &ui).0.join("\n"));
        return;
    }

    write("\x1b[?1049h\x1b[?25l");
    watch_signals(events.clone());
    let saved = if std::io::stdin().is_terminal() { raw_mode() } else { None };
    if saved.is_some() {
        let events = events.clone();
        thread::spawn(move || {
            let mut buf = vec![0u8; 65_536];
            let mut stdin = std::io::stdin().lock();
            // One read is one key: an escape sequence or a pasted text arrives in one piece.
            while let Ok(n @ 1..) = stdin.read(&mut buf) {
                if events.send(Event::Key(String::from_utf8_lossy(&buf[..n]).into_owned())).is_err() {
                    break;
                }
            }
        });
    }

    refresh_herdr(&data, &herdr);
    // The pane that was focused when the popup opened (passed by `herdr-board open`). Its session is selected first.
    // If the focused pane was not an agent, pick an agent in the same tab.
    let origin_pane = std::env::var("BOARD_ORIGIN_PANE").ok();
    let origin_tab = std::env::var("BOARD_ORIGIN_TAB").ok();
    {
        let d = lock(&data);
        let origin = d.agents.iter().find(|a| Some(&a.pane_id) == origin_pane.as_ref()).or_else(|| d.agents.iter().find(|a| a.tab_id.is_some() && a.tab_id == origin_tab));
        if let Some(origin) = origin {
            ui.sel_key = Some(format!("{}\0\0", origin.pane_id));
            ui.expanded = Some(origin.pane_id.clone());
        }
    }

    let (refresh, requests) = mpsc::channel::<Refresh>();
    {
        let (data, herdr, events) = (data.clone(), herdr.clone(), events.clone());
        thread::spawn(move || loop {
            refresh_all(&data, &herdr, false, &events);
            let _ = events.send(Event::Redraw);
            match requests.recv_timeout(TTL_HERDR) {
                Ok(Refresh::Everything) => {
                    let mut d = lock(&data);
                    d.ports_at = None;
                    d.git.clear();
                    d.pr.clear();
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
        });
    }

    let mut current: Vec<Entry> = Vec::new();
    for event in inbox {
        let key = match event {
            Event::Quit => quit(saved),
            Event::Resize | Event::Redraw => {
                current = screen.render(&lock(&data), &mut ui);
                continue;
            }
            Event::Key(key) => key,
        };
        let k = key.as_str();
        if k == "\x03" {
            quit(saved);
        }
        let reset_selection = |ui: &mut Ui| {
            ui.selected = 0;
            ui.sel_key = None;
        };
        if k == "\x1b" && (ui.searching || !ui.query.is_empty()) {
            // Esc clears the search first and closes the popup only when there is none.
            ui.query.clear();
            ui.searching = false;
            reset_selection(&mut ui);
        } else if ui.searching && !k.starts_with('\x1b') && k != "\r" && k != "\n" {
            // While typing a query, letters go into it; arrows and Enter still move and go.
            match k {
                "\x7f" | "\x08" => drop(ui.query.pop()),
                "\x15" => ui.query.clear(),
                _ => ui.query.extend(k.chars().filter(|c| !c.is_ascii_control())),
            }
            reset_selection(&mut ui);
        } else if k == "/" {
            ui.searching = true;
        } else {
            let enter = k == "\r" || k == "\n";
            let target = current.get(ui.selected).cloned();
            match k {
                "q" | "\x1b" => quit(saved),
                "j" | "\x1b[B" | "k" | "\x1b[A" => {
                    let last = current.len().saturating_sub(1);
                    ui.selected = if k == "j" || k == "\x1b[B" { (ui.selected + 1).min(last) } else { ui.selected.saturating_sub(1) };
                    ui.sel_key = None;
                }
                "i" => ui.show_idle = !ui.show_idle,
                " " => {
                    if let Some(target) = target {
                        // Only one session is expanded at a time. Rows shift when toggling, so keep the selection on that session's row.
                        let id = target.pane_id;
                        ui.expanded = if ui.expanded.as_ref() == Some(&id) { None } else { Some(id.clone()) };
                        let (_, selectable) = screen.build(&lock(&data), &ui);
                        ui.selected = selectable.iter().position(|e| e.pane_id == id && e.item.is_none()).unwrap_or(0);
                        ui.sel_key = None;
                    }
                }
                "r" => drop(refresh.send(Refresh::Everything)),
                "x" => {
                    if let Some(target) = target {
                        toggle(&target);
                    }
                }
                "d" => ui.show_done = !ui.show_done,
                _ if enter => {
                    if let Some(target) = target {
                        ui.flash = activate(&herdr, &target);
                        // Close the popup after moving. Keep it open on failure so the reason stays readable.
                        if ui.flash.is_none() {
                            quit(saved);
                        }
                    }
                }
                _ => {}
            }
            if !enter {
                ui.flash = None;
            }
        }
        current = screen.render(&lock(&data), &mut ui);
    }
}
