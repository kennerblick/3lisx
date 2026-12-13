use axum::http::{
    HeaderMap, StatusCode,
    header::{ETAG, IF_MATCH},
};
use elisx_config::{Config, parse};
use serde_json::Value;

use super::{Answer, json_answer};
use crate::{core, problem::Problem};

/// The active configuration and its version.
pub struct Active {
    pub text: String,
    head: HeaderMap,
}

impl Active {
    pub async fn load() -> Result<Self, Problem> {
        let (head, text) = core::get("/config").await?.into_parts();
        Ok(Self {
            text,
            head: head.headers,
        })
    }

    pub fn config(&self) -> Result<Config, Problem> {
        parse(&self.text).map_err(Problem::internal)
    }

    /// Names the version that the content comes from or is based on.
    pub fn answer(&self, content: &Value) -> Answer {
        let mut response = json_answer(content);
        if let Some(tag) = self.head.get(ETAG) {
            response.headers_mut().insert(ETAG, tag.clone());
        }
        Ok(response)
    }

    /// The server checks this again and also refuses requests without `If-Match`. Here it
    /// makes sure that the right text is edited.
    pub fn must_be_the_base(&self, headers: &HeaderMap) -> Result<(), Problem> {
        match headers.get(IF_MATCH) {
            Some(base) if Some(base) != self.head.get(ETAG) => Err(Problem::new(
                StatusCode::PRECONDITION_FAILED,
                "another configuration has become active",
            )),
            _ => Ok(()),
        }
    }
}
