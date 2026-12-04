//! BUFCALL: a static of the realm's `Buffer` constructor called as a
//! function value. Feather PerryCode round 34 (workbench.js VSBuffer,
//! `return new VSBuffer(Buffer.allocUnsafe(byteLength))` behind `const
//! hasBuffer = typeof Buffer !== "undefined"`): under a native host
//! `Buffer` is a global reference, so the call is EvaluateCall's GetV then
//! Call (ECMA-262 13.3.6.1, 7.3.20) of `Buffer.allocUnsafe` with `Buffer` as
//! the this value. The callee read holds the static and `undefined` (an
//! absent key); a call of `undefined` throws a TypeError (7.3.14 Call step
//! 2) and hands nothing on. The static itself runs the model of the HIR's
//! by-name fold (`builtins::buffer_statics`) and reads no receiver:
//! `Buffer` reaches no unknown code, and no value is unknown.
use super::*;

fn first_tops(src: &str) -> Vec<String> {
    let ast = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&ast, "t", "t.ts").expect("lowers");
    let mut cfg = FactsConfig::default();
    cfg.max_work.get_or_insert(50_000_000);
    crate::topstop::capture_on();
    let _ = compute(&[("t.ts".to_string(), &hir)], &cfg);
    crate::topstop::take_captured()
}

fn clean(src: &str) {
    let blocks = first_tops(src);
    assert!(blocks.is_empty(), "{src}\n{}", blocks.join("\n"));
}

const H: &str = "class H { v: any = 0; }\nconst h = new H();\n";

/// The stop's shape: the VSBuffer guard and a member call on the value of
/// `Buffer` (a global reference under a native host; an alias here).
#[test]
fn bufcall_vsbuffer_guard_shape() {
    clean(&format!(
        "{H}const hasBuffer = typeof Buffer !== \"undefined\";\n\
         const B: any = Buffer;\n\
         class VSBuffer {{\n\
           buffer: any;\n\
           constructor(b: any) {{ this.buffer = b; }}\n\
           static alloc(n: number): VSBuffer {{\n\
             if (hasBuffer) {{ return new VSBuffer(B.allocUnsafe(n)); }}\n\
             return new VSBuffer(new Uint8Array(n));\n\
           }}\n\
         }}\n\
         h.v = VSBuffer.alloc(4).buffer;\n\
         console.log(h.v.length, h.v[0]);\n"
    ));
}

/// The result is the Buffer view the static births, never unknown: its
/// elements are Numbers.
#[test]
fn bufcall_result_is_a_buffer_view() {
    let pf = facts(&format!(
        "{H}const B: any = Buffer;\n\
         h.v = B.allocUnsafe(4);\n\
         console.log(h.v.length);\n"
    ));
    let v = field(tmpl(&pf, "H"), "v");
    assert!(!v.kind.top, "{}", pf.dump_text());
}

/// Every modelled static, called on the value of `Buffer` (an alias and
/// through `globalThis`), makes no unknown value.
#[test]
fn bufcall_statics_on_the_value() {
    for root in [
        "const B: any = Buffer;\n",
        "const B: any = (globalThis as any).Buffer;\n",
    ] {
        clean(&format!(
            "{root}const a: any = B.alloc(4, 1);\n\
             const u: any = B.allocUnsafe(4);\n\
             const s: any = B.allocUnsafeSlow(4);\n\
             const f: any = B.from(\"ab\", \"utf8\");\n\
             const g: any = B.from(new ArrayBuffer(8), 0, 4);\n\
             const o: any = B.of(1, 2);\n\
             const c: any = B.concat([a, u], 8);\n\
             const y: any = B.copyBytesFrom(new Uint8Array(4), 0, 2);\n\
             console.log(a.length, u.length, s.length, f.length, g.length, o.length, c.length, y.length,\n\
               B.byteLength(\"ab\"), B.isBuffer(a), B.isEncoding(\"utf8\"), B.compare(a, u));\n"
        ));
    }
}

/// A static read as a value and called with no receiver.
#[test]
fn bufcall_static_called_bare() {
    clean(
        "const f: any = Buffer.allocUnsafe;\n\
         const b: any = f(4);\n\
         console.log(b.length);\n",
    );
}

/// The callee holds the static and a primitive (`undefined`): the call of
/// the primitive throws, the static runs its model.
#[test]
fn bufcall_callee_with_a_primitive() {
    clean(
        "let f: any = undefined;\n\
         if (Math.random() > 0.5) f = Buffer.alloc;\n\
         try { const b: any = f(4); console.log(b.length); } catch (e) { console.log(\"no\"); }\n",
    );
}

/// The receiver is handed to no one: a program object as `this` of a
/// static (a field holding it, called as its object's method) stays known.
#[test]
fn bufcall_receiver_is_not_handed_on() {
    let pf = facts(&format!(
        "{H}class O {{ alloc: any = Buffer.alloc; k: number = 1; }}\n\
         const o = new O();\n\
         h.v = o.alloc(4);\n\
         console.log(h.v.length, o.k);\n"
    ));
    let k = field(tmpl(&pf, "O"), "k");
    assert!(!k.kind.top, "{}", pf.dump_text());
    assert!(!field(tmpl(&pf, "H"), "v").kind.top, "{}", pf.dump_text());
}

/// By name: the HIR's `NativeMethodCall` folds of `allocUnsafeSlow` and
/// `copyBytesFrom` are calls of the static (`native_static_fold`); the
/// `Expr::Buffer*` folds stay as they were.
#[test]
fn bufcall_statics_by_name() {
    clean(
        "const s: any = Buffer.allocUnsafeSlow(4);\n\
         const y: any = Buffer.copyBytesFrom(new Uint8Array(4), 0, 2);\n\
         const u: any = Buffer.allocUnsafe(4);\n\
         console.log(s.length, y.length, u.length);\n",
    );
}

fn kind_of(pf: &ProgramFacts, f: &str) -> String {
    let d = pf.dump_text();
    let l = d
        .lines()
        .find(|l| l.contains(&format!(" F {f} ")))
        .unwrap_or_else(|| panic!("no field {f}\n{d}"));
    l.split(" kind=")
        .nth(1)
        .unwrap()
        .split(' ')
        .next()
        .unwrap()
        .to_string()
}

/// `Buffer.from` read on the value of `Buffer` is its own static alone
/// (10.1.8.1 OrdinaryGet ends at the own property): no `undefined`, and not
/// `%TypedArray%.from` from `Buffer`'s chain. Both VSBuffer branches stay:
/// the solve keeps either outcome of the `typeof Buffer` guard.
#[test]
fn bufcall_own_static_read_and_both_branches() {
    let pf = facts(
        "class H { v: any = 0; w: any = 0; }\nconst h = new H();\n\
         const hasBuffer = typeof Buffer !== \"undefined\";\n\
         const B: any = Buffer;\n\
         class VSBuffer {\n\
           buffer: any;\n\
           constructor(b: any) { this.buffer = b; }\n\
           static alloc(n: number): VSBuffer {\n\
             if (hasBuffer) { return new VSBuffer(B.allocUnsafe(n)); }\n\
             return new VSBuffer(new Uint8Array(n));\n\
           }\n\
         }\n\
         h.v = B.from;\n\
         h.w = VSBuffer.alloc(4).buffer;\n\
         console.log(h.v, h.w);\n",
    );
    assert_eq!(kind_of(&pf, "v"), "num|fn*1", "{}", pf.dump_text());
    assert_eq!(kind_of(&pf, "buffer"), "builtin*2", "{}", pf.dump_text());
}

/// The own static is present only while no write or delete reaches it
/// (10.1.10.1 OrdinaryDelete, 10.1.9.1 OrdinarySet): after `delete B.from`
/// the read may be `undefined` or what the chain holds, after a store it is
/// the stored value.
#[test]
fn bufcall_own_static_deleted_or_written_is_not_the_static_alone() {
    let del = facts(
        "class H { v: any = 0; }\nconst h = new H();\n\
         const B: any = Buffer;\n\
         delete B.from;\n\
         h.v = B.from;\n\
         console.log(h.v);\n",
    );
    assert_ne!(kind_of(&del, "v"), "num|fn*1", "{}", del.dump_text());
    let set = facts(
        "class H { v: any = 0; }\nconst h = new H();\n\
         const B: any = Buffer;\n\
         B.from = \"x\";\n\
         h.v = B.from;\n\
         console.log(h.v);\n",
    );
    assert!(kind_of(&set, "v").contains("str"), "{}", set.dump_text());
}
