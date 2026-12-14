//! DECISIONS 217 (owner 2026-12-13, lane OPT2): without
//! `--allow-computed-proto-writes` (`FactsConfig::computed_proto_writes`
//! false, the default) a [[Set]] whose key is not the literal `"__proto__"`
//! (`perry_hir::proto_key`: the compile-time constant in the HIR) never
//! stores under `"__proto__"`: the program checks it at run
//! time and stops (`js_proto_key_guard`). With the flag each such store is
//! today's: the `%Object.prototype%` `__proto__` setter (B.2.2.1.2) runs where
//! the key's values may spell it. Literal stores and definitions are the same
//! both ways. Every fixture runs both ways.
use super::*;

fn dump_of(src: &str, allow: bool) -> String {
    let path = "main.ts".to_string();
    let module = perry_parser::parse_typescript(src, &path).expect("parses");
    let hir = perry_hir::lower_module(&module, "main", &path).expect("lowers");
    let list: Vec<(String, &perry_hir::Module)> = vec![(path, &hir)];
    let mut cfg = FactsConfig {
        computed_proto_writes: allow,
        ..FactsConfig::default()
    };
    cfg.max_work.get_or_insert(50_000_000);
    crate::compute(&list, &cfg).dump_text()
}

/// The store site `.<key>`: its receivers line.
fn recv_line(dump: &str, key: &str) -> String {
    let pat = format!(".{key}");
    dump.lines()
        .find(|l| l.starts_with("S ") && l.contains(&pat) && l.contains("recv="))
        .unwrap_or_else(|| panic!("no {pat} site\n{dump}"))
        .to_string()
}

/// Does the prototype the program reads back after the store `<key>` hold
/// the `P` instance (the setter ran)?
fn setter_ran(dump: &str, key: &str) -> bool {
    recv_line(dump, key).contains("main.ts:P")
}

const PROGRAM: &str = "class P { v = 1; }
    const p: any = new P();
    const flag = process.argv.length > 5;
    const k = flag ? \"a\" : \"__proto__\";
    const computed: any = {};
    computed[k] = p;
    Object.getPrototypeOf(computed).computedProto = 1;
    const assigned: any = Object.assign({}, { [\"__proto__\"]: p });
    Object.getPrototypeOf(assigned).assignProto = 1;
    const src: any = { [\"__proto__\"]: p, b: 2 };
    const copied: any = {};
    for (const key in src) { copied[key] = src[key]; }
    Object.getPrototypeOf(copied).forinProto = 1;
    const K = \"__proto__\";
    const viaConst: any = {};
    viaConst[K] = p;
    Object.getPrototypeOf(viaConst).constProto = 1;
    const dotted: any = {};
    dotted.__proto__ = p;
    Object.getPrototypeOf(dotted).dotProto = 1;
    const bracketed: any = {};
    bracketed[\"__proto__\"] = p;
    Object.getPrototypeOf(bracketed).bracketProto = 1;
    const reflected: any = {};
    Reflect.set(reflected, \"__proto__\", p);
    Object.getPrototypeOf(reflected).reflectProto = 1;
    const defined: any = {};
    Object.defineProperty(defined, \"__proto__\", { value: p, enumerable: true });
    Object.getPrototypeOf(defined).defineProto = 1;
    console.log(computed, assigned, copied, viaConst, dotted, bracketed, reflected, defined);";

/// A computed key, an `Object.assign` copy and a for-in copy run the setter
/// with the flag only. So does a module `const K = "__proto__"` read here:
/// this harness lowers without the driver's `module_const_fold`, so the key
/// stays a `LocalGet` (not the literal) and the program would check it; in
/// the compiler the fold makes it the literal on both sides (parity fixture
/// `language/object/proto-key-const-literal`).
#[test]
fn non_literal_set_runs_the_setter_only_with_the_flag() {
    let on = dump_of(PROGRAM, true);
    let off = dump_of(PROGRAM, false);
    for key in ["computedProto", "assignProto", "forinProto", "constProto"] {
        assert!(
            setter_ran(&on, key),
            "flag on, {key}: {}\n{on}",
            recv_line(&on, key)
        );
        assert!(
            !setter_ran(&off, key),
            "flag off, {key}: {}\n{off}",
            recv_line(&off, key)
        );
    }
}

/// `o.__proto__ = p`, `o["__proto__"] = p` and `Reflect.set(o, "__proto__",
/// p)` are the literal: they run the setter both ways.
#[test]
fn literal_set_runs_the_setter_both_ways() {
    for allow in [true, false] {
        let dump = dump_of(PROGRAM, allow);
        for key in ["dotProto", "bracketProto", "reflectProto"] {
            assert!(
                setter_ran(&dump, key),
                "allow={allow}, {key}: {}\n{dump}",
                recv_line(&dump, key)
            );
        }
    }
}

/// `Object.defineProperty(o, "__proto__", …)` defines an own property and
/// leaves the prototype alone both ways.
#[test]
fn define_is_no_set_both_ways() {
    for allow in [true, false] {
        let dump = dump_of(PROGRAM, allow);
        assert!(!setter_ran(&dump, "defineProto"), "allow={allow}\n{dump}");
    }
}

/// `dump_of` after the driver's `module_const_fold`, as the compiler runs it
/// before the facts.
fn folded_dump_of(src: &str, allow: bool) -> String {
    let path = "main.ts".to_string();
    let module = perry_parser::parse_typescript(src, &path).expect("parses");
    let mut hir = perry_hir::lower_module(&module, "main", &path).expect("lowers");
    perry_transform::module_const_fold::run(&mut hir);
    let list: Vec<(String, &perry_hir::Module)> = vec![(path, &hir)];
    let mut cfg = FactsConfig {
        computed_proto_writes: allow,
        ..FactsConfig::default()
    };
    cfg.max_work.get_or_insert(50_000_000);
    crate::compute(&list, &cfg).dump_text()
}

const SCOPED: &str = "class P { v = 1; }
    const p: any = new P();
    const flag = process.argv.length > 5;
    {
        const k = \"__proto__\";
        const inBlock: any = {};
        inBlock[k] = p;
        Object.getPrototypeOf(inBlock).blockProto = 1;
    }
    class C {
        static s(): any {
            const k = \"__proto__\";
            const inMethod: any = {};
            inMethod[k] = p;
            Object.getPrototypeOf(inMethod).methodProto = 1;
            return inMethod;
        }
    }
    {
        let k = flag ? \"a\" : \"__proto__\";
        const viaLet: any = {};
        viaLet[k] = p;
        Object.getPrototypeOf(viaLet).letProto = 1;
        console.log(viaLet);
    }
    console.log(C.s());";

/// A `const k = "__proto__"` in a module-level block or a class method is
/// the literal once the driver's fold has run: the store runs the setter in
/// both modes. A `let k` holding the same value is a run-time key: the setter
/// runs with the flag only.
#[test]
fn scoped_const_key_is_the_literal_after_the_fold() {
    for allow in [true, false] {
        let dump = folded_dump_of(SCOPED, allow);
        for key in ["blockProto", "methodProto"] {
            assert!(
                setter_ran(&dump, key),
                "allow={allow}, {key}: {}\n{dump}",
                recv_line(&dump, key)
            );
        }
        assert_eq!(
            setter_ran(&dump, "letProto"),
            allow,
            "allow={allow}: {}\n{dump}",
            recv_line(&dump, "letProto")
        );
    }
}
