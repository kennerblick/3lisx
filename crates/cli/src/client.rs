use std::process::ExitCode;

use elisx_control::ask;
use hyper::{Method, Request, StatusCode};
use serde_json::Value;
use tokio::runtime::Runtime;

use crate::history::SHORT;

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
    let (status, answer) = match exchange(method, path) {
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

fn exchange(method: Method, path: &str) -> Result<(StatusCode, Value), String> {
    let request = Request::builder().method(method).uri(path);
    let request = request.body(String::new()).map_err(|e| e.to_string())?;
    let runtime = Runtime::new().map_err(|e| e.to_string())?;
    let response = runtime.block_on(ask(request))?;
    let answer = serde_json::from_str(response.body()).map_err(|e| e.to_string())?;
    Ok((response.status(), answer))
}

fn short(answer: &Value) -> String {
    text(&answer["configuration"]).chars().take(SHORT).collect()
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}
