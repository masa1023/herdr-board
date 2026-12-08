mod board;
mod cli;
mod exec;
mod notes;
mod open;

fn main() {
    // Rust ignores SIGPIPE by default, which turns `herdr-board show | head` into a panic.
    unsafe { libc::signal(libc::SIGPIPE, libc::SIG_DFL) };
    let args: Vec<String> = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
    match args.first().map(String::as_str) {
        Some("board") => board::main(&args[1..]),
        Some("open") => open::main(),
        _ => cli::main(args),
    }
}
