//! Looks at a running website from outside, to see whether 3lisx can serve it (ADR-0035).
//!
//! `fetch` asks for pages like a visitor, `links` finds the next ones, `robots` keeps out of
//! what the site does not want to be visited, and `judge` notes what matters for a move,
//! by the `rules`. Only the command line uses it: in the API, it could make the server ask
//! for internal addresses.

mod fetch;
mod judge;
mod links;
mod robots;
mod rules;

use std::{
    collections::{HashSet, VecDeque},
    time::Duration,
};

use hyper::header::{LOCATION, SERVER};
use serde::Serialize;
use tokio::time::{Instant, sleep_until};
use url::Url;

pub use fetch::Client;
pub use judge::Finding;
pub use rules::{Certainty, Kind, Rule};

use crate::{
    fetch::Page,
    judge::{Findings, judge},
    links::{is_encrypted, links, resolve, same_site},
    robots::Robots,
    rules::{CLIENT_CERTIFICATE, PHP},
};

/// More addresses than this are not remembered.
const MOST_LINKS: usize = 10_000;

pub struct Settings {
    /// Also counts those without an answer.
    pub most_pages: usize,
    /// Between two requests, so that the site does not notice the survey.
    pub pause: Duration,
    /// For the whole survey.
    pub patience: Duration,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            most_pages: 200,
            pause: Duration::from_secs(1),
            patience: Duration::from_mins(15),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub start: String,
    /// Pages that answered.
    pub pages: usize,
    /// Not asked for because of `robots.txt`.
    pub left_out: usize,
    pub unreachable: usize,
    /// More pages were found than the survey asks for, or it took too long.
    pub limit_reached: bool,
    /// The `Server` header of the first page.
    pub server: Option<String>,
    pub findings: Vec<Finding>,
}

/// Fails only if the first page cannot be read at all.
pub async fn survey(start: &str, settings: &Settings) -> Result<Report, String> {
    let mut start = Url::parse(start).map_err(|e| format!("{start}: {e}"))?;
    if !matches!(start.scheme(), "http" | "https") || start.host_str().is_none() {
        return Err(format!("{start}: only http:// and https:// addresses"));
    }
    let client = Client::new()?;
    let end = Instant::now() + settings.patience;
    let mut robots = robots(&client, &start).await;

    let mut report = Report {
        start: start.to_string(),
        pages: 0,
        left_out: 0,
        unreachable: 0,
        limit_reached: false,
        server: None,
        findings: Vec::new(),
    };
    let mut findings = Findings::default();
    let mut seen = HashSet::from([start.clone()]);
    let mut queue = VecDeque::from([start.clone()]);
    let mut next = Instant::now();
    while let Some(url) = queue.pop_front() {
        if report.pages + report.unreachable == settings.most_pages || Instant::now() > end {
            report.limit_reached = true;
            break;
        }
        if !robots.allows(url.path()) {
            report.left_out += 1;
            continue;
        }
        sleep_until(next).await;
        next = Instant::now() + settings.pause;
        let page = match client.get(&url).await {
            Ok(page) => page,
            Err(error) if url == start && error.contains("CertificateRequired") => {
                findings.add(&CLIENT_CERTIFICATE, url.as_str());
                break;
            }
            Err(error) if url == start => return Err(format!("{url}: {error}")),
            Err(_) => {
                report.unreachable += 1;
                continue;
            }
        };
        report.pages += 1;
        if report.server.is_none() {
            let server = page.headers.get(SERVER).and_then(|v| v.to_str().ok());
            report.server = server.map(str::to_owned);
        }
        judge(&page, &mut findings);
        if url == start
            && let Some(target) = target(&page)
            && is_encrypted(&target, &start)
        {
            robots = self::robots(&client, &target).await;
            start = target;
        }
        for link in next_pages(&page) {
            if seen.len() == MOST_LINKS {
                report.limit_reached = true;
                break;
            }
            if same_site(&link, &start) && seen.insert(link.clone()) {
                if link.path().ends_with(".php") {
                    findings.add(&PHP, link.path());
                }
                queue.push_back(link);
            }
        }
    }
    report.findings = findings.into_sorted();
    Ok(report)
}

fn next_pages(page: &Page) -> Vec<Url> {
    let mut found = match page.text.as_deref() {
        Some(text) => links(&page.url, text),
        None => Vec::new(),
    };
    found.extend(target(page));
    found
}

/// Where the page redirects to.
fn target(page: &Page) -> Option<Url> {
    let target = page.headers.get(LOCATION)?.to_str().ok()?;
    resolve(&page.url, target)
}

async fn robots(client: &Client, site: &Url) -> Robots {
    let Some(address) = resolve(site, "/robots.txt") else {
        return Robots::default();
    };
    match client.get(&address).await {
        Ok(page) if page.status.is_success() => Robots::parse(&page.text.unwrap_or_default()),
        _ => Robots::default(),
    }
}
