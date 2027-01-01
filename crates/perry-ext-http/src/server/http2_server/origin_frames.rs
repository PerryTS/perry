//! The ORIGIN and ALTSVC frames: `session.origin()` and `session.altsvc()` of a
//! server, the events of the same names of a client.

use super::*;
use crate::server::response::header_values;
use crate::server::turnloop_h2::control::send_extension;
use perry_ffi::{ErrorKind, JsValue, get_handle, throw_with_code};

pub(crate) const ALTSVC: u8 = 0xa;
pub(crate) const ORIGIN: u8 = 0xc;
/// What Node lets the text of one frame have.
const MAX_TEXT: usize = 16_382;

pub(super) fn is_server(handle: i64) -> bool {
    get_handle::<Http2SessionHandle>(handle).is_some_and(|session| session.session_type == 0)
}

fn check_open(handle: i64) {
    if get_handle::<Http2SessionHandle>(handle).is_none_or(|session| session.destroyed) {
        throw_with_code(
            "The session has been destroyed",
            "ERR_HTTP2_INVALID_SESSION",
            ErrorKind::Error,
        );
    }
}

fn refuse(message: &str, code: &str) -> ! {
    throw_with_code(message, code, ErrorKind::TypeError)
}

/// `new URL(text).origin`.
fn origin_of_url(text: &str) -> String {
    match url::Url::parse(text) {
        Ok(url) => url.origin().ascii_serialization(),
        Err(_) => refuse("Invalid URL", "ERR_INVALID_URL"),
    }
}

/// The origin that a URL as text, a `URL` or an object names.
fn origin_of(value: f64) -> Option<String> {
    let boxed = JsValue::from_bits(value.to_bits());
    if let Some(text) = boxed.to_owned_string() {
        return Some(origin_of_url(&text));
    }
    boxed
        .is_pointer()
        .then(|| perry_ffi::object_field_by_name(boxed, "origin").to_owned_string())
        .flatten()
}

/// The ORIGIN frame that names `origins`, empty when there are none.
fn origin_payload(args: &[f64]) -> Vec<u8> {
    let mut payload = Vec::new();
    let mut length = 0;
    let scope = perry_ffi::TransientRootScope::enter();
    let args: Vec<_> = args.iter().map(|arg| scope.root_nanbox(*arg)).collect();
    for arg in &args {
        let Some(origin) = origin_of(arg.get()) else {
            server_stream::throw_invalid_type("origin", "of type string", arg.get())
        };
        if origin == "null" {
            refuse(
                "HTTP/2 ORIGIN frames require a valid origin",
                "ERR_HTTP2_INVALID_ORIGIN",
            );
        }
        length += origin.len();
        if length > MAX_TEXT {
            refuse(
                "HTTP/2 ORIGIN frames are limited to 16382 bytes",
                "ERR_HTTP2_ORIGIN_LENGTH",
            );
        }
        push_text(&mut payload, &origin);
    }
    payload
}

/// `session.origin(...origins)`.
pub(super) fn send_origin(handle: i64, args: &[f64]) {
    check_open(handle);
    send_payload(handle, &origin_payload(args));
}

fn send_payload(handle: i64, payload: &[u8]) {
    if !payload.is_empty()
        && let Some(conn) = turnloop_conn_of_session(handle)
    {
        send_extension(conn, ORIGIN, 0, payload);
    }
}

/// `options.origins` of a server: the frame that each of its sessions sends.
pub(super) fn server_origins(options: f64) -> Vec<u8> {
    let options = JsValue::from_bits(options.to_bits());
    let origins = perry_ffi::object_field_by_name(options, "origins");
    if !header_values::is_array(f64::from_bits(origins.bits())) {
        return Vec::new();
    }
    let scope = perry_ffi::TransientRootScope::enter();
    let origins = scope.root_nanbox(f64::from_bits(origins.bits()));
    let count = header_values::array_len(origins.get());
    let held: Vec<_> = (0..count)
        .map(|index| scope.root_nanbox(header_values::array_get(origins.get(), index)))
        .collect();
    let args: Vec<f64> = held.iter().map(|origin| origin.get()).collect();
    origin_payload(&args)
}

/// A session of `server` is open.
pub(crate) fn announce(server: i64, session: i64) {
    if let Some(server) = get_handle::<Http2SecureServer>(server) {
        send_payload(session, &server.origins);
    }
}

/// `session.originSet`: what the server of a TLS connection answers for.
#[derive(Default)]
pub(crate) struct OriginSet {
    /// The name that a client asked its server for, `None` for an address.
    pub(super) server_name: Option<String>,
    /// `maxOriginSetSize`, `None` for Node's 128.
    pub(super) most: Option<f64>,
    /// `None` until something needs it.
    origins: Option<Vec<String>>,
}

impl OriginSet {
    pub(super) fn of_client(server_name: &str, most: Option<f64>) -> Self {
        let is_address = server_name.parse::<std::net::IpAddr>().is_ok();
        Self {
            server_name: (!is_address && !server_name.is_empty()).then(|| server_name.to_string()),
            most,
            origins: None,
        }
    }

    /// Adds `received` as Node does, `Err` with the limit once it is passed.
    fn add(&mut self, received: &[String]) -> Result<(), f64> {
        let most = self.most.unwrap_or(128.0);
        let origins = self.origins.get_or_insert_default();
        for origin in received {
            if origins.len() as f64 >= most {
                return Err(most);
            }
            if !origins.contains(origin) {
                origins.push(origin.clone());
            }
        }
        Ok(())
    }
}

/// `options.maxOriginSetSize` of a client.
pub(super) fn most_origins(options: f64) -> Option<f64> {
    let name = "options.maxOriginSetSize";
    let value = JsValue::from_bits(options.to_bits());
    let value = perry_ffi::object_field_by_name(value, "maxOriginSetSize");
    if value.is_undefined() || value.is_null() {
        return None;
    }
    if !value.is_number() {
        server_stream::throw_invalid_type(name, "of type number", f64::from_bits(value.bits()));
    }
    let most = value.to_number();
    if most.is_nan() || most < 0.0 {
        crate::agent::throw_out_of_range(name, ">= 0", most);
    }
    Some(most)
}

/// The set of a session, with the origin of its connection in it. `None` for
/// one that is not open or not encrypted.
fn origin_set(handle: i64) -> Option<&'static mut OriginSet> {
    let open =
        |session: &Http2SessionHandle| session.encrypted && session.connected && !session.destroyed;
    let session = get_handle::<Http2SessionHandle>(handle).filter(|session| open(session))?;
    if session.origins.origins.is_none() {
        let scope = perry_ffi::TransientRootScope::enter();
        let socket = scope.root_nanbox(match socket_of_session(handle) {
            none if none.to_bits() == TAG_UNDEFINED => dispatch::client_connection(handle),
            socket => socket,
        });
        // SAFETY: a live socket, or the object that stands for it.
        let read = |name: &'static [u8]| {
            let value = unsafe { perry_ffi::runtime_get(socket.get(), name) };
            JsValue::from_bits(value.to_bits())
        };
        let host = read(b"servername").to_owned_string().unwrap_or_else(|| {
            let address = read(b"remoteAddress").to_owned_string().unwrap_or_default();
            match address.contains(':') {
                true => format!("[{address}]"),
                false => address,
            }
        });
        let port = read(b"remotePort");
        let port = match port.is_number() {
            true => format!(":{}", port.to_number()),
            false => String::new(),
        };
        let own = url::Url::parse(&format!("https://{host}{port}"))
            .map(|url| url.origin().ascii_serialization());
        let session = get_handle_mut::<Http2SessionHandle>(handle)?;
        session.origins.origins = Some(own.into_iter().collect());
    }
    get_handle_mut::<Http2SessionHandle>(handle).map(|session| &mut session.origins)
}

/// `session.originSet`.
pub(super) fn origin_set_value(handle: i64) -> f64 {
    let origins = origin_set(handle).and_then(|set| set.origins.clone());
    origins.map_or(f64::from_bits(TAG_UNDEFINED), |origins| {
        header_values::key_array(&origins)
    })
}

/// A 421 response: the server does not answer for the origin of the request.
pub(super) fn misdirected(stream: i64) {
    let Some(session) = get_handle::<Http2StreamHandle>(stream).map(|s| s.session_handle) else {
        return;
    };
    if origin_set(session).is_none() {
        return;
    }
    let sent = JsValue::from_bits(server_stream::sent_headers(stream).to_bits());
    let scope = perry_ffi::TransientRootScope::enter();
    let sent = scope.root_nanbox(f64::from_bits(sent.bits()));
    let field = |name| {
        let sent = JsValue::from_bits(sent.get().to_bits());
        perry_ffi::object_field_by_name(sent, name).to_owned_string()
    };
    let origin = field(":scheme").zip(field(":authority"));
    let origin = origin.map(|(scheme, authority)| format!("{scheme}://{authority}"));
    if let Some(origins) = origin_set(session).and_then(|set| set.origins.as_mut()) {
        origins.retain(|known| Some(known) != origin.as_ref());
    }
}

/// `session.altsvc(alt, originOrStream)`.
pub(super) fn send_altsvc(handle: i64, args: &[f64]) {
    check_open(handle);
    let undefined = f64::from_bits(TAG_UNDEFINED);
    let arg = |index: usize| args.get(index).copied().unwrap_or(undefined);
    let scope = perry_ffi::TransientRootScope::enter();
    let (alt, target) = (scope.root_nanbox(arg(0)), scope.root_nanbox(arg(1)));
    let boxed = JsValue::from_bits(target.get().to_bits());
    let (mut stream, mut origin) = (0, String::new());
    if boxed.is_number() {
        let number = boxed.to_number();
        if number.fract() != 0.0 || !(1.0..=f64::from(u32::MAX)).contains(&number) {
            crate::agent::throw_out_of_range("originOrStream", "> 0 && < 4294967296", number);
        }
        stream = number as u32;
    } else if !boxed.is_undefined() {
        origin = origin_of(target.get()).unwrap_or_else(|| {
            let expected = "one of type string or number or an instance of URL or Object";
            server_stream::throw_invalid_type("originOrStream", expected, target.get())
        });
        if origin == "null" || origin.is_empty() {
            refuse(
                "HTTP/2 ALTSVC frames require a valid origin",
                "ERR_HTTP2_ALTSVC_INVALID_ORIGIN",
            );
        }
    }
    let Some(text) = JsValue::from_bits(alt.get().to_bits()).to_owned_string() else {
        server_stream::throw_invalid_type("alt", "of type string", alt.get())
    };
    let quoted = |c: char| matches!(c, '\t' | ' '..='[' | ']'..='~' | '\u{80}'..='\u{ff}');
    if !text.chars().all(quoted) {
        refuse("Invalid character in alt", "ERR_INVALID_CHAR");
    }
    if text.chars().count() + origin.len() > MAX_TEXT {
        refuse(
            "HTTP/2 ALTSVC frames are limited to 16382 bytes",
            "ERR_HTTP2_ALTSVC_LENGTH",
        );
    }
    let mut payload = Vec::new();
    push_text(&mut payload, &origin);
    payload.extend_from_slice(&crate::latin1::encode(text));
    if let Some(conn) = turnloop_conn_of_session(handle) {
        send_extension(conn, ALTSVC, stream, &payload);
    }
}

/// `text` behind its length, as both frames carry an origin.
fn push_text(payload: &mut Vec<u8>, text: &str) {
    payload.extend_from_slice(&(text.len() as u16).to_be_bytes());
    payload.extend_from_slice(text.as_bytes());
}

/// The text at the start of `payload`, and what follows it.
fn take_text(payload: &[u8]) -> Option<(&[u8], &[u8])> {
    let (length, rest) = payload.split_first_chunk::<2>()?;
    rest.split_at_checked(usize::from(u16::from_be_bytes(*length)))
}

/// What a client tells its program of one of the frames.
pub(crate) enum Received {
    Origin(Vec<String>),
    Altsvc {
        alt: String,
        origin: String,
        stream: u32,
    },
}

/// Reads a frame that a server sent, `None` for one that is malformed or that
/// its stream does not allow. As in nghttp2, such a frame is ignored.
pub(crate) fn decode(kind: u8, stream: u32, payload: &[u8]) -> Option<Received> {
    let text = |bytes: &[u8]| {
        bytes
            .iter()
            .map(|&byte| char::from(byte))
            .collect::<String>()
    };
    match kind {
        ORIGIN if stream == 0 => {
            let mut origins = Vec::new();
            let mut rest = payload;
            while !rest.is_empty() {
                let (origin, after) = take_text(rest)?;
                rest = after;
                if !origin.is_empty() {
                    origins.push(text(origin));
                }
            }
            Some(Received::Origin(origins))
        }
        ALTSVC => {
            let (origin, alt) = take_text(payload)?;
            // The origin is the stream's own on any but stream 0.
            ((stream == 0) != origin.is_empty()).then(|| Received::Altsvc {
                alt: text(alt),
                origin: text(origin),
                stream,
            })
        }
        _ => None,
    }
}

pub(super) fn emit_received(handle: i64, received: &Received) {
    if get_handle::<Http2SessionHandle>(handle).is_none_or(|session| session.destroyed) {
        return;
    }
    let owner = object::value(handle);
    match received {
        Received::Origin(origins) => {
            // Node believes only a server that proved who it is.
            if let Some(set) = origin_set(handle) {
                if let Err(most) = set.add(origins) {
                    let message = format!(
                        "The server sent more ORIGIN frames than the allowed number of {most}"
                    );
                    let error = server_stream::stream_error(&message, "ERR_HTTP2_TOO_MANY_ORIGINS");
                    return session::destroy_with(handle, &[error]);
                }
                let listeners = super::emitter::listeners_of(handle, "origin");
                emit(owner, &listeners, || [header_values::key_array(origins)]);
            }
        }
        Received::Altsvc {
            alt,
            origin,
            stream,
        } => {
            let listeners = super::emitter::listeners_of(handle, "altsvc");
            emit(owner, &listeners, || {
                let scope = perry_ffi::TransientRootScope::enter();
                let alt = scope.root_nanbox(string_value(alt));
                let origin = string_value(origin);
                [alt.get(), origin, f64::from(*stream)]
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_server_fills_the_origin_set_up_to_its_limit() {
        let mut set = OriginSet::of_client("a.test", Some(3.0));
        let names = |names: &[&str]| {
            names
                .iter()
                .map(|name| name.to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            set.add(&names(&[
                "https://a.test",
                "https://b.test",
                "https://b.test"
            ])),
            Ok(())
        );
        assert_eq!(
            set.add(&names(&["https://c.test", "https://d.test"])),
            Err(3.0)
        );
        assert_eq!(set.origins.map(|origins| origins.len()), Some(3));
        assert!(OriginSet::of_client("::1", None).server_name.is_none());
    }

    #[test]
    fn a_frame_that_its_stream_does_not_allow_is_ignored() {
        let mut origins = Vec::new();
        push_text(&mut origins, "https://a.test");
        push_text(&mut origins, "https://b.test:8443");
        let Some(Received::Origin(names)) = decode(ORIGIN, 0, &origins) else {
            panic!("an ORIGIN frame of the connection")
        };
        assert_eq!(names, ["https://a.test", "https://b.test:8443"]);
        assert!(decode(ORIGIN, 1, &origins).is_none());
        assert!(decode(ORIGIN, 0, &origins[..origins.len() - 1]).is_none());

        let mut service = Vec::new();
        push_text(&mut service, "https://a.test");
        service.extend_from_slice(b"h2=\":80\"");
        assert!(decode(ALTSVC, 0, &service).is_some());
        assert!(decode(ALTSVC, 1, &service).is_none());
        assert!(decode(ALTSVC, 0, b"\0\0h2").is_none());
        assert!(decode(ALTSVC, 1, b"\0\0h2").is_some());
        assert!(decode(ALTSVC, 0, b"\0").is_none());
    }
}
