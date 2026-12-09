//! HTTP2 S1 (rule LAYOUT-BIRTH): `new http.IncomingMessage(socket)` is the
//! object the runtime builds on its layout INCOMING_MESSAGE: its own keys
//! are the layout's, each with the slot's declared value type (the type the
//! runtime's typed writers store), `socket`/`client` the argument; the
//! optional keys are own but not definite. Each test is red without the
//! declaration (`returns(born(INCOMING_MESSAGE, ..))`).
use super::*;

fn show(pf: &ProgramFacts, keys: &[&str]) {
    for k in keys {
        for s in pf.sites.iter().filter(|s| s.key == *k) {
            eprintln!(
                "HTTP2 site .{k} @{} top={} recv={:?} prims={:#x}",
                s.byte_offset, s.top, s.receivers, s.receiver_prims
            );
        }
    }
}

const F1: &str = r#"
    import * as http from "node:http";
    class Sock { tag = 1; }
    const req = new http.IncomingMessage(new Sock() as any);
    console.log(req.url.length, req.method?.length, req.rawHeaders.length);
    console.log((req.socket as any).tag, req.httpVersionMajor);
    export const keep = 1;
"#;

/// F1: the reads of the layout's keys are their declared types: `url` a
/// string (its `length` is a string's), `rawHeaders` an Array, `socket` the
/// constructor's argument; none is unknown.
#[test]
fn incoming_message_keys_have_their_slot_types() {
    let pf = facts(F1);
    show(
        &pf,
        &[
            "url",
            "method",
            "rawHeaders",
            "length",
            "socket",
            "tag",
            "httpVersionMajor",
        ],
    );
    for k in [
        "url",
        "method",
        "rawHeaders",
        "socket",
        "httpVersionMajor",
        "tag",
    ] {
        assert!(!site(&pf, k).top, "{k} is unknown\n{}", pf.dump_text());
    }
    // `url.length`: the receiver is a string and nothing else.
    let url_len = pf
        .sites
        .iter()
        .filter(|s| s.key == "length")
        .min_by_key(|s| s.byte_offset)
        .expect("url.length");
    assert!(
        !url_len.top && url_len.receivers == ["primitive:string"],
        "{}",
        pf.dump_text()
    );
    // `socket.tag`: the argument's class.
    assert!(
        site(&pf, "tag")
            .receivers
            .iter()
            .any(|r| r.contains("Sock")),
        "{}",
        pf.dump_text()
    );
}

const F2: &str = r#"
    import * as http from "node:http";
    const req = new http.IncomingMessage(null as any);
    const a = req._readableState;
    const b = (req as any)._eventsCount;
    console.log(a, b);
    export const keep = 1;
"#;

/// F2: an optional key (`_eventsCount`, the first listener's) is no
/// definite birth key: its read may find the prototype chain; a definite one
/// (`_readableState`) is own. Neither read is unknown.
#[test]
fn incoming_message_optional_keys_are_not_definite() {
    let pf = facts(F2);
    show(&pf, &["_readableState", "_eventsCount"]);
    assert!(!site(&pf, "_readableState").top, "{}", pf.dump_text());
    let text = pf.dump_text();
    assert!(!site(&pf, "_eventsCount").top, "{text}");
}

const F3: &str = r#"
    import * as http from "node:http";
    const req = new http.IncomingMessage(null as any);
    const res = new http.ServerResponse(req);
    const r = res as any;
    console.log(res.statusCode, r._header, res.finished, r.outputData.length);
    console.log(res.req === req, r._contentLength, r._trailer.length);
    r._onPendingData();
    export const keep = 1;
"#;

/// F3 (HTTP4 S1c): `new http.ServerResponse(req)` is born on SERVER_RESPONSE:
/// its keys read their declared types (every value the runtime stores in
/// them), `req` the argument, `outputData` an Array, `_trailer` a string,
/// `_onPendingData` the runtime's `nop`; none is unknown. Red without the
/// declaration above `js_node_http_server_response_standalone_new`.
#[test]
fn server_response_keys_have_their_slot_types() {
    let pf = facts(F3);
    let keys = [
        "statusCode",
        "_header",
        "finished",
        "outputData",
        "req",
        "_contentLength",
        "_trailer",
        "_onPendingData",
    ];
    show(&pf, &keys);
    for k in keys {
        assert!(!site(&pf, k).top, "{k} is unknown\n{}", pf.dump_text());
    }
    // `_trailer.length`: the receiver is a string and nothing else.
    let trailer_len = pf
        .sites
        .iter()
        .filter(|s| s.key == "length")
        .max_by_key(|s| s.byte_offset)
        .expect("_trailer.length");
    assert!(
        !trailer_len.top && trailer_len.receivers == ["primitive:string"],
        "{}",
        pf.dump_text()
    );
}

#[test]
fn http_capture_birth_copies_a_symbol_property_from_the_live_emitter_prototype() {
    let pf = facts(
        r#"
        import { EventEmitter } from "node:events";
        import { IncomingMessage } from "node:http";
        class CaptureValue { captureMark = 1; }
        class StringValue { captureMark = 2; }
        const key = Object.getOwnPropertySymbols(new EventEmitter())[1];
        const prototype = EventEmitter.prototype as any;
        prototype[key] = new CaptureValue();
        prototype["@runtime:kCapture"] = new StringValue();
        const req: any = new IncomingMessage(null as any);
        console.log(req[key].captureMark);
        export const keep = 1;
    "#,
    );
    let mark = site(&pf, "captureMark");
    assert!(!mark.top, "{mark:?}");
    assert!(
        mark.receivers.iter().any(|r| r.contains("CaptureValue")),
        "{mark:?}"
    );
    assert!(
        !mark.receivers.iter().any(|r| r.contains("StringValue")),
        "{mark:?}"
    );
}

/// A listener store reaches the object the program placed in the emitter,
/// including a request whose own socket slot was born with undefined.
#[test]
fn listener_store_joins_the_selected_request_socket() {
    for (store, expect_listener) in [
        ("req.socket = cb;", true),
        ("ee._events = req; ee.on('socket', cb);", true),
        ("ee.on('socket', cb);", false),
    ] {
        let src = format!(
            r#"
            import * as http from "node:http";
            import * as events from "node:events";
            const req: any = new http.IncomingMessage(undefined as any);
            const ee: any = new events.EventEmitter();
            function cb() {{}}
            {store}
            req.socket.listenerMark;
        "#
        );
        let pf = facts_with(
            &src,
            FactsConfig {
                explain: true,
                ..Default::default()
            },
        );
        let mark = site(&pf, "listenerMark");
        assert!(!mark.top, "{store}: {mark:?}");
        assert_eq!(
            mark.receivers.iter().any(|r| r.contains("cb")),
            expect_listener,
            "{store}: {:?}",
            mark.receivers
        );
    }
}
