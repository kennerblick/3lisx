use std::{fs::File, path::Path, process::ExitCode};

use elisx_import::nginx;

use crate::check::examine;

/// Prints a configuration for 3lisx and, separately, what is missing or different in it.
pub fn from_nginx(path: &str) -> ExitCode {
    if let Err(e) = File::open(path) {
        eprintln!("error: cannot read {path}: {e}");
        return ExitCode::from(2);
    }
    let import = match nginx::import(Path::new(path)) {
        Ok(import) => import,
        Err(message) => {
            eprintln!("error: {message}");
            return ExitCode::FAILURE;
        }
    };
    print!("{}", import.text);
    for note in &import.notes {
        eprintln!("{note}");
    }
    let (config, problems) = examine(&import.text, false);
    for problem in problems {
        eprintln!("{problem}");
    }
    eprintln!(
        "\n{} sites can be used, {} are commented out and need your decision.",
        import.active_sites, import.inactive_sites
    );
    eprintln!("Nothing was changed. Read the notes, then use 3lisx check.");
    match config {
        Some(_) => ExitCode::SUCCESS,
        None => ExitCode::FAILURE,
    }
}
