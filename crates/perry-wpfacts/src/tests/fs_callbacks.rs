//! CASCADE15 rule FSCB: the async `node:fs` callback forms are declared at
//! their bodies (perry-runtime `fs/callbacks.rs`): the callback, at every
//! position the body takes it from, runs from a later task with
//! `(runtime_error)` / `(runtime_error, undefined)` or `(null[, value])`.
//! `runtime_error` is the one runtime-made Error (own `errno`, `code`,
//! `syscall`, `path`, `dest` are primitives). sonic-boom's
//! `fs.mkdir(dir, { recursive: true }, cb)` was the undeclared native's ⊤.

use super::*;

fn stop_blocks(src: &str) -> Vec<String> {
    let ast = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&ast, "t", "t.ts").expect("lowers");
    let mut cfg = FactsConfig::default();
    cfg.max_work.get_or_insert(50_000_000);
    crate::topstop::capture_on();
    let _ = compute(&[("t.ts".to_string(), &hir)], &cfg);
    crate::topstop::take_captured()
}

/// sonic-boom's open sequence: mkdir with options, then open with flags and
/// mode; the error's `code` is read and compared.
const SONIC: &str = "import * as fs from \"fs\";\n\
class P { x: any; constructor(x: number) { this.x = x; } }\n\
const p = new P(1);\n\
function opened(err: any, fd: any) {\n\
  if (err) { if (err.code === \"EAGAIN\") { p.x = \"again\"; } console.log(err.syscall, err.errno); return; }\n\
  console.log(fd.toFixed(0));\n\
}\n\
fs.mkdir(\"/tmp/cascade15-dir\", { recursive: true }, (err: any) => {\n\
  if (err) { console.log(err.code); return; }\n\
  fs.open(\"/tmp/cascade15-dir/f\", \"a\", 0o666, opened);\n\
});\n";

/// No unknown value: the natives are declared and their callbacks called.
#[test]
fn sonic_boom_open_sequence_creates_no_unknown_value() {
    let stops = stop_blocks(SONIC);
    assert!(stops.is_empty(), "{stops:#?}");
}

/// `err.code` reads the runtime Error (a primitive, not an absent key): the
/// `EAGAIN` branch store reaches `p.x`, and the read is proven.
#[test]
fn the_error_code_is_the_runtime_errors_own_primitive() {
    let pf = facts(SONIC);
    let code = pf
        .sites
        .iter()
        .filter(|s| s.key == "code")
        .collect::<Vec<_>>();
    assert!(!code.is_empty(), "{}", pf.dump_text());
    for s in code {
        assert!(!s.top, "{}", pf.dump_text());
        assert!(
            s.receivers.iter().any(|r| r.contains("runtime:Error")),
            "{:?}\n{}",
            s.receivers,
            pf.dump_text()
        );
    }
    assert!(!field(tmpl(&pf, "P"), "x").readonly, "{}", pf.dump_text());
    assert!(!site(&pf, "toFixed").top, "{}", pf.dump_text());
}

/// fs.stat / fs.fstat hand the declared Stats record: its fields and
/// predicates are known.
#[test]
fn stat_callback_value_is_the_stats_record() {
    let pf = facts(
        r#"
        import * as fs from "fs";
        fs.stat("/tmp", (e: any, st: any) => { if (st) console.log(st.size + st.mtimeMs, st.isDirectory()); });
        fs.fstat(0, { bigint: false }, (e: any, st2: any) => { if (st2) console.log(st2.nlink); });
    "#,
    );
    for key in ["size", "mtimeMs", "isDirectory", "nlink"] {
        assert!(!site(&pf, key).top, "{key}\n{}", pf.dump_text());
    }
}

/// fs.write hands the written data back as the third argument, in each
/// arity form the runtime dispatches.
#[test]
fn write_callback_gets_the_data_back() {
    let pf = facts(
        r#"
        import * as fs from "fs";
        class B { m(): number { return 1; } }
        const b = new B();
        fs.write(1, b as any, (e: any, n: any, x: any) => { console.log(n, x.m()); });
        fs.write(1, b as any, "utf8" as any, (e: any, n: any, y: any) => { console.log(y.m()); });
    "#,
    );
    for s in pf.sites.iter().filter(|s| s.key == "m" && s.is_call) {
        assert_eq!(objects_of(&s.receivers).len(), 1, "{}", pf.dump_text());
        assert!(!s.top, "{}", pf.dump_text());
    }
}

/// Control: what the callback does to what it is handed is seen (a store
/// onto the runtime Error reaches its `code` read).
#[test]
fn the_callback_body_still_runs() {
    let pf = facts(
        r#"
        import * as fs from "fs";
        class P { x: any; constructor(x: number) { this.x = x; } }
        const p = new P(1);
        fs.close(1, (err: any) => { p.x = err; });
        console.log(p.x);
    "#,
    );
    assert!(!field(tmpl(&pf, "P"), "x").readonly, "{}", pf.dump_text());
}

/// `readFile`'s callback runs on node's `ReadFileContext` (#17706): its `this`
/// is unknown, so no test of it folds. `stat`'s is undefined.
#[test]
fn read_file_callback_receiver_is_an_object_the_program_does_not_know() {
    let receiver = |call: &str| {
        let pf = facts(&format!(
            "import * as fs from \"fs\";\n\
             class R {{ v: any; constructor(v: any) {{ this.v = v; }} }}\n\
             const r = new R(0);\n\
             fs.{call}function (this: any) {{ r.v = this; }});\n\
             console.log(r.v);\n"
        ));
        let v = field(tmpl(&pf, "R"), "v").kind.clone();
        (v.top, v.desc())
    };
    for call in ["readFile(\"/x\", ", "readFile(\"/x\", \"utf8\", "] {
        let (top, desc) = receiver(call);
        assert!(top, "{call}: {desc}");
    }
    // `symlink` calls back on its request object after a `type`.
    let (top, desc) = receiver("symlink(\"/x\", \"/y\", \"file\", ");
    assert!(top, "symlink with a type: {desc}");
    for call in ["stat(\"/x\", ", "symlink(\"/x\", \"/y\", "] {
        let (top, desc) = receiver(call);
        assert!(!top, "{call}: {desc}");
    }
}
