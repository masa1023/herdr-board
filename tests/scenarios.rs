// Runs the scenario scripts against the built binary and compares what they print with the transcripts in tests/expected,
// which were recorded from the original Node implementation (open.txt from this one, after checking that both run the same
// herdr commands). To accept an intended change, record the transcript again:
//   sh tests/cli-scenario.sh "$PWD/target/debug/herdr-board" > tests/expected/cli.txt
//   sh tests/open-scenario.sh "$PWD/target/debug/herdr-board" > tests/expected/open.txt
//   sh tests/board-scenario.sh "$PWD/target/debug/herdr-board" board > tests/expected/board.txt
use std::path::Path;
use std::process::Command;

fn check(script: &str, args: &[&str], name: &str) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let out = Command::new("sh").arg(root.join("tests").join(script)).arg(env!("CARGO_BIN_EXE_herdr-board")).args(args).output().expect("run the scenario");
    let actual = String::from_utf8_lossy(&out.stdout);
    let expected_path = root.join("tests/expected").join(name);
    let expected = std::fs::read_to_string(&expected_path).expect("read the expected transcript");
    if actual != expected {
        let actual_path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        std::fs::write(&actual_path, actual.as_bytes()).expect("write the actual transcript");
        let first = actual.lines().zip(expected.lines()).position(|(a, e)| a != e).unwrap_or_else(|| actual.lines().count().min(expected.lines().count()));
        panic!(
            "{script} differs from the recorded transcript at line {}\n  expected: {}\n  actual:   {}\ncompare: diff {} {}\n{}",
            first + 1,
            expected.lines().nth(first).unwrap_or("(end)"),
            actual.lines().nth(first).unwrap_or("(end)"),
            expected_path.display(),
            actual_path.display(),
            String::from_utf8_lossy(&out.stderr),
        );
    }
}

#[test]
fn command_matches_the_recorded_transcript() {
    check("cli-scenario.sh", &[], "cli.txt");
}

#[test]
fn open_matches_the_recorded_transcript() {
    check("open-scenario.sh", &[], "open.txt");
}

// The board needs a terminal, which the scenario gets from the BSD script(1).
#[test]
#[cfg(target_os = "macos")]
fn board_matches_the_recorded_transcript() {
    check("board-scenario.sh", &["board"], "board.txt");
}
