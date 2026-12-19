use std::process::ExitCode;

use elisx_proxy::{event, flush};
use elisx_tls::Checked;
use tokio::runtime::Runtime;

use crate::{
    check::load,
    control::Control,
    service::Service,
    signals::{Signal, Signals},
};

pub fn run(path: &str) -> ExitCode {
    let (checked, text) = match load(path, true) {
        Ok(loaded) => loaded,
        Err(code) => return code,
    };
    match serve(path, checked, &text) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::FAILURE
        }
    }
}

fn serve(path: &str, checked: Checked, text: &str) -> Result<(), String> {
    let runtime = Runtime::new().map_err(|e| e.to_string())?;
    runtime.block_on(async {
        let mut signals = Signals::new().map_err(|e| e.to_string())?;
        // Before the server, so that it can be asked as soon as it listens.
        let mut control = Control::open();
        let mut service = Service::start(path, checked, text)?;
        loop {
            tokio::select! {
                signal = signals.next() => match signal {
                    // The result is in the log.
                    Signal::Reload => drop(service.reload()),
                    Signal::ReopenLogs => service.reopen_logs(),
                    Signal::Stop => break,
                },
                question = control.next() => question.answer(&mut service),
                () = service.certificates.changed() => service.use_new_certificates(),
            }
        }
        drop(control);
        service.stop().await;
        event("stopped", "all connections closed");
        flush();
        Ok(())
    })
}
