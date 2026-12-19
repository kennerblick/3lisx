mod admin;
mod check;
mod client;
mod control;
mod history;
mod run;
mod service;
mod signals;

use std::{env, process::ExitCode};

const USAGE: &str = "\
Usage:
  3lisx run <config.toml>                  check a configuration and serve it
  3lisx check [--no-files] <config.toml>   validate a configuration, change nothing
  3lisx status                             show the state of the running 3lisx
  3lisx reload                             activate its changed configuration file
  3lisx config                             print the active configuration
  3lisx cache clear                        empty the cache of all sites
  3lisx history                            list when which configuration became active
  3lisx history <version>                  print one of these configurations
  3lisx rollback <config.toml> <version> [<comment>]
                                           activate one of them and write it to the file
  3lisx admin <config.toml>                serve the management API
  3lisx user create <name> <role>          create a user and print the first password
  3lisx user list                          list names and roles of the users
  3lisx user reset-password <name>         print a new password, end all sessions
  3lisx user remove-second-factor <name>   let the password be enough again
  3lisx user delete <name>                 end the access of a user
  3lisx token create <name> <role> [<days>]
                                           create a token for this API and print it,
                                           valid for 90 days without another number
  3lisx token list                         list names, roles, expiry and last use
  3lisx token delete <name>                end the access of a token
  3lisx --version

Roles: read-only, operator, administrator

Exit status: 0 success, 1 invalid configuration or failed start, 2 usage or I/O error";

fn main() -> ExitCode {
    let args: Vec<String> = env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        ["run", path] if !path.starts_with('-') => run::run(path),
        ["check", "--no-files", path] => check::check(path, false),
        ["check", path] if !path.starts_with('-') => check::check(path, true),
        ["status"] => client::status(),
        ["reload"] => client::reload(),
        ["config"] => client::config(),
        ["cache", "clear"] => client::clear_cache(),
        ["history"] => history::show(None),
        ["history", version] if !version.starts_with('-') => history::show(Some(version)),
        ["rollback", path, version] if !path.starts_with('-') => {
            client::rollback(path, version, "")
        }
        ["rollback", path, version, comment] if !path.starts_with('-') => {
            client::rollback(path, version, comment)
        }
        ["admin", path] if !path.starts_with('-') => admin::run(path),
        ["user", "create", name, role] => admin::create_user(name, role),
        ["user", "list"] => admin::list_users(),
        ["user", "reset-password", name] => admin::reset_password(name),
        ["user", "remove-second-factor", name] => admin::remove_second_factor(name),
        ["user", "delete", name] => admin::delete_user(name),
        ["token", "create", name, role] => admin::create_token(name, role, None),
        ["token", "create", name, role, days] => admin::create_token(name, role, Some(days)),
        ["token", "list"] => admin::list_tokens(),
        ["token", "delete", name] => admin::delete_token(name),
        ["--version"] => {
            println!("3lisx {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        ["--help" | "-h"] => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}
