// Opens the board popup and passes the pane that was focused, so the board can select that session first.
use crate::exec::{exec, herdr_bin};
use serde_json::Value;
use std::time::Duration;

fn call(herdr: &str, args: &[&str]) -> Value {
    let out = exec(herdr, args, None, Duration::from_secs(60));
    let result = serde_json::from_str::<Value>(&out.stdout).ok().filter(|_| out.ok).map(|v| v["result"].clone());
    result.unwrap_or_else(|| {
        let reason = out.spawn_error.unwrap_or(out.stderr);
        eprintln!("herdr-board: herdr {} failed: {}", args.join(" "), reason.trim());
        std::process::exit(1);
    })
}

pub fn main() {
    let herdr = herdr_bin();
    let panes = call(&herdr, &["pane", "list"]);
    let focused = panes["panes"].as_array().and_then(|panes| panes.iter().find(|p| p["focused"] == true));
    let mut args = vec!["plugin", "pane", "open", "--plugin", "masa.board", "--entrypoint", "popup"];
    let (pane, tab);
    if let Some(p) = focused {
        pane = format!("BOARD_ORIGIN_PANE={}", p["pane_id"].as_str().unwrap_or(""));
        tab = format!("BOARD_ORIGIN_TAB={}", p["tab_id"].as_str().unwrap_or(""));
        args.extend(["--env", &pane, "--env", &tab]);
    }
    call(&herdr, &args);
}
