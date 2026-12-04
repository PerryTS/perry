//! An HTTP server's extensible shape and its listening callback.
use super::*;

#[test]
fn http_server_stores_keep_the_program_object_known() {
    let pf = facts(r#"
        import * as http from "node:http";
        class Payload { value = 0; }
        const obj = new Payload();
        const server: any = http.createServer();
        server.headersTimeout = 20000;
        server.custom = obj;
        obj.value = 7;
        console.log(server.custom.value);
    "#);
    let at = pf.sites.iter().filter(|s| s.key == "value" && s.access.is_store())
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
    let pf = facts(r#"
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
    "#);
    let result = tmpl(&pf, "Result");
    let tag = &field(result, "tag").kind;
    assert!(!tag.top && tag.objs.iter().any(|o| o.ends_with(":Marker")), "{tag:?}");
    let arg = &field(result, "arg").kind;
    assert!(!arg.top && arg.objs.is_empty(), "{arg:?}");
    assert_eq!(arg.prims, crate::model::prim::UNDEF, "{arg:?}");
}

#[test]
fn listen_registers_only_a_final_callable_through_the_receiver() {
    let pf = facts(r#"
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
    "#);
    let result = tmpl(&pf, "Result");
    let receiver = &field(result, "receiver").kind;
    assert!(!receiver.top && receiver.objs.iter().any(|o| o.ends_with(":ReceiverMarker")), "{receiver:?}");
    let first = &field(result, "first").kind;
    assert!(!first.top && first.objs.len() == 1 && first.objs[0].ends_with(":Last"), "{first:?}");
}

#[test]
fn listen_without_a_callable_skips_the_once_getter() {
    let pf = facts(r#"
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
    "#);
    let read = &field(tmpl(&pf, "Result"), "read").kind;
    assert!(!read.top && read.objs.is_empty() && read.prims == crate::model::prim::UNDEF, "{read:?}");
}
