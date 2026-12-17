use std::{path::Path, process::ExitCode};

use elisx_admin::roll_back;
use elisx_control::ask;
use hyper::{Method, Request, Response, StatusCode};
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

/// Empties the cache of all sites.
pub fn clear_cache() -> ExitCode {
    request(Method::POST, "/cache/clear", |_| println!("cache is empty"))
}

/// Prints the active configuration.
pub fn config() -> ExitCode {
    match exchange(Method::GET, "/config") {
        Ok(response) => {
            print!("{}", response.body());
            ExitCode::SUCCESS
        }
        Err(message) => unreachable_server(&message),
    }
}

/// Activates an earlier version and writes it to the configuration file.
pub fn rollback(file: &str, version: &str, comment: &str) -> ExitCode {
    let work = roll_back(Path::new(file), version, comment);
    let result = match Runtime::new() {
        Ok(runtime) => runtime.block_on(work),
        Err(e) => return unreachable_server(&e.to_string()),
    };
    match result {
        Ok(response) => {
            let answer = serde_json::from_str(response.body()).unwrap_or_default();
            show_problems(&answer);
            println!("configuration {} is active", short(&answer));
            ExitCode::SUCCESS
        }
        Err(problem) if problem.status == StatusCode::SERVICE_UNAVAILABLE => {
            unreachable_server(&problem.detail)
        }
        Err(problem) => {
            show_problems(&serde_json::json!({ "problems": problem.problems }));
            eprintln!("error: {}", problem.detail);
            ExitCode::FAILURE
        }
    }
}

fn request(method: Method, path: &str, show: impl FnOnce(Value)) -> ExitCode {
    let response = match exchange(method, path) {
        Ok(response) => response,
        Err(message) => return unreachable_server(&message),
    };
    let status = response.status();
    let answer: Value = match serde_json::from_str(response.body()) {
        Ok(answer) => answer,
        Err(e) => return unreachable_server(&e.to_string()),
    };
    show_problems(&answer);
    if status != StatusCode::OK {
        eprintln!("error: {}", text(&answer["error"]));
        return ExitCode::FAILURE;
    }
    show(answer);
    ExitCode::SUCCESS
}

fn unreachable_server(message: &str) -> ExitCode {
    eprintln!("error: {message}");
    ExitCode::from(2)
}

fn show_problems(answer: &Value) {
    for problem in answer["problems"].as_array().into_iter().flatten() {
        let part = |name: &str| text(&problem[name]);
        eprintln!("{}: {}: {}", part("severity"), part("at"), part("message"));
    }
}

fn exchange(method: Method, path: &str) -> Result<Response<String>, String> {
    let request = Request::builder().method(method).uri(path);
    let request = request.body(String::new()).map_err(|e| e.to_string())?;
    let runtime = Runtime::new().map_err(|e| e.to_string())?;
    runtime.block_on(ask(request))
}

fn short(answer: &Value) -> String {
    text(&answer["configuration"]).chars().take(SHORT).collect()
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}
