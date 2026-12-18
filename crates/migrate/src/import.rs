use std::{fs::File, path::Path, process::ExitCode};

use elisx_import::{Import, apache, caddy, haproxy, nginx, traefik};
use elisx_tls::examine;

/// `None` for an unknown program, or for several files of one that has a single main file.
pub fn run(program: &str, paths: &[&str]) -> Option<ExitCode> {
    match (program, paths) {
        ("apache", [_]) => Some(translate(paths, |paths| apache::import(paths[0]))),
        ("caddy", [_]) => Some(translate(paths, |paths| caddy::import(paths[0]))),
        ("nginx", [_]) => Some(translate(paths, |paths| nginx::import(paths[0]))),
        ("haproxy", _) => Some(translate(paths, haproxy::import)),
        ("traefik", _) => Some(translate(paths, traefik::import)),
        _ => None,
    }
}

/// Prints a configuration for 3lisx and, separately, what is missing or different in it.
fn translate(paths: &[&str], import: fn(&[&Path]) -> Result<Import, String>) -> ExitCode {
    for path in paths {
        if let Err(e) = File::open(path) {
            eprintln!("error: cannot read {path}: {e}");
            return ExitCode::from(2);
        }
    }
    let paths: Vec<&Path> = paths.iter().map(Path::new).collect();
    let import = match import(&paths) {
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
    let mut is_usable = false;
    if import.active_sites > 0 {
        let (config, problems) = examine(&import.text, false);
        for problem in problems {
            eprintln!("{problem}");
        }
        is_usable = config.is_some();
    }
    eprintln!(
        "\n{} sites can be used, {} are commented out and need your decision.",
        import.active_sites, import.inactive_sites
    );
    eprintln!("Nothing was changed. Read the notes, then use 3lisx check.");
    match is_usable {
        true => ExitCode::SUCCESS,
        false => ExitCode::FAILURE,
    }
}
