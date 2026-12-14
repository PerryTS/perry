//! STDOUT-CHAIN: `process.stdout` / `process.stderr` are one of the runtime's
//! two layouts (os_process_streams_build.rs `build_stream_object_with_write`:
//! the realm's `process.stdout` birth on `process.stdio.<prototype>` when the
//! fd is no TTY, the TTY write stream on the declared
//! `node:tty.WriteStream.prototype` chain when it is).
//! A key neither holds reads `undefined` and a call of it throws (no unknown
//! value; pino lib/levels.js `if (typeof stream.flushSync === "function")`);
//! a key one layout holds reads its value or `undefined`.
//! `PERRY_FACTS_STDOUTCHAIN=0`: off (an undescribed chain: unknown).
use super::*;
use crate::model::prim;

const SRC: &str = r#"class R { a: any; b: any; c: any; d: any; constructor(a: any, b: any, c: any, d: any) { this.a = a; this.b = b; this.c = c; this.d = d; } }
const s: any = process.stdout;
const e: any = process.stderr;
let c: any = 1;
if (typeof s.flushSync === "function") { c = s.flushSync(); }
let d: any = 2;
try { d = e.flushSync(); } catch (err) { d = 3; }
const r = new R(s.flushSync, e.flushSync, c, d);
console.log(r.a, r.b, r.c, r.d);
class T { tty: any; cols: any; constructor(tty: any, cols: any) { this.tty = tty; this.cols = cols; } }
const q = new T(s.isTTY, e.columns);
console.log(q.tty, q.cols);
"#;

#[test]
fn absent_stream_member_reads_undefined_and_its_call_throws() {
    let pf = facts(SRC);
    for f in ["a", "b"] {
        let v = field(tmpl(&pf, "R"), f).kind.clone();
        assert!(
            !v.top && v.funcs == 0 && v.objs.is_empty() && v.builtin_objs == 0,
            "{f}: {v:?}"
        );
        assert_eq!(v.prims, prim::UNDEF, "{f}: {v:?}");
    }
    for f in ["c", "d"] {
        let v = field(tmpl(&pf, "R"), f).kind.clone();
        assert!(
            !v.top && v.funcs == 0 && v.objs.is_empty() && v.prims == prim::NUM,
            "{f}: {v:?}"
        );
    }
}

#[test]
fn a_key_of_one_layout_reads_its_value_or_undefined() {
    let pf = facts(SRC);
    let tty = field(tmpl(&pf, "T"), "tty").kind.clone();
    assert!(
        !tty.top && tty.prims & prim::UNDEF != 0 && tty.prims & prim::TRUE != 0,
        "{tty:?}"
    );
    let cols = field(tmpl(&pf, "T"), "cols").kind.clone();
    assert!(
        !cols.top && cols.prims == prim::UNDEF | prim::NUM,
        "{cols:?}"
    );
}
