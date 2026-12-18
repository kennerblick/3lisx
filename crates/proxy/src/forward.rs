use std::sync::{Arc, PoisonError};

use http_body_util::{Either, Full, Limited};
use hyper::{
    HeaderMap, Method, Request, Response, StatusCode,
    body::{Body as _, Incoming},
    upgrade::{self, OnUpgrade},
};

use crate::{
    answer::{Body, Refusal, header_value},
    backend::Upstream,
    cache::{Cache, Lookup, Recorded},
    compression::{self, Coding},
    handler::Visit,
    headers::prepare_for_backend,
    log::Record,
    websocket::{self, Tunnel},
};

/// Answers a request from the cache or with the answer of a backend. `identity` says who is
/// logged in, and such an answer is only for this client.
pub async fn forward(
    visit: &Visit<'_>,
    upstream: &Upstream,
    mut request: Request<Incoming>,
    identity: Option<&HeaderMap>,
    record: &mut Record,
) -> Result<Response<Body>, Refusal> {
    record.upstream = Some(upstream.name().into());
    let cached = match identity {
        Some(_) => None,
        None => look_up(visit, &request),
    };
    if let Some((cache, lookup)) = &cached
        && let Some(answer) = cache.answer(lookup)
    {
        record.cache = Some("hit");
        return Ok(answer.map(|body| Either::Left(Full::new(body))));
    }
    if request.body().size_hint().lower() > visit.site.max_body {
        return Err(Refusal::body_too_large());
    }

    let codings = wanted_codings(visit, &request);
    let client = prepare(visit, &mut request)?;
    // Not before: a client can name headers in `Connection` that are removed then.
    for (name, value) in identity.into_iter().flatten() {
        request.headers_mut().append(name, value.clone());
    }
    // Not every client announces the size.
    let max_body = usize::try_from(visit.site.max_body).unwrap_or(usize::MAX);
    let request = request.map(|body| Limited::new(body, max_body));
    let mut response = upstream.forward(request, visit.activity).await?;
    if let Some(client) = client {
        open_tunnel(visit, client, &mut response);
    }

    let response = compression::backend_answer(response, &codings);
    let response = match cached {
        Some((cache, lookup)) => {
            record.cache = Some("miss");
            lookup.record(cache, response)
        }
        None => response.map(Recorded::new),
    };
    Ok(response.map(|body| Either::Right(Either::Left(body))))
}

/// `None` if the site has no cache or the request must not use it.
fn look_up(visit: &Visit<'_>, request: &Request<Incoming>) -> Option<(Arc<Cache>, Lookup)> {
    let cache = visit.site.cache.as_ref()?;
    let lookup = Lookup::new(request, visit.scheme, &visit.authority)?;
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
fn prepare(
    visit: &Visit<'_>,
    request: &mut Request<Incoming>,
) -> Result<Option<OnUpgrade>, Refusal> {
    let client = websocket::is_requested(request).then(|| upgrade::on(&mut *request));
    let host = header_value(visit.authority.as_str())?;
    prepare_for_backend(
        request.headers_mut(),
        &host,
        visit.origin.client,
        visit.scheme,
    );
    if client.is_some() {
        websocket::announce(request.headers_mut());
    }
    Ok(client)
}

/// Does nothing if the backend has not agreed to the switch.
fn open_tunnel(visit: &Visit<'_>, client: OnUpgrade, response: &mut Response<Incoming>) {
    if response.status() == StatusCode::SWITCHING_PROTOCOLS {
        let backend = upgrade::on(response);
        let mut tunnel = visit
            .origin
            .tunnel
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        *tunnel = Some(Tunnel { client, backend });
    }
}
