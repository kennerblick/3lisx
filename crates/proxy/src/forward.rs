use std::sync::{Arc, PoisonError};

use http_body_util::{Either, Full};
use hyper::{
    HeaderMap, Method, Request, Response, StatusCode,
    body::{Body as _, Incoming},
    upgrade::{self, OnUpgrade},
};

use crate::{
    activity::ActiveBody,
    answer::{Body, Refusal, header_value},
    backend::{Upstream, remove_ambiguous, request_head},
    cache::{Cache, Lookup, Recorded},
    compression::{self, AnswerBody, Coding},
    handler::Visit,
    headers::prepare_for_backend,
    log::Record,
    scripts::Script,
    upload::{Upload, upload},
    websocket::{self, Tunnel},
};

/// Answers a request from the cache or with the answer of a backend. `identity` says who is
/// logged in, and such an answer is only for this client. With a `script`, the backend runs it.
pub async fn forward(
    visit: &Visit<'_>,
    upstream: &Upstream,
    script: Option<Script>,
    request: Request<Incoming>,
    identity: Option<&HeaderMap>,
    record: &mut Record,
) -> Result<Response<Body>, Refusal> {
    record.upstream = Some(upstream.name().into());
    let mut cached = match identity {
        Some(_) => None,
        None => look_up(visit, &request),
    };
    if let Some((cache, lookup)) = &mut cached
        && let Some(answer) = cache.find(lookup).await
    {
        record.cache = Some("hit");
        return Ok(answer.map(|body| Either::Left(Full::new(body))));
    }
    if request.body().size_hint().lower() > visit.site.max_body {
        return Err(Refusal::body_too_large());
    }

    let codings = match identity {
        // The answer is only for this client, so its size must not reveal anything.
        Some(_) => Vec::new(),
        None => wanted_codings(visit, &request),
    };
    let request = request.map(|body| upload(body, visit.site.max_body, record.min_rate));
    record.slot = Some(upstream.slot(visit.origin.client).await?);
    visit.activity.touch();
    let response = match script {
        Some(script) => run_script(visit, upstream, &script, request, identity).await?,
        None => ask_server(visit, upstream, request, identity, record).await?,
    };
    let response = compression::backend_answer(response, &codings);
    let response = match cached {
        Some((cache, lookup)) => {
            record.cache = Some("miss");
            lookup.record(cache, response)
        }
        None => response.map(|body| Recorded::new(body, None)),
    };
    Ok(response.map(|body| Either::Right(Either::Left(body))))
}

async fn ask_server(
    visit: &Visit<'_>,
    upstream: &Upstream,
    mut request: Request<Upload>,
    identity: Option<&HeaderMap>,
    record: &mut Record,
) -> Result<Response<AnswerBody>, Refusal> {
    let client = prepare(visit, &mut request)?;
    if client.is_some() {
        websocket::announce(request.headers_mut());
    }
    add_identity(&mut request, identity);
    let mut response = upstream.forward(request, visit.activity).await?;
    if let Some(client) = client {
        open_tunnel(visit, client, &mut response, record);
    }
    Ok(response.map(Either::Left))
}

async fn run_script(
    visit: &Visit<'_>,
    upstream: &Upstream,
    script: &Script,
    mut request: Request<Upload>,
    identity: Option<&HeaderMap>,
) -> Result<Response<AnswerBody>, Refusal> {
    prepare(visit, &mut request)?;
    remove_ambiguous(request.headers_mut());
    add_identity(&mut request, identity);
    let length = request.body().size_hint().exact().ok_or_else(|| {
        let reason = "scripts need to know the length of the body in advance";
        Refusal::new(StatusCode::LENGTH_REQUIRED, reason)
    })?;
    let head = request_head(visit, &request, script, length);
    let has_body = request.method() != Method::HEAD;
    let body = ActiveBody::new(request.into_body(), visit.activity.clone());
    let response = upstream.run(head, body, has_body, visit.activity).await?;
    Ok(response.map(Either::Right))
}

/// Not before the headers of the client are prepared: it can name headers in `Connection`
/// that are removed then.
fn add_identity(request: &mut Request<Upload>, identity: Option<&HeaderMap>) {
    for (name, value) in identity.into_iter().flatten() {
        request.headers_mut().append(name, value.clone());
    }
}

/// `None` if the site has no cache or the request must not use it.
fn look_up(visit: &Visit<'_>, request: &Request<Incoming>) -> Option<(Arc<Cache>, Lookup)> {
    let cache = visit.site.cache.as_ref()?;
    let lookup = Lookup::new(request, visit.site.index, visit.scheme, &visit.authority)?;
    Some((cache.clone(), lookup))
}

fn wanted_codings(visit: &Visit<'_>, request: &Request<Incoming>) -> Vec<Coding> {
    match visit.site.compress_backend && request.method() != Method::HEAD {
        true => compression::accepted(request.headers()),
        false => Vec::new(),
    }
}

/// Sets the headers for the backend. Returns the side of the client if it wants to switch
/// to WebSocket.
fn prepare(visit: &Visit<'_>, request: &mut Request<Upload>) -> Result<Option<OnUpgrade>, Refusal> {
    let client = websocket::is_requested(request).then(|| upgrade::on(&mut *request));
    let host = header_value(visit.authority.as_str())?;
    prepare_for_backend(
        request.headers_mut(),
        &host,
        visit.origin.client,
        visit.scheme,
    );
    Ok(client)
}

/// Does nothing if the backend has not agreed to the switch.
fn open_tunnel(
    visit: &Visit<'_>,
    client: OnUpgrade,
    response: &mut Response<Incoming>,
    record: &mut Record,
) {
    if response.status() == StatusCode::SWITCHING_PROTOCOLS {
        let backend = upgrade::on(response);
        let mut tunnel = visit
            .origin
            .tunnel
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        *tunnel = Some(Tunnel {
            client,
            backend,
            slot: record.slot.take(),
        });
    }
}
