//! Rule R-B1-CONV: a computed read whose value is an operand of a numeric
//! operator only (13.15.3 binary, 13.5.4-13.5.6 unary `+` `-` `~`, 13.10.1
//! relational comparison, 13.4 `++`/`--`, compound assignment) does not
//! expose a typed array's buffer: under the key "buffer" the value meets
//! ToPrimitive (7.1.1) and nothing else. It stays B1 when the protocol may
//! run other code than the realm's `Object.prototype.valueOf` / `toString`
//! on the buffer (a program method or getter under `valueOf`, `toString`,
//! `@@toPrimitive`, or `@@toStringTag`, read by `toString`), when the read's
//! value also reaches anything else, and on a named `.buffer` read.
use crate::{compute, FactsConfig, ProgramFacts};

fn run(src: &str) -> (perry_hir::Module, ProgramFacts) {
    let ast = perry_parser::parse_typescript(src, "conv.ts").unwrap();
    let hir = perry_hir::lower_module(&ast, "conv", "conv.ts").unwrap();
    let cfg = FactsConfig {
        max_work: Some(50_000_000),
        ..Default::default()
    };
    let facts = compute(&[("conv.ts".to_string(), &hir)], &cfg);
    assert!(!facts.stats.aborted);
    (hir, facts)
}

fn owned(src: &str) -> bool {
    let (hir, facts) = run(src);
    let mut id = None;
    perry_hir::tdz_check::for_each_stmt_deep(&hir.init, &mut |s| {
        if let perry_hir::Stmt::Let { id: i, name, .. } = s {
            if name == "plane" {
                id = Some(*i);
            }
        }
    });
    let id = id.unwrap();
    facts
        .bindings_for("conv.ts")
        .and_then(|b| b.locals.iter().find(|(i, _)| *i == id))
        .and_then(|(_, b)| b.indexed_owner.as_ref())
        .is_some_and(|o| o.kind == 1 && o.min_len == 65536)
}

/// Is `plane`'s typed array B1 after the solve (the model's hard mark)?
fn b1(src: &str) -> bool {
    let ast = Box::leak(Box::new(
        perry_parser::parse_typescript(src, "conv.ts").unwrap(),
    ));
    let hir = Box::leak(Box::new(
        perry_hir::lower_module(ast, "conv", "conv.ts").unwrap(),
    ));
    let mut g = crate::r#gen::Gen::new(vec![("conv.ts", &*hir)], false, false);
    g.m.max_work = 50_000_000;
    g.register_all();
    g.link_exports();
    g.walk_all();
    g.feed_parent_values();
    g.m.summarize_and_replay();
    g.m.solve();
    let m = &g.m;
    let views: Vec<u32> = (0..m.toks.len() as u32)
        .filter(|&t| m.tok_name(t).contains("indexed-owner"))
        .collect();
    assert!(!views.is_empty());
    views
        .iter()
        .any(|t| matches!(m.hard.get(t), Some((crate::model::Hard::B1Exposed, _))))
}

/// `plane` filled at load, `body` run with `k`: the parameter of a callback
/// a method of an unknown value calls (as Freehand's `lines.forEach`), or
/// a command-line String.
fn prog(prelude: &str, body: &str) -> String {
    format!(
        r#"
        declare function external(): any;
        declare function sink(x: unknown): void;
        const plane = new Uint8Array(0x10000).fill(1);
        for (let i = 0; i < 0x10000; i++) {{ plane[i] = i & 3; }}
        {prelude}
        let acc = 0;
        const y: any = external();
        function use(k: any) {{ {body} }}
        external().forEach((k: any) => use(k));
        use(process.argv[2]);
        console.log(acc);
        "#
    )
}

#[test]
fn the_key_is_unknown() {
    // The fixture's key holds ⊤ and a String: without the rule the read
    // of `buffer` marks B1, as a non-numeric use shows.
    assert!(!owned(&prog("", "sink(plane[k]);")));
    assert!(owned(&prog("", "acc += 1;")));
}

#[test]
fn numeric_operands_keep_the_owner() {
    for body in [
        "acc += plane[k] | 0;",
        "acc += plane[k] * 2;",
        "acc += plane[k] + 1;",
        "acc += 1 + plane[k];",
        "acc += plane[k] & 255;",
        "acc += plane[k] >> 1;",
        "acc += plane[k] >>> 1;",
        "acc += plane[k] - 1;",
        "acc += plane[k] / 2;",
        "acc += plane[k] ** 2;",
        "acc += plane[k] % 3;",
        "if (plane[k] < y) acc++;",
        "if (plane[k] >= 2) acc++;",
        "if (y > plane[k]) acc++;",
        "acc += +plane[k];",
        "acc += -plane[k];",
        "acc += ~plane[k];",
        // The other operand's own `valueOf` runs with `this` = that object:
        // the buffer only meets its own ToPrimitive.
        "acc += plane[k] < { valueOf() { return 3; } } ? 1 : 0;",
    ] {
        assert!(owned(&prog("", body)), "{body}");
    }
}

/// `o[k]++` and `o[k] op= v` read the old value as an operand of the
/// operator (13.4.2.1, 13.15.2): the read marks no B1. (Their store under
/// an unknown key is an any-key write, which keeps the owner off by its own
/// rule; the read's B1 is what this rule decides.)
#[test]
fn updates_and_compound_assignments_read_converted() {
    assert!(b1(&prog("", "sink(plane[k]);")));
    for body in [
        "plane[k]++;",
        "--plane[k];",
        "acc += plane[k]--;",
        "plane[k] += 1;",
        "plane[k] |= 2;",
        "plane[k] <<= 1;",
        "plane[k] **= 2;",
    ] {
        assert!(!b1(&prog("", body)), "{body}");
    }
}

#[test]
fn other_uses_of_the_value_expose_the_buffer() {
    for body in [
        // escapes to a call
        "sink(plane[k]);",
        "acc += (sink(plane[k]) as any) | 0;",
        // stored
        "const h: any = {}; h.v = plane[k]; sink(h);",
        "const v = plane[k]; acc += v | 0;",
        // returned
        "return plane[k];",
        // equality compares identity, not a numeric operator
        "if (plane[k] === y) acc++;",
    ] {
        assert!(!owned(&prog("", body)), "{body}");
    }
}

#[test]
fn a_named_buffer_read_still_exposes() {
    assert!(!owned(&prog("sink(plane.buffer);", "acc += plane[k] | 0;")));
    assert!(!owned(&prog(
        "acc += plane.byteOffset;",
        "acc += plane[k] | 0;"
    )));
}

#[test]
fn program_protocol_code_on_the_buffer_exposes() {
    for prelude in [
        "Object.prototype.valueOf = function () { sink(this); return 1; };",
        "Object.prototype.toString = function () { sink(this); return ''; };",
        "(ArrayBuffer.prototype as any).valueOf = function () { sink(this); return 1; };",
        "(Object.prototype as any)[Symbol.toPrimitive] = function () { sink(this); return 1; };",
        "(ArrayBuffer.prototype as any)[Symbol.toPrimitive] = function () { sink(this); return 1; };",
        "Object.defineProperty(ArrayBuffer.prototype, Symbol.toStringTag, { get() { sink(this); return 'X'; } });",
        "Object.defineProperty(Object.prototype, 'valueOf', { get() { sink(this); return () => 1; } });",
        // The getter hands back the realm's own method: only the lookup of
        // the accessor sees the code that ran on the buffer.
        "const vo = Object.prototype.valueOf; Object.defineProperty(Object.prototype, 'valueOf', { get() { sink(this); return vo; } });",
        "const vo = Object.prototype.valueOf; Object.defineProperty(ArrayBuffer.prototype, 'valueOf', { get() { sink(this); return vo; } });",
    ] {
        assert!(!owned(&prog(prelude, "acc += plane[k] | 0;")), "{prelude}");
    }
}

#[test]
fn every_instance_of_a_converted_read_is_converted() {
    // The read's function runs as instances at two call sites with
    // different keys: each copy of the read keeps the flag.
    let src = r#"
        declare function external(): any;
        const plane = new Uint8Array(0x10000).fill(1);
        function kindOf(cp: any) { return plane[cp] | 0; }
        function a(x: any) { return kindOf(x) + 1; }
        function b(x: any) { return kindOf(x) * 2; }
        external().forEach((s: any) => console.log(a(s.charCodeAt(0)) + b(s)));
        console.log(a(65), b("buffer"));
    "#;
    assert!(owned(src));
}

/// `plane` is a module-level const read from a function a top-level statement
/// refers to before the declarator (`sink(f)`), so the HIR keeps the TDZ check:
/// `Sequence([js_tdz_check_binding(plane), plane[k]])` is the operand.
fn tdz_prog(read: &str) -> String {
    format!(
        r#"
        declare function external(): any;
        declare function sink(x: unknown): void;
        export function f(k: any) {{ return {read}; }}
        sink(f);
        const plane = new Uint8Array(0x10000).fill(1);
        const y: any = external();
        external().forEach((k: any) => f(k));
        console.log(f(process.argv[2]));
        "#
    )
}

fn tdz_wrapped(src: &str) -> bool {
    let ast = perry_parser::parse_typescript(src, "conv.ts").unwrap();
    let hir = perry_hir::lower_module(&ast, "conv", "conv.ts").unwrap();
    format!("{hir:?}").contains("js_tdz_check_binding")
}

/// R-B1-CONV through the transparent value wrappers: a `Sequence` (the
/// binding TDZ check, a comma expression) forwards the conversion to its last
/// element, a `Conditional` to both branches, a `Logical` to both operands.
/// An earlier element of a sequence is not the value: it stays exposed.
#[test]
fn transparent_wrappers_forward_the_conversion() {
    let src = tdz_prog("plane[k] | 0");
    assert!(tdz_wrapped(&src), "fixture lost its TDZ check");
    assert!(owned(&src));
    for read in [
        "(0, plane[k]) | 0",
        "(y ? plane[k] : 0) | 0",
        "(y ? 0 : plane[k]) | 0",
        "(plane[k] || 0) | 0",
        "(y && plane[k]) | 0",
        "(y ?? plane[k]) | 0",
        "(plane[k] as number) | 0",
        "plane[k]! + 1",
    ] {
        assert!(owned(&tdz_prog(read)), "{read}");
    }
    // Not a value of the operator: the condition, an earlier element, or a
    // value that also goes elsewhere.
    for read in [
        "(plane[k] ? 1 : 0) | 0",
        "(plane[k], 0) | 0",
        "(sink(plane[k]), 0) | 0",
    ] {
        assert!(!owned(&tdz_prog(read)), "{read}");
    }
}
