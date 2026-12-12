use std::process::ExitCode;

use elisx_config::Config;
use elisx_proxy::{Limits, Server, event};
use tokio::runtime::Runtime;

use crate::{
    check::load,
    signals::{Signal, Signals},
};

pub fn run(path: &str) -> ExitCode {
    let config = match load(path, true) {
        Ok(config) => config,
        Err(code) => return code,
    };
    match serve(path, &config) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::FAILURE
        }
    }
}

fn serve(path: &str, config: &Config) -> Result<(), String> {
    let runtime = Runtime::new().map_err(|e| e.to_string())?;
    runtime.block_on(async {
        let mut signals = Signals::new().map_err(|e| e.to_string())?;
        let mut server = Server::start(config, Limits::default())?;
        log_addresses(&server);
        while signals.next().await == Signal::Reload {
            match reload(path, &mut server) {
                Ok(()) => {
                    event("reloaded", path);
                    log_addresses(&server);
                }
                Err(message) => event("reload failed, nothing changed", message),
            }
        }
        server.stop().await;
        event("stopped", "all connections closed");
        Ok(())
    })
}

fn reload(path: &str, server: &mut Server) -> Result<(), String> {
    let config = load(path, true).map_err(|_| format!("{path} has errors, see standard error"))?;
    server.activate(&config)
}

fn log_addresses(server: &Server) {
    for address in server.addresses().unwrap_or_default() {
        event("listening", address);
    }
}
