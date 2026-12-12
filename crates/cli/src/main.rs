use std::{env, fs, process::ExitCode, time::SystemTime};

use elisx_config::{Severity, check_files, parse, validate};
use elisx_tls::{check_certificates, system_roots};

const USAGE: &str = "\
Usage:
  3lisx check [--no-files] <config.toml>   validate a configuration, change nothing
  3lisx --version

Exit status: 0 valid, 1 invalid, 2 usage or I/O error";

fn main() -> ExitCode {
    let args: Vec<String> = env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        ["check", "--no-files", path] => check(path, false),
        ["check", path] if !path.starts_with('-') => check(path, true),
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

fn check(path: &str, files: bool) -> ExitCode {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) => {
            eprintln!("error: cannot read {path}: {e}");
            return ExitCode::from(2);
        }
    };
    let config = match parse(&text) {
        Ok(config) => config,
        Err(e) => {
            eprintln!("error: {path}: {e}");
            return ExitCode::FAILURE;
        }
    };
    let mut problems = validate(&config);
    if files {
        problems.extend(check_files(&config));
        problems.extend(check_certificates(
            &config,
            &system_roots(),
            SystemTime::now(),
        ));
    }
    for problem in &problems {
        eprintln!("{problem}");
    }
    if problems.iter().any(|p| p.severity == Severity::Error) {
        eprintln!("{path}: invalid");
        return ExitCode::FAILURE;
    }
    println!("{path}: valid");
    // "valid" must never claim more than was looked at.
    println!("not checked: upstream reachability, free ports");
    if !files {
        println!("not checked: files and certificates (--no-files)");
    }
    ExitCode::SUCCESS
}
