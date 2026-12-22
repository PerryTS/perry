//! The transport of a `--target web-runtime` program: the page's own `fetch`,
//! reached through [`perry_runtime::web_host`]. The page owns redirects, TLS,
//! proxies, cookies, decompression and CORS.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap};
use std::sync::{Mutex, PoisonError};

use perry_runtime::web_host::{self, put, take, take_string};
use turnloop_http::client::RedirectMode;

use super::{port_policy, tlc, ClientError, Declined, Outcome, RequestSpec, ResponseOut, Sink};

struct Request {
    sink: Sink,
    abort_key: Option<usize>,
}

thread_local! {
    static REQUESTS: RefCell<HashMap<u32, Request>> = RefCell::new(HashMap::new());
    static NEXT_ID: Cell<u32> = const { Cell::new(0) };
}

/// Refuse an http(s) request Node refuses to build. A relative URL and every other
/// scheme are the host's to resolve.
pub(super) fn check(spec: &RequestSpec) -> Result<(), Declined> {
    match url::Url::parse(&spec.url) {
        Ok(url) if matches!(url.scheme(), "http" | "https") => {
            tlc::Request::new(&spec.url, &spec.method)
                .and_then(|request| port_policy::check(&request.url))
                .map_err(Declined::Unsupported)
        }
        _ => Ok(()),
    }
}

/// A page runs this program and answers its requests.
pub(crate) fn has_page() -> bool {
    web_host::call(web_host::DEVICE_IDIOM, &[]).is_some()
}

/// Hand `spec` to the page. `false`: there is no page to take it.
pub(super) fn submit(spec: &RequestSpec, sink: Sink) -> bool {
    let id = NEXT_ID.with(|next| {
        next.set(next.get().wrapping_add(1));
        next.get()
    });
    let mut request = id.to_le_bytes().to_vec();
    put(&mut request, spec.method.as_bytes());
    put(&mut request, spec.url.as_bytes());
    put(
        &mut request,
        match spec.redirect {
            RedirectMode::Follow => b"follow",
            RedirectMode::Manual => b"manual",
            RedirectMode::Error => b"error",
        },
    );
    request.extend_from_slice(&(spec.headers.len() as u32).to_le_bytes());
    for (name, value) in &spec.headers {
        put(&mut request, name.as_bytes());
        put(&mut request, value.as_bytes());
    }
    request.push(spec.body.is_some() as u8);
    request.extend_from_slice(spec.body.as_deref().unwrap_or_default());
    if web_host::call(web_host::FETCH_START, &request).is_none() {
        return false;
    }
    crate::common::async_bridge::ensure_pump_registered();
    if let Some(on_start) = sink.on_start {
        on_start(sink.ctx);
    }
    REQUESTS.with(|requests| {
        let abort_key = spec.abort_key;
        requests
            .borrow_mut()
            .insert(id, Request { sink, abort_key })
    });
    true
}

pub(crate) fn has_pending() -> bool {
    REQUESTS.with(|requests| !requests.borrow().is_empty())
}

/// Deliver what the page has received. Chunks are queued as they arrive, so a
/// slow reader buffers the body.
// shortcut: no read backpressure; pause the page's reader if large bodies matter.
pub(crate) fn pump() {
    while has_pending() {
        match web_host::call(web_host::FETCH_POLL, &[]) {
            Some(event) if !event.is_empty() => deliver(&event),
            _ => return,
        }
    }
}

fn deliver(event: &[u8]) {
    let Some((id, [kind, data @ ..])) = event.split_first_chunk::<4>() else {
        return;
    };
    let id = u32::from_le_bytes(*id);
    // No borrow is held across a sink: it may abort or submit a request.
    let sink = REQUESTS.with(|requests| {
        let mut requests = requests.borrow_mut();
        match kind {
            0 | 1 => requests.get(&id).map(|request| request.sink),
            _ => requests.remove(&id).map(|request| request.sink),
        }
    });
    let Some(sink) = sink else {
        return;
    };
    match kind {
        0 => {
            if let (Some(on_head), Some(response)) = (sink.on_head, response_head(data)) {
                on_head(sink.ctx, &response);
            }
        }
        1 => {
            if let Some(on_chunk) = sink.on_chunk {
                on_chunk(sink.ctx, data);
            }
        }
        2 => (sink.on_done)(sink.ctx, Outcome::Ok(Box::new(empty_response()))),
        _ => (sink.on_done)(sink.ctx, Outcome::Err(failure(data))),
    }
}

/// A leading byte says whether the host saw a Node `cause`; then the system
/// error's code and syscall, empty where the host names none, then the message.
/// Node's own causes that carry no code (a refused redirect) keep an empty code;
/// a browser, which never names one, gets `ERR_WEB_FETCH`.
fn failure(data: &[u8]) -> ClientError {
    let (&node_cause, mut data) = data.split_first().unwrap_or((&0, data));
    let code = take_string(&mut data).filter(|code| !code.is_empty());
    let syscall = take_string(&mut data).filter(|syscall| !syscall.is_empty());
    let absent = if node_cause == 0 { "ERR_WEB_FETCH" } else { "" };
    let mut error = ClientError::new(
        code.map_or(absent, |code| intern(&code)),
        String::from_utf8_lossy(data),
    );
    error.syscall = syscall.map(|syscall| intern(&syscall));
    error
}

/// A name the host reported, kept as the `&'static str` an error carries. The
/// host's codes are a small fixed set, so each is leaked once.
fn intern(name: &str) -> &'static str {
    static NAMES: Mutex<BTreeSet<&'static str>> = Mutex::new(BTreeSet::new());
    let mut names = NAMES.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(known) = names.get(name) {
        return known;
    }
    let leaked: &'static str = Box::leak(name.to_owned().into_boxed_str());
    names.insert(leaked);
    leaked
}

fn empty_response() -> ResponseOut {
    ResponseOut {
        status: 0,
        status_text: String::new(),
        headers: Vec::new(),
        body: Vec::new(),
        body_present: false,
        final_url: String::new(),
        redirected: false,
        cross_origin_redirect: false,
    }
}

fn response_head(mut data: &[u8]) -> Option<ResponseOut> {
    let input = &mut data;
    let [low, high, body_present, redirected, cross_origin] = *input.split_first_chunk::<5>()?.0;
    *input = &input[5..];
    let mut response = empty_response();
    response.status = u16::from_le_bytes([low, high]);
    response.body_present = body_present != 0;
    response.redirected = redirected != 0;
    response.cross_origin_redirect = cross_origin != 0;
    response.status_text = take_string(input)?;
    response.final_url = take_string(input)?;
    while let (Some(name), Some(value)) = (take(input), take(input)) {
        response.headers.push((
            String::from_utf8_lossy(name).into_owned(),
            String::from_utf8_lossy(value).into_owned(),
        ));
    }
    Some(response)
}

/// Cancel the requests `matches` picks; each sink hears `abort_reason`.
pub(super) fn abort(abort_reason: usize, matches: impl Fn(usize, Option<usize>) -> bool) -> usize {
    let aborted: Vec<(u32, Sink)> = REQUESTS.with(|requests| {
        let mut requests = requests.borrow_mut();
        let ids: Vec<u32> = requests
            .iter()
            .filter(|(_, request)| matches(request.sink.ctx, request.abort_key))
            .map(|(id, _)| *id)
            .collect();
        ids.into_iter()
            .filter_map(|id| requests.remove(&id).map(|request| (id, request.sink)))
            .collect()
    });
    let count = aborted.len();
    for (id, sink) in aborted {
        web_host::call(web_host::FETCH_ABORT, &id.to_le_bytes());
        let error = ClientError::aborted(abort_reason);
        (sink.on_done)(sink.ctx, Outcome::Err(error));
    }
    count
}
