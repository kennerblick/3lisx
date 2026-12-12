mod check;
mod run;
mod signals;

use std::{env, process::ExitCode};

const USAGE: &str = "\
Usage:
  3lisx run <config.toml>                  check a configuration and serve it
  3lisx check [--no-files] <config.toml>   validate a configuration, change nothing
  3lisx --version

Exit status: 0 success, 1 invalid configuration or failed start, 2 usage or I/O error";

fn main() -> ExitCode {
    let args: Vec<String> = env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        ["run", path] if !path.starts_with('-') => run::run(path),
        ["check", "--no-files", path] => check::check(path, false),
        ["check", path] if !path.starts_with('-') => check::check(path, true),
        ["--version"] => {
            println!("3lisx {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        ["--help" | "-h"] => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}
