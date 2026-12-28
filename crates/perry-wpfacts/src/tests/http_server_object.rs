//! An HTTP server's extensible shape and its listening callback.
use super::*;

#[test]
fn http_server_stores_keep_the_program_object_known() {
    let pf = facts(
        r#"
        import * as http from "node:http";
        class Payload { value = 0; }
        const obj = new Payload();
        const server: any = http.createServer();
        server.headersTimeout = 20000;
        server.custom = obj;
        obj.value = 7;
        console.log(server.custom.value);
    "#,
    );
    let at = pf
        .sites
        .iter()
        .filter(|s| s.key == "value" && s.access.is_store())
        .max_by_key(|site| site.byte_offset)
        .expect("store on the payload");
    assert!(matches!(at.verdict, crate::Verdict::T0Mono), "{at:?}");
    assert!(at.fixed_shape && !at.top, "{at:?}");
    assert_eq!(at.receivers, ["t.ts:Payload"], "{at:?}");
    let custom = site(&pf, "custom");
    assert!(!custom.top && !custom.receivers.is_empty(), "{custom:?}");
}

#[test]
fn listen_calls_the_callback_on_its_server_with_zero_arguments() {
    let pf = facts(
        r#"
        import * as http from "node:http";
        class Result { tag: any; arg: any; }
        class Marker { value = 1; }
        const result = new Result();
        const server: any = http.createServer();
        server.marker = new Marker();
        server.listen(0, "127.0.0.1", function (this: any, first: any) {
            result.tag = this.marker;
            result.arg = first;
        });
        console.log(result.tag, result.arg);
    "#,
    );
    let result = tmpl(&pf, "Result");
    let tag = &field(result, "tag").kind;
    assert!(
        !tag.top && tag.objs.iter().any(|o| o.ends_with(":Marker")),
        "{tag:?}"
    );
    let arg = &field(result, "arg").kind;
    assert!(!arg.top && arg.objs.is_empty(), "{arg:?}");
    assert_eq!(arg.prims, crate::model::prim::UNDEF, "{arg:?}");
}

#[test]
fn listen_registers_only_a_final_callable_through_the_receiver() {
    let pf = facts(
        r#"
        import * as http from "node:http";
        class Result { receiver: any; first: any; }
        class ReceiverMarker {}
        class Earlier {}
        class Last {}
        const out = new Result();
        const server: any = http.createServer();
        server.marker = new ReceiverMarker();
        server.once = function (this: any, event: any, listener: any) {
            out.receiver = this.marker;
            listener();
        };
        function earlier() { out.first = new Earlier(); }
        function last() { out.first = new Last(); }
        server.listen(...[earlier, 0], last);
        server.listen(...[earlier, last]);
        server.listen(earlier, 0);
        console.log(out.receiver, out.first);
    "#,
    );
    let result = tmpl(&pf, "Result");
    let receiver = &field(result, "receiver").kind;
    assert!(
        !receiver.top && receiver.objs.iter().any(|o| o.ends_with(":ReceiverMarker")),
        "{receiver:?}"
    );
    let first = &field(result, "first").kind;
    assert!(
        !first.top && first.objs.len() == 1 && first.objs[0].ends_with(":Last"),
        "{first:?}"
    );
}

#[test]
fn listen_without_a_callable_skips_the_once_getter() {
    let pf = facts(
        r#"
        import * as http from "node:http";
        class Result { read: any; }
        class Read {}
        const result = new Result();
        const server: any = http.createServer();
        Object.defineProperty(server, "once", { get() {
            result.read = new Read();
            return function () {};
        } });
        server.listen(0);
        console.log(result.read);
    "#,
    );
    let read = &field(tmpl(&pf, "Result"), "read").kind;
    assert!(
        !read.top && read.objs.is_empty() && read.prims == crate::model::prim::UNDEF,
        "{read:?}"
    );
}

/// A driver failure while closing reaches the server's `error` listener with
/// the error's own `code`, `errno` and `syscall` (perry-ext-net
/// payload_socket.rs `error`).
#[test]
fn a_failed_close_reports_the_error_fields() {
    for make in ["http.createServer()", "net.createServer()"] {
        let pf = facts(&format!(
            r#"
            import * as http from "node:http";
            import * as net from "node:net";
            class Result {{ code: any; errno: any; syscall: any; }}
            const result = new Result();
            const server: any = {make};
            server.on("error", function (e: any) {{
                result.code = e.code;
                result.errno = e.errno;
                result.syscall = e.syscall;
            }});
            server.close();
            console.log(result.code, result.errno, result.syscall);
        "#
        ));
        let result = tmpl(&pf, "Result");
        for (key, prim) in [
            ("code", crate::model::prim::STR),
            ("errno", crate::model::prim::NUM),
            ("syscall", crate::model::prim::STR),
        ] {
            let kind = &field(result, key).kind;
            assert!(kind.top || kind.prims & prim != 0, "{make} {key}: {kind:?}");
        }
    }
}

#[test]
fn server_callback_receivers() {
    for call in ["server.listen(0, cb);", "server.close(cb);"] {
        let pf = facts(&format!(
            r#"
            import * as http from "node:http";
            class Marker {{ value = 1; }}
            class Result {{ first: any = 0; receiver: any = 0; }}
            const result = new Result();
            const server: any = http.createServer();
            server.marker = new Marker();
            function cb(this: any, first: any) {{
                result.receiver = this;
                console.log(this.marker);
                result.first = first;
            }}
            {call}
            console.log(result.first, result.receiver);
        "#
        ));
        let read = pf
            .sites
            .iter()
            .find(|s| s.key == "marker" && !s.access.is_store())
            .expect("read in the callback");
        let on = |name: &str| read.receivers.iter().any(|r| r.contains(name));
        assert!(
            !read.top
                && read.receivers.len() == 1
                && on("node:http.Server.prototype")
                && !on("node:https.Server.prototype"),
            "{call} {read:?}"
        );
        let result = tmpl(&pf, "Result");
        let receiver = &field(result, "receiver").kind;
        let undefined = crate::model::prim::UNDEF;
        assert!(!receiver.top, "{call} {receiver:?}");
        assert_eq!(
            receiver.prims & undefined != 0,
            call == "server.close(cb);",
            "{call} {receiver:?}"
        );
        let first = &field(result, "first").kind;
        assert!(
            !first.top && first.prims & crate::model::prim::UNDEF != 0,
            "{call} {first:?}"
        );
    }
}

/// Callback effects preserve independent field proofs.
#[test]
fn a_net_server_callback_keeps_its_proven_fields() {
    for call in ["server.listen(0, cb);", "server.close(cb);"] {
        let pf = facts(&format!(
            r#"
            import * as net from "node:net";
            class Payload {{ value = 0; }}
            const obj = new Payload();
            const server: any = net.createServer();
            function cb() {{ obj.value = 7; }}
            {call}
            console.log(obj.value);
        "#
        ));
        let at = pf
            .sites
            .iter()
            .filter(|s| s.key == "value" && s.access.is_store())
            .max_by_key(|site| site.byte_offset)
            .expect("store in the callback");
        assert!(
            matches!(at.verdict, crate::Verdict::T0Mono),
            "{call} {at:?}"
        );
        assert!(at.fixed_shape && !at.top, "{call} {at:?}");
    }
}

/// S5 F9: the runtime emits 'request' through the server's own `emit` with
/// the request node constructs from the server's IncomingMessage slot and
/// the response it constructs with that request: the handler gets both,
/// with `this` = the server, and no unknown value.
#[test]
#[ignore = "open: a wider answer than the exact one, sound: createServer calls writeContinue, writeHead and end of the response, whose realm declarations give no effects, so the response escapes"]
fn create_server_handler_gets_the_constructed_request_and_response() {
    let pf = facts(
        r#"
        import * as http from "node:http";
        class Result { method: any; url: any; status: any; tag: any; same: any; req: any; }
        class Marker { value = 1; }
        const result = new Result();
        const server: any = http.createServer(function (this: any, req: any, res: any) {
            result.method = req.method;
            result.url = req.url;
            result.status = res.statusCode;
            result.tag = this.marker;
            result.same = res.req === req;
            result.req = res.req;
        });
        server.marker = new Marker();
        console.log(result.method, result.url, result.status, result.tag, result.same);
    "#,
    );
    let result = tmpl(&pf, "Result");
    for key in ["method", "url"] {
        let k = &field(result, key).kind;
        assert!(
            !k.top && k.objs.is_empty() && k.prims & crate::model::prim::STR != 0,
            "{key}: {k:?}"
        );
    }
    let status = &field(result, "status").kind;
    assert!(
        !status.top && status.objs.is_empty() && status.prims & crate::model::prim::NUM != 0,
        "{status:?}"
    );
    let tag = &field(result, "tag").kind;
    assert!(
        !tag.top && tag.objs.iter().any(|o| o.ends_with(":Marker")),
        "{tag:?}"
    );
    let req = &field(result, "req").kind;
    assert!(
        !req.top && (!req.objs.is_empty() || req.builtin_objs > 0),
        "{req:?}"
    );
}

/// S5 F5: the server's IncomingMessage option class is constructed (its
/// constructor runs), as node's `new server[kIncomingMessage](socket)`.
#[test]
#[ignore = "open: a wider answer than the exact one, sound: createServer calls writeContinue, writeHead and end of the response, whose realm declarations give no effects, so the response escapes"]
fn create_server_constructs_the_incoming_message_option_class() {
    let pf = facts(
        r#"
        import * as http from "node:http";
        class Result { mine: any; url: any; }
        const result = new Result();
        class Req extends http.IncomingMessage {
            mine: any;
            constructor(socket: any) { super(socket); this.mine = 1; }
        }
        http.createServer({ IncomingMessage: Req }, (req: any) => {
            result.mine = req.mine;
            result.url = req.url;
        });
        console.log(result.mine, result.url);
    "#,
    );
    let result = tmpl(&pf, "Result");
    let mine = &field(result, "mine").kind;
    assert!(
        !mine.top && mine.prims & crate::model::prim::NUM != 0,
        "{mine:?}"
    );
    let url = &field(result, "url").kind;
    assert!(
        !url.top && url.prims & crate::model::prim::STR != 0,
        "{url:?}"
    );
}

/// S5 F11: a program `emit` on the server is what the runtime calls.
#[test]
fn create_server_requests_reach_a_program_emit() {
    let pf = facts(
        r#"
        import * as http from "node:http";
        class Result { event: any; req: any; }
        const result = new Result();
        const server: any = http.createServer();
        server.emit = function (event: any, req: any) {
            result.event = event;
            result.req = req;
            return true;
        };
        console.log(result.event, result.req);
    "#,
    );
    let result = tmpl(&pf, "Result");
    let event = &field(result, "event").kind;
    assert!(
        !event.top && event.prims & crate::model::prim::STR != 0,
        "{event:?}"
    );
    let req = &field(result, "req").kind;
    assert!(
        !req.top && (!req.objs.is_empty() || req.builtin_objs > 0),
        "{req:?}"
    );
}

/// S5 F5 base: the option class constructed by the program runs its
/// constructor chain through the realm constructor (super) and keeps its
/// own writes.
#[test]
fn program_new_of_an_incoming_message_subclass_keeps_its_fields() {
    let pf = facts(
        r#"
        import * as http from "node:http";
        import * as net from "node:net";
        class Result { mine: any; }
        const result = new Result();
        class Req extends http.IncomingMessage {
            mine: any;
            constructor(socket: any) { super(socket); this.mine = 1; }
        }
        const r = new Req(new net.Socket());
        result.mine = r.mine;
        console.log(result.mine);
    "#,
    );
    let result = tmpl(&pf, "Result");
    let mine = &field(result, "mine").kind;
    assert!(
        !mine.top && mine.prims & crate::model::prim::NUM != 0,
        "{mine:?}"
    );
}

/// S5 F12: `req.headers` is the getter's lazily made dictionary
/// (`_addHeaderLine` fills it), never unknown; the response the runtime
/// constructs reads it (`req.headers.te`) without a ⊤.
#[test]
#[ignore = "open: a wider answer than the exact one, sound: createServer calls writeContinue, writeHead and end of the response, whose realm declarations give no effects, so the response escapes"]
fn create_server_request_headers_are_the_getter_dictionary() {
    let pf = facts(
        r#"
        import * as http from "node:http";
        class Result { headers: any; agent: any; }
        const result = new Result();
        http.createServer((req: any, res: any) => {
            result.headers = req.headers;
            result.agent = req.headers["user-agent"];
        });
        console.log(result.headers, result.agent);
    "#,
    );
    let result = tmpl(&pf, "Result");
    let headers = &field(result, "headers").kind;
    assert!(
        !headers.top && headers.builtin_objs + headers.objs.len() > 0,
        "{headers:?}"
    );
    let agent = &field(result, "agent").kind;
    assert!(
        !agent.top && agent.prims & crate::model::prim::STR != 0,
        "{agent:?}"
    );
}

/// The members `node:net` and `node:http` install on `net.Server.prototype`
/// and `http.Server.prototype` are declared: a read of each finds a value,
/// never only the `undefined` of an absent key, and a call of `address()`
/// returns. Absent, `addr` held nothing, so a binding that also held an
/// `undefined` was proven nullish-or-Boolean and an object tested falsy.
#[test]
fn http_server_prototype_members_are_present() {
    let pf = facts(
        r#"
        import * as http from "node:http";
        class Result {
            addr: any; closed: any; listening: any; close: any; connections: any;
            closeAll: any; closeIdle: any; setTimeout: any; ref: any; unref: any;
        }
        const result = new Result();
        const server = http.createServer();
        result.addr = server.address();
        result.listening = server.listening;
        result.close = server.close;
        result.connections = server.getConnections;
        result.closeAll = server.closeAllConnections;
        result.closeIdle = server.closeIdleConnections;
        result.setTimeout = server.setTimeout;
        result.ref = server.ref;
        result.unref = server.unref;
        result.closed = server.close();
        console.log(result);
    "#,
    );
    let result = tmpl(&pf, "Result");
    for key in [
        "addr",
        "closed",
        "listening",
        "close",
        "connections",
        "closeAll",
        "closeIdle",
        "setTimeout",
        "ref",
        "unref",
    ] {
        let k = &field(result, key).kind;
        assert!(
            k.top
                || !k.objs.is_empty()
                || k.funcs + k.builtin_objs > 0
                || k.prims & !crate::model::prim::UNDEF != 0,
            "{key} reads absent: {k:?}"
        );
    }
}
