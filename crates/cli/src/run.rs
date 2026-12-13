use std::process::ExitCode;

use elisx_certs::Certificates;
use elisx_config::Config;
use elisx_proxy::{Limits, Server, event};
use tokio::runtime::Runtime;

use crate::{
    check::load,
    history::History,
    signals::{Signal, Signals},
};

pub fn run(path: &str) -> ExitCode {
    let (config, text) = match load(path, true) {
        Ok(loaded) => loaded,
        Err(code) => return code,
    };
    match serve(path, config, &text) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::FAILURE
        }
    }
}

fn serve(path: &str, config: Config, text: &str) -> Result<(), String> {
    let runtime = Runtime::new().map_err(|e| e.to_string())?;
    runtime.block_on(async {
        let mut signals = Signals::new().map_err(|e| e.to_string())?;
        let mut service = Service::start(config)?;
        record(text);
        loop {
            tokio::select! {
                signal = signals.next() => match signal {
                    Signal::Reload => service.reload(path),
                    Signal::Stop => break,
                },
                () = service.certificates.changed() => service.use_new_certificates(),
            }
        }
        service.server.stop().await;
        event("stopped", "all connections closed");
        Ok(())
    })
}

/// The server, the configuration in force and the care for its certificates.
struct Service {
    config: Config,
    server: Server,
    certificates: Certificates,
}

impl Service {
    fn start(config: Config) -> Result<Self, String> {
        Certificates::prepare(&config)?;
        let server = Server::start(&config, Limits::default())?;
        let mut certificates = Certificates::default();
        certificates.manage(&config, server.challenges());
        log_addresses(&server);
        Ok(Self {
            config,
            server,
            certificates,
        })
    }

    fn reload(&mut self, path: &str) {
        match self.activate_file(path) {
            Ok(()) => {
                event("reloaded", path);
                log_addresses(&self.server);
            }
            Err(message) => event("reload failed, nothing changed", message),
        }
    }

    fn activate_file(&mut self, path: &str) -> Result<(), String> {
        let (config, text) =
            load(path, true).map_err(|_| format!("{path} has errors, see standard error"))?;
        Certificates::prepare(&config)?;
        self.server.activate(&config)?;
        self.certificates.manage(&config, self.server.challenges());
        self.config = config;
        record(&text);
        Ok(())
    }

    /// Keeps the configuration in force, even if its file has changed since: only a
    /// person decides when changes are activated.
    fn use_new_certificates(&mut self) {
        match self.server.activate(&self.config) {
            Ok(()) => event("certificates activated", "existing connections continue"),
            Err(message) => {
                event("certificates not activated, trying again", message);
                self.certificates.remind();
            }
        }
    }
}

/// Not a reason to stop: the configuration is in force and works.
fn record(text: &str) {
    if let Err(message) = History::open().record(text) {
        event("configuration not kept", message);
    }
}

fn log_addresses(server: &Server) {
    for address in server.addresses().unwrap_or_default() {
        event("listening", address);
    }
}
