use std::process::ExitCode;

use elisx_config::Config;
use elisx_proxy::{Limits, Server, event};
use tokio::runtime::Runtime;

use crate::check::load;

pub fn run(path: &str) -> ExitCode {
    let config = match load(path, true) {
        Ok(config) => config,
        Err(code) => return code,
    };
    match serve(&config) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::FAILURE
        }
    }
}

fn serve(config: &Config) -> Result<(), String> {
    let runtime = Runtime::new().map_err(|e| e.to_string())?;
    runtime.block_on(async {
        let shutdown = stop_signal().map_err(|e| e.to_string())?;
        let server = Server::bind(config, Limits::default())?;
        for address in server.addresses().map_err(|e| e.to_string())? {
            event("listening", address);
        }
        server.run(shutdown).await;
        event("stopped", "all connections closed");
        Ok(())
    })
}

#[cfg(unix)]
fn stop_signal() -> std::io::Result<impl Future<Output = ()>> {
    use tokio::signal::unix::{SignalKind, signal};
    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    Ok(async move {
        tokio::select! {
            _ = terminate.recv() => {}
            _ = interrupt.recv() => {}
        }
    })
}

#[cfg(not(unix))]
fn stop_signal() -> std::io::Result<impl Future<Output = ()>> {
    Ok(async {
        let _ = tokio::signal::ctrl_c().await;
    })
}
