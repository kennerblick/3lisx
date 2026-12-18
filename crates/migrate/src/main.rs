//! Everything for a move from another web server (ADR-0035). It is a program of its own, so
//! that the server contains no code to read foreign configurations.

mod assistant;
mod import;
mod survey;

use std::{env, process::ExitCode};

const USAGE: &str = "\
Usage:
  3lisx-migrate                                   find web servers here and take over one
  3lisx-migrate import nginx <nginx.conf>         translate a configuration and print it
  3lisx-migrate import traefik <file> ...         the same for files of Traefik and Compose
  3lisx-migrate import caddy <Caddyfile>          the same for a configuration of Caddy
  3lisx-migrate import apache <httpd.conf>        the same for a configuration of Apache
  3lisx-migrate import haproxy <haproxy.cfg> ...  the same for files of HAProxy
  3lisx-migrate survey [--json] <url>             look at a running website, would 3lisx serve it?
  3lisx-migrate --version

Exit status: 0 success, 1 nothing usable or something in the way, 2 usage or I/O error";

fn main() -> ExitCode {
    let args: Vec<String> = env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        [] => assistant::run(),
        ["import", program, ref paths @ ..]
            if !paths.is_empty() && !paths.iter().any(|path| path.starts_with('-')) =>
        {
            import::run(program, paths).unwrap_or_else(usage)
        }
        ["survey", url] if !url.starts_with('-') => survey::run(url, false),
        ["survey", "--json", url] => survey::run(url, true),
        ["--version"] => {
            println!("3lisx-migrate {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        ["--help" | "-h"] => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        _ => usage(),
    }
}

fn usage() -> ExitCode {
    eprintln!("{USAGE}");
    ExitCode::from(2)
}
