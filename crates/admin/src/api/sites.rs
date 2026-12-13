//! Single sites, with the same names as in the configuration file.

use axum::{
    extract::{Path, State, rejection::PathRejection},
    http::{
        HeaderMap, StatusCode,
        header::{CONTENT_TYPE, ETAG, IF_MATCH},
    },
    response::{IntoResponse, Response},
};
use elisx_config::{Config, Site, parse};
use serde_json::json;

use super::{Answer, App, Body, Comment, JSON, Options, change, text};
use crate::{
    caller::Caller,
    core,
    edit::{find_site, put_site, remove_site},
    problem::Problem,
    tokens::Role,
};

type Name = Result<Path<String>, PathRejection>;

pub async fn list(caller: Caller) -> Answer {
    caller.needs(Role::ReadOnly)?;
    let active = Active::load().await?;
    active.answer(json!(active.config()?.sites))
}

pub async fn show(caller: Caller, name: Name) -> Answer {
    caller.needs(Role::ReadOnly)?;
    let active = Active::load().await?;
    let config = active.config()?;
    let index = find_site(&config, &plain(name)).ok_or_else(no_site)?;
    active.answer(json!(config.sites[index]))
}

pub async fn put(
    State(app): State<App>,
    caller: Caller,
    name: Name,
    headers: HeaderMap,
    options: Options<Comment>,
    body: Body,
) -> Answer {
    caller.needs(Role::Operator)?;
    let name = plain(name);
    let site = read(&text(body)?, &name)?;
    let active = Active::load().await?;
    active.must_be_the_base(&headers)?;
    let text = put_site(&active.text, &name, &site).map_err(failure)?;
    change(app, caller, &headers, options, text).await
}

pub async fn delete(
    State(app): State<App>,
    caller: Caller,
    name: Name,
    headers: HeaderMap,
    options: Options<Comment>,
) -> Answer {
    caller.needs(Role::Operator)?;
    let active = Active::load().await?;
    active.must_be_the_base(&headers)?;
    let text = remove_site(&active.text, &plain(name)).map_err(failure)?;
    change(app, caller, &headers, options, text.ok_or_else(no_site)?).await
}

/// The active configuration and its version.
struct Active {
    text: String,
    head: HeaderMap,
}

impl Active {
    async fn load() -> Result<Self, Problem> {
        let (head, text) = core::get("/config").await?.into_parts();
        Ok(Self {
            text,
            head: head.headers,
        })
    }

    fn config(&self) -> Result<Config, Problem> {
        parse(&self.text).map_err(failure)
    }

    fn answer(&self, content: serde_json::Value) -> Answer {
        let kind = [(CONTENT_TYPE, JSON)];
        let mut response: Response = (kind, format!("{content}\n")).into_response();
        if let Some(tag) = self.head.get(ETAG) {
            response.headers_mut().insert(ETAG, tag.clone());
        }
        Ok(response)
    }

    /// The server checks this again and also refuses requests without `If-Match`. Here it
    /// makes sure that the right text is edited.
    fn must_be_the_base(&self, headers: &HeaderMap) -> Result<(), Problem> {
        match headers.get(IF_MATCH) {
            Some(base) if Some(base) != self.head.get(ETAG) => Err(Problem::new(
                StatusCode::PRECONDITION_FAILED,
                "another configuration has become active",
            )),
            _ => Ok(()),
        }
    }
}

/// The name in the body may be missing, but a different one is a mistake.
fn read(body: &str, name: &str) -> Result<Site, Problem> {
    let bad = |message: String| Problem::new(StatusCode::BAD_REQUEST, message);
    let mut site: Site = serde_json::from_str(body).map_err(|e| bad(e.to_string()))?;
    if site.name.get_or_insert_with(|| name.into()) != name {
        return Err(bad("the site has another name than the path".into()));
    }
    Ok(site)
}

/// A path that is not valid text is not the name of any site.
fn plain(name: Name) -> String {
    name.map(|Path(name)| name).unwrap_or_default()
}

fn no_site() -> Problem {
    Problem::new(StatusCode::NOT_FOUND, "no site with this name")
}

fn failure(e: impl ToString) -> Problem {
    Problem::internal(e.to_string())
}
