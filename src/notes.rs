// Reads and writes the per-session notes (goals, tasks, waiting work, questions).
// Shared by the board and the herdr-board command. See `herdr-board raw` for the format.
// The format and its parsing rules come from the original Node implementation; herdr-hq reads the same files.
use std::collections::HashSet;
use std::fs;
use std::io::{self, Write};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Task,
    Waiting,
    Question,
}

const SECTIONS: [(Kind, &str); 3] = [(Kind::Task, "Tasks"), (Kind::Waiting, "Waiting"), (Kind::Question, "Questions")];

#[derive(Clone, Debug)]
pub struct Item {
    pub done: bool,
    pub text: String,
    pub notes: Vec<String>,
}

impl Item {
    pub fn new(text: &str) -> Item {
        Item { done: false, text: text.to_string(), notes: Vec::new() }
    }
}

#[derive(Clone, Debug)]
pub struct Goal {
    pub state: String,
    pub name: String,
    pub notes: Vec<String>,
    pub tasks: Vec<Item>,
    pub waiting: Vec<Item>,
    pub questions: Vec<Item>,
}

impl Goal {
    pub fn new(state: &str, name: &str) -> Goal {
        Goal { state: state.to_string(), name: name.to_string(), notes: Vec::new(), tasks: Vec::new(), waiting: Vec::new(), questions: Vec::new() }
    }

    pub fn list(&self, kind: Kind) -> &Vec<Item> {
        match kind {
            Kind::Task => &self.tasks,
            Kind::Waiting => &self.waiting,
            Kind::Question => &self.questions,
        }
    }

    pub fn list_mut(&mut self, kind: Kind) -> &mut Vec<Item> {
        match kind {
            Kind::Task => &mut self.tasks,
            Kind::Waiting => &mut self.waiting,
            Kind::Question => &mut self.questions,
        }
    }
}

/// What JavaScript treats as white space (`\s`, `trim`). The notes were first written and read by JavaScript.
pub fn is_space(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}' | '\u{feff}')
}

pub fn trim(s: &str) -> &str {
    s.trim_matches(is_space)
}

/// The part of a line a JavaScript `.` can match: it stops at a carriage return or another line terminator.
fn until_line_end(s: &str) -> &str {
    s.find(['\r', '\u{2028}', '\u{2029}']).map_or(s, |at| &s[..at])
}

pub fn home() -> String {
    std::env::var("HOME").unwrap_or_default()
}

/// Joins path segments and resolves `.` and `..` the way Node's path.join does.
pub fn join(parts: &[&str]) -> String {
    let joined = parts.iter().filter(|p| !p.is_empty()).copied().collect::<Vec<_>>().join("/");
    if joined.is_empty() {
        return ".".to_string();
    }
    let absolute = joined.starts_with('/');
    let mut segments: Vec<&str> = Vec::new();
    for segment in joined.split('/') {
        match segment {
            "" | "." => {}
            ".." => match segments.last() {
                Some(last) if *last != ".." => {
                    segments.pop();
                }
                _ if !absolute => segments.push(".."),
                _ => {}
            },
            other => segments.push(other),
        }
    }
    let mut path = segments.join("/");
    if path.is_empty() && !absolute {
        path.push('.');
    }
    if !path.is_empty() && joined.ends_with('/') {
        path.push('/');
    }
    if absolute {
        path.insert(0, '/');
    }
    path
}

pub fn dir() -> String {
    match std::env::var_os("HERDR_BOARD_DIR") {
        Some(dir) => dir.to_string_lossy().into_owned(),
        None => join(&[&home(), ".local/state/herdr-board"]),
    }
}

pub fn path_for(id: &str) -> String {
    join(&[&dir(), &format!("{id}.md")])
}

pub fn done_path_for(id: &str) -> String {
    join(&[&dir(), &format!("{id}.done.md")])
}

pub fn parse(text: &str) -> Vec<Goal> {
    enum Section {
        None,
        Known(Kind),
        // Items of an unknown section (such as the removed Next) are dropped, not read as goal notes.
        Unknown,
    }
    enum Current {
        None,
        Dropped,
        At(Kind, usize),
    }
    let mut goals: Vec<Goal> = Vec::new();
    let mut section = Section::None;
    let mut item = Current::None;
    for line in text.split('\n') {
        if let Some(rest) = line.strip_prefix("# ") {
            let body = until_line_end(rest);
            if !body.is_empty() {
                let with_state = ["active", "on hold", "done", "dropped"].iter().find_map(|state| {
                    let name = body.strip_prefix(state)?.strip_prefix(": ")?;
                    (!name.is_empty()).then_some((*state, name))
                });
                let (state, name) = with_state.unwrap_or(("active", body));
                goals.push(Goal::new(state, trim(name)));
                section = Section::None;
                item = Current::None;
            }
            continue;
        }
        let Some(goal) = goals.last_mut() else { continue };
        if let Some(rest) = line.strip_prefix("## ").map(until_line_end).filter(|rest| !rest.is_empty()) {
            // Blocked is the old name of Waiting.
            let title = if trim(rest) == "Blocked" { "Waiting" } else { trim(rest) };
            section = SECTIONS.iter().find(|(_, t)| *t == title).map_or(Section::Unknown, |(kind, _)| Section::Known(*kind));
            item = Current::None;
        } else if let Some(rest) = line.strip_prefix("- ") {
            let checkbox = [("[ ] ", false), ("[x] ", true), ("[X] ", true)].iter().find_map(|(mark, done)| Some((rest.strip_prefix(mark)?, *done)));
            let (text, done) = checkbox.unwrap_or((rest, false));
            let text = until_line_end(text);
            match section {
                Section::None => goal.notes.push(text.to_string()),
                Section::Unknown => item = Current::Dropped,
                Section::Known(kind) => {
                    let list = goal.list_mut(kind);
                    list.push(Item { done, text: text.to_string(), notes: Vec::new() });
                    item = Current::At(kind, list.len() - 1);
                }
            }
        } else if let Some(note) = line.trim_start_matches(is_space).strip_prefix("- ").filter(|_| line.starts_with(is_space)) {
            if let Current::At(kind, at) = item {
                goal.list_mut(kind)[at].notes.push(until_line_end(note).to_string());
            }
        }
    }
    goals
}

pub fn serialize(goals: &[Goal]) -> String {
    let mut out = String::new();
    for goal in goals {
        out.push_str(&format!("# {}: {}\n", goal.state, goal.name));
        for note in &goal.notes {
            out.push_str(&format!("- {note}\n"));
        }
        for (kind, title) in SECTIONS {
            let items = goal.list(kind);
            if items.is_empty() {
                continue;
            }
            out.push_str(&format!("## {title}\n"));
            for item in items {
                out.push_str(&format!("- [{}] {}\n", if item.done { "x" } else { " " }, item.text));
                for note in &item.notes {
                    out.push_str(&format!("  - {note}\n"));
                }
            }
        }
        out.push('\n');
    }
    // Lines are joined with newlines, so there is none after the last (empty) one.
    out.pop();
    out
}

fn read(path: &str) -> Vec<Goal> {
    fs::read(path).map(|bytes| parse(&String::from_utf8_lossy(&bytes))).unwrap_or_default()
}

pub fn load(id: &str) -> Vec<Goal> {
    read(&path_for(id))
}

pub fn load_done(id: &str) -> Vec<Goal> {
    read(&done_path_for(id))
}

pub fn save(id: &str, goals: &[Goal]) -> io::Result<()> {
    fs::create_dir_all(dir())?;
    let path = path_for(id);
    let tmp = format!("{path}.tmp");
    fs::write(&tmp, serialize(goals))?;
    fs::rename(&tmp, &path)
}

/// Finished goals move to a separate file; the main file keeps only active and on-hold goals.
pub fn archive(id: &str, goals: &mut Vec<Goal>, index: usize, state: &str, result: &str) -> io::Result<()> {
    let mut goal = goals.remove(index);
    goal.state = state.to_string();
    goal.notes.push(format!("{} {result}", &timestamp()[..10]));
    fs::create_dir_all(dir())?;
    let mut file = fs::OpenOptions::new().create(true).append(true).open(done_path_for(id))?;
    file.write_all(format!("{}\n", serialize(&[goal])).as_bytes())?;
    save(id, goals)
}

/// Nobody reads the notes of a session that is gone, so delete them once they have been untouched for a while.
/// Not immediately: a resumed session keeps writing under the same ID.
pub fn prune(live: &HashSet<String>) {
    let Some(limit) = SystemTime::now().checked_sub(Duration::from_secs(30 * 86_400)) else { return };
    let Ok(entries) = fs::read_dir(dir()) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(id) = name.strip_suffix(".md").map(|id| id.strip_suffix(".done").unwrap_or(id)) else { continue };
        if live.contains(id) {
            continue;
        }
        let modified = fs::metadata(entry.path()).and_then(|m| m.modified());
        if modified.is_ok_and(|at| at < limit) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// The current UTC time as 2026-01-02T03:04:05.678Z.
pub fn timestamp() -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    let secs = now.as_secs();
    let (days, rest) = (secs / 86_400, secs % 86_400);
    // Days since 1970-01-01 to a calendar date (Howard Hinnant's civil_from_days).
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z", rest / 3_600, rest % 3_600 / 60, rest % 60, now.subsec_millis())
}
