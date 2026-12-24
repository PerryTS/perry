//! Unit tests for the routing decisions. The end-to-end proof that
//! the transport carries each shape is `tests/turnloop_client_exchange.rs`,
//! which runs in its own process because an agent's loop route is claimed once
//! per thread (see its header).

use super::*;
use turnloop_http::http1;

#[test]
fn this_lane_owns_a_slot_no_other_subsystem_claims() {
    // 0 net, 1 this crate's server, 2 stdlib's fetch client, 3 SMTP,
    // 4 fastify, 5 framework server, 7/8 ws. The band 9..=12 is reserved.
    assert_eq!(SUBSYSTEM, 6);
    for taken in [0u8, 1, 2, 3, 4, 5, 7, 8, 9, 10, 11, 12] {
        assert_ne!(SUBSYSTEM, taken, "slot {taken} belongs to another lane");
    }
}

/// The reason a 3xx needs no redirect policy here: the codec hands the
/// response back verbatim, which is what `node:http` must do.
#[test]
fn a_redirect_response_is_decoded_as_an_ordinary_response() {
    let mut decoder = http1::Decoder::new(http1::Mode::Response, http1::Limits::default());
    decoder.response_to("GET");
    let response =
        b"HTTP/1.1 307 Temporary Redirect\r\nlocation: /target\r\ncontent-length: 8\r\n\r\nredirect";
    let step = decoder.receive(response).expect("a head decodes");
    match step.event {
        Some(http1::Event::Head(head)) => {
            assert_eq!(head.status, 307);
            assert_eq!(
                head.headers
                    .iter()
                    .find(|h| h.name == "location")
                    .map(|h| h.value.clone()),
                Some(b"/target".to_vec())
            );
            assert_eq!(
                wire::reason_phrase(&response[..step.consumed]),
                "Temporary Redirect"
            );
        }
        other => panic!("expected a head, got {other:?}"),
    }
}

/// Keep-alive depends on the decoder's verdict after `End`; a response that
/// asks to close must never be pooled.
#[test]
fn only_a_complete_keep_alive_response_leaves_the_connection_reusable() {
    let mut decoder = http1::Decoder::new(http1::Mode::Response, http1::Limits::default());
    decoder.response_to("GET");
    let mut input: &[u8] = b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\nok";
    loop {
        let step = decoder.receive(input).unwrap();
        let done = matches!(step.event, Some(http1::Event::End));
        input = &input[step.consumed..];
        if done {
            break;
        }
    }
    assert!(decoder.reusable());

    let mut decoder = http1::Decoder::new(http1::Mode::Response, http1::Limits::default());
    decoder.response_to("GET");
    let mut input: &[u8] = b"HTTP/1.1 200 OK\r\nconnection: close\r\ncontent-length: 2\r\n\r\nok";
    loop {
        let step = decoder.receive(input).unwrap();
        let done = matches!(step.event, Some(http1::Event::End));
        input = &input[step.consumed..];
        if done {
            break;
        }
    }
    assert!(!decoder.reusable());
}

#[test]
fn an_ipv6_literal_is_dialed_without_brackets() {
    let url = url::Url::parse("http://[::1]:8080/").unwrap();
    assert_eq!(url.host_str(), Some("[::1]"));
    assert_eq!(protocol::dial_host(&url).as_deref(), Some("::1"));
}

#[test]
fn a_non_http_url_is_refused_with_a_message() {
    let tls = TlsOptions::default();
    let result = prepare(Request {
        request_handle: 1,
        method: "GET",
        url: "ftp://example.invalid/",
        timeout_ms: None,
        agent_handle: 0,
        tls: &tls,
    });
    assert!(result.is_err());
}
