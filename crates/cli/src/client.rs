use std::process::ExitCode;

use hyper::{Method, StatusCode};
use serde_json::Value;
use tokio::runtime::Runtime;

use crate::{control::ask, history::SHORT};

/// Shows the state of the running process.
pub fn status() -> ExitCode {
    request(Method::GET, "/status", |status| {
        let (version, started) = (text(&status["version"]), text(&status["started"]));
        println!("3lisx {version}, running since {started}");
        println!("configuration {}", short(&status));
    })
}

/// Activates the changed configuration file in the running process.
pub fn reload() -> ExitCode {
    request(Method::POST, "/reload", |result| {
        println!("configuration {} is active", short(&result));
    })
}

fn request(method: Method, path: &str, show: impl FnOnce(Value)) -> ExitCode {
    let answer = Runtime::new()
        .map_err(|e| e.to_string())
        .and_then(|runtime| runtime.block_on(ask(method, path)));
    let (status, answer) = match answer {
        Ok(answer) => answer,
        Err(message) => {
            eprintln!("error: {message}");
            return ExitCode::from(2);
        }
    };
    for problem in answer["problems"].as_array().into_iter().flatten() {
        let part = |name: &str| text(&problem[name]);
        eprintln!("{}: {}: {}", part("severity"), part("at"), part("message"));
    }
    if status != StatusCode::OK {
        eprintln!("error: {}", text(&answer["error"]));
        return ExitCode::FAILURE;
    }
    show(answer);
    ExitCode::SUCCESS
}

fn short(answer: &Value) -> String {
    text(&answer["configuration"]).chars().take(SHORT).collect()
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}
