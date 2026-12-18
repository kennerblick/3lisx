use std::process::ExitCode;

use elisx_survey::{Certainty, Finding, Kind, Report, Settings, survey};
use tokio::runtime::Runtime;

/// What the survey cannot see, said with every report.
const BLIND_SPOTS: &str = "\
A survey from outside cannot see rules inside the configuration of the old server, such as
address rules, regular expressions or .htaccess files, nor internal backends. Run
`3lisx-migrate import` on its configuration for those. No finding does not prove that a site works.";

/// Looks at a website like a visitor and prints what matters for a move to 3lisx. Exit
/// status 1 if something stands in the way.
pub fn run(address: &str, as_json: bool) -> ExitCode {
    let report = match Runtime::new() {
        Ok(runtime) => runtime.block_on(survey(address, &Settings::default())),
        Err(e) => Err(e.to_string()),
    };
    let report = match report {
        Ok(report) => report,
        Err(message) => {
            eprintln!("error: {message}");
            return ExitCode::from(2);
        }
    };
    if as_json {
        println!("{}", serde_json::json!(report));
    } else {
        print!("{}", text(&report));
    }
    let blocked = report
        .findings
        .iter()
        .any(|f| f.rule.kind == Kind::Obstacle);
    if blocked {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

fn text(report: &Report) -> String {
    let mut out = format!("Surveyed {}: {} pages", report.start, report.pages);
    if report.left_out > 0 {
        out += &format!(", {} left out because of robots.txt", report.left_out);
    }
    if report.unreachable > 0 {
        out += &format!(", {} without an answer", report.unreachable);
    }
    if report.limit_reached {
        out += ", stopped at the limit";
    }
    out += ".\n";
    if let Some(server) = &report.server {
        out += &format!("Server: {server}{}\n", import_hint(server));
    }
    for (kind, title) in [
        (Kind::Obstacle, "Obstacles"),
        (Kind::Note, "Notes"),
        (Kind::Supported, "Supported"),
    ] {
        let findings: Vec<&Finding> = report
            .findings
            .iter()
            .filter(|f| f.rule.kind == kind)
            .collect();
        if findings.is_empty() {
            continue;
        }
        out += &format!("\n{title}\n");
        for finding in findings {
            out += &describe(finding);
        }
    }
    if report
        .findings
        .iter()
        .all(|f| f.rule.kind != Kind::Obstacle)
    {
        out += "\nNothing visible from outside stands in the way.\n";
    }
    format!("{out}\n{BLIND_SPOTS}\n")
}

fn describe(finding: &Finding) -> String {
    let certainty = match finding.rule.certainty {
        Certainty::Certain => "certain",
        Certainty::Likely => "likely",
        Certainty::Hint => "hint",
    };
    let more = finding.count.saturating_sub(finding.examples.len());
    let mut places = finding.examples.join(", ");
    if more > 0 {
        places += &format!(" and {more} more");
    }
    format!(
        "  {certainty:<8} {}: {places}\n           {}\n",
        finding.rule.title, finding.rule.meaning
    )
}

fn import_hint(server: &str) -> &'static str {
    let server = server.to_ascii_lowercase();
    [
        ("nginx", " (3lisx-migrate import nginx)"),
        ("apache", " (3lisx-migrate import apache)"),
        ("caddy", " (3lisx-migrate import caddy)"),
    ]
    .into_iter()
    .find(|(name, _)| server.contains(name))
    .map_or("", |(_, hint)| hint)
}
