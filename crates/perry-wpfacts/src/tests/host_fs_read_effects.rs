//! The file contents `fs.readFileSync(path)` returns are a Buffer (HOST
//! slice F part 2): its `toString` is the method call on the buffer
//! (`perry_hir::folded_call::fs_receiver_dispatch`), whose effects the
//! runtime declares at `Buffer.prototype.toString`: each argument goes
//! through ToPrimitive (node's `encoding += ""`, the start/end compares),
//! and the result is a string.
use super::*;
use crate::model::prim;

/// Main: the result of `buffer.toString(..)` was ⊤ (an opaque native), so
/// every read on it was unknown (TypeScript `sys.ts` `readFile`).
#[test]
fn read_file_text_is_a_string() {
    let pf = facts(
        r#"
        function h1(v: any) { return v.q1; }
        function h2(v: any) { return v.q2; }
        function readFile(f: string) {
            const _fs: typeof import("fs") = require("fs");
            let buffer: Buffer;
            try { buffer = _fs.readFileSync(f); } catch { return undefined; }
            let len = buffer.length;
            if (len >= 2 && buffer[0] === 0xfe && buffer[1] === 0xff) {
                return h1(buffer.toString("utf16le", 2));
            }
            return h2(buffer.toString("utf8"));
        }
        console.log(readFile(process.argv[1]));
    "#,
    );
    for key in ["q1", "q2"] {
        assert!(!site(&pf, key).top, "{key}\n{}", pf.dump_text());
    }
}

/// Main: a program object passed as the encoding escaped ("argument of
/// native module fs.toString"). It is coerced (ToPrimitive runs its
/// `toString`, whose store is seen) and handed to no one.
#[test]
fn encoding_object_is_coerced_not_escaped() {
    let pf = facts(
        r#"
        class P {
            x: any;
            constructor(x: number) { this.x = x; }
            toString() { this.x = "s"; return "utf8"; }
        }
        const p = new P(1);
        function readFile(f: string) {
            const _fs: typeof import("fs") = require("fs");
            let buffer: Buffer;
            try { buffer = _fs.readFileSync(f); } catch { return undefined; }
            return buffer.toString(p as any);
        }
        console.log(readFile(process.argv[1]));
        console.log(p.x);
    "#,
    );
    let t = tmpl(&pf, "P");
    assert!(t.escape.is_none(), "{}", pf.dump_text());
    assert!(!field(t, "x").readonly, "{}", pf.dump_text());
}

/// Named control: an own `toString` of the buffer is what the call runs
/// (as the runtime's dispatch does): it receives the argument.
#[test]
fn own_to_string_of_the_buffer_runs() {
    let pf = facts(
        r#"
        class H { v: any; constructor() { this.v = 0; } }
        class O { k: number; constructor() { this.k = 1; } }
        const holder = new H();
        function readFile(f: string) {
            const _fs: typeof import("fs") = require("fs");
            let buffer: any;
            try { buffer = _fs.readFileSync(f); } catch { return undefined; }
            buffer.toString = (e: any) => { holder.v = e; return "x"; };
            return buffer.toString(new O());
        }
        console.log(readFile(process.argv[1]));
        console.log(holder.v);
    "#,
    );
    let v = field(tmpl(&pf, "H"), "v");
    assert!(
        v.kind.top || v.kind.objs.iter().any(|o| o.ends_with(":O")),
        "{}",
        pf.dump_text()
    );
}

/// Named control: a program store to `Buffer.prototype.toString` is never
/// proven away: the call's result is not a string only.
#[test]
fn stored_prototype_to_string_is_seen() {
    let pf = facts(
        r#"
        function g(v: any) { return v.k; }
        (Buffer.prototype as any).toString = function () { return { k: 1 }; };
        function readFile(f: string) {
            const _fs: typeof import("fs") = require("fs");
            let buffer: Buffer;
            try { buffer = _fs.readFileSync(f); } catch { return undefined; }
            return g(buffer.toString("utf8"));
        }
        console.log(readFile(process.argv[1]));
    "#,
    );
    let s = site(&pf, "k");
    assert!(s.top || !s.receivers.is_empty(), "{}", pf.dump_text());
}

/// A call on a nullish receiver throws a TypeError before it runs anything
/// (ECMA-262 13.3.6.1, 7.3.2 GetV): the call that returns gives what
/// `Buffer.prototype.toString` gives, a string and nothing else.
#[test]
fn nullish_receiver_throws_and_adds_no_value() {
    let pf = facts(
        r#"
        function g1(v: any) { return v.q1; }
        function g2(v: any) { return v.q2; }
        function readA(f: string) {
            const _fs: typeof import("fs") = require("fs");
            let buffer: Buffer;
            try { buffer = _fs.readFileSync(f); } catch { return undefined; }
            if (f.length > 3) buffer = undefined as any;
            return g1(buffer.toString("utf8"));
        }
        function readB(f: string) {
            const _fs: typeof import("fs") = require("fs");
            let buffer: Buffer = undefined as any;
            if (f.length > 3) buffer = _fs.readFileSync(f);
            return g2(buffer.toString("utf8"));
        }
        console.log(readA(process.argv[1]), readB(process.argv[1]));
    "#,
    );
    for k in ["q1", "q2"] {
        let s = site(&pf, k);
        assert!(
            !s.top && s.receiver_prims == prim::STR,
            "{k}\n{}",
            pf.dump_text()
        );
    }
}

/// skelpo `src/main.ts:32`: the result of `fs.readFileSync(p, "utf8")` was
/// ⊤ (node:fs.readFileSync had no declared effects). The runtime declares
/// them at `js_fs_read_file_dispatch`: a string for an encoding, a Buffer
/// otherwise, and no call into program code.
#[test]
fn read_file_sync_result_is_declared() {
    let pf = facts(
        r#"
        import * as fs from "fs";
        function h1(v: any) { return v.q1; }
        function h2(v: any) { return v.q2; }
        function h3(v: any) { return v.q3; }
        const lines = fs.readFileSync(".env", "utf8").split("\n");
        console.log(h1(lines));
        console.log(h2(fs.readFileSync(".env")));
        console.log(h3(fs.readFileSync(".env", { encoding: "utf8", flag: "r" })));
    "#,
    );
    for key in ["q1", "q2", "q3"] {
        assert!(!site(&pf, key).top, "{key}\n{}", pf.dump_text());
    }
}

/// The siblings whose result is a string for an encoding and a Buffer
/// otherwise (`readlinkSync`, `mkdtempSync`, as `realpathSync`) declare it
/// the same way.
#[test]
fn readlink_and_mkdtemp_results_are_declared() {
    let pf = facts(
        r#"
        import * as fs from "fs";
        function h1(v: any) { return v.q1; }
        function h2(v: any) { return v.q2; }
        console.log(h1(fs.readlinkSync("/tmp/l")));
        console.log(h2(fs.mkdtempSync("/tmp/x-", "utf8")));
    "#,
    );
    for key in ["q1", "q2"] {
        assert!(!site(&pf, key).top, "{key}\n{}", pf.dump_text());
    }
}

/// chess `pkg/web/src/browser.ts:34`: `readFileSync(p, "utf8")` returns a
/// string only (node getOptions: a string is the encoding), so `.slice`
/// on it is String.prototype.slice, no Buffer. No second argument returns
/// a Buffer only. node: `string string object`.
#[test]
fn an_encoding_literal_picks_the_string_result() {
    let pf = facts(
        r#"
        import { readFileSync } from "node:fs";
        import * as fs from "fs";
        function h1(v: any) { return v.q1; }
        function h2(v: any) { return v.q2; }
        function h3(v: any) { return v.q3; }
        console.log(h1(readFileSync("/etc/hostname", "utf8")));
        console.log(h2(fs.readFileSync("/etc/hostname", "latin1")));
        console.log(h3(fs.readFileSync("/etc/hostname")));
    "#,
    );
    for key in ["q1", "q2"] {
        let s = site(&pf, key);
        assert!(
            !s.top && s.receivers == ["primitive:string"],
            "{key} {:?}\n{}",
            s.receivers,
            pf.dump_text()
        );
    }
    let s = site(&pf, "q3");
    assert!(
        !s.top && s.receivers.len() == 1 && s.receivers[0].contains("Buffer"),
        "q3 {:?}\n{}",
        s.receivers,
        pf.dump_text()
    );
}

/// A path has the default encoding `utf8` (node lib/fs.js): without a second
/// argument it is a string, for `"buffer"` a Buffer. node:
/// `string string string object object object`.
#[test]
fn a_path_result_without_an_encoding_is_a_string() {
    let pf = facts(
        r#"
        import * as fs from "node:fs";
        function h1(v: any) { return v.q1; }
        function h2(v: any) { return v.q2; }
        function h3(v: any) { return v.q3; }
        function b1(v: any) { return v.p1; }
        function b2(v: any) { return v.p2; }
        function b3(v: any) { return v.p3; }
        console.log(h1(fs.readlinkSync("/tmp/l")));
        console.log(h2(fs.mkdtempSync("/tmp/x-")));
        console.log(h3(fs.realpathSync("/tmp")));
        console.log(b1(fs.readlinkSync("/tmp/l", "buffer")));
        console.log(b2(fs.mkdtempSync("/tmp/x-", "buffer")));
        console.log(b3(fs.realpathSync("/tmp", "buffer")));
    "#,
    );
    for key in ["q1", "q2", "q3"] {
        let s = site(&pf, key);
        assert!(
            !s.top && s.receivers == ["primitive:string"],
            "{key} {:?}",
            s.receivers
        );
    }
    for key in ["p1", "p2", "p3"] {
        let s = site(&pf, key);
        assert!(
            !s.top && s.receivers.len() == 1 && s.receivers[0].contains("Buffer"),
            "{key} {:?}",
            s.receivers
        );
    }
}
