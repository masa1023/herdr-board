// Runs external commands (herdr, git, gh, lsof, docker) with a timeout.
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

pub struct Output {
    pub ok: bool,
    pub stdout: String,
    pub stderr: String,
    pub spawn_error: Option<String>,
}

pub fn exec(cmd: &str, args: &[&str], cwd: Option<&str>, timeout: Duration) -> Output {
    let mut command = Command::new(cmd);
    command.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    if let Some(dir) = cwd {
        command.current_dir(dir);
    }
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(e) => return Output { ok: false, stdout: String::new(), stderr: String::new(), spawn_error: Some(format!("spawn {cmd}: {e}")) },
    };
    let drain = |pipe: Option<Box<dyn Read + Send>>| {
        thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_end(&mut buf);
            }
            String::from_utf8_lossy(&buf).into_owned()
        })
    };
    let stdout = drain(child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let stderr = drain(child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let deadline = Instant::now() + timeout;
    let mut pause = Duration::from_millis(1);
    let ok = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Ok(None) if Instant::now() < deadline => {
                thread::sleep(pause);
                pause = (pause * 2).min(Duration::from_millis(20));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break false;
            }
        }
    };
    Output { ok, stdout: stdout.join().unwrap_or_default(), stderr: stderr.join().unwrap_or_default(), spawn_error: None }
}

/// Standard output of a command, or None when it fails or times out.
pub fn run(cmd: &str, args: &[&str], cwd: Option<&str>, timeout: Duration) -> Option<String> {
    let out = exec(cmd, args, cwd, timeout);
    out.ok.then_some(out.stdout)
}

/// After herdr is reinstalled elsewhere, a running server keeps handing out a HERDR_BIN_PATH that no longer exists.
pub fn herdr_bin() -> String {
    match std::env::var("HERDR_BIN_PATH") {
        Ok(path) if Path::new(&path).exists() => path,
        _ => "herdr".to_string(),
    }
}
