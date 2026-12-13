//! Object spread and object rest copy by CopyDataProperties (ECMA-262
//! 7.3.25), which writes each own enumerable key of the source with
//! CreateDataPropertyOrThrow: a definition that calls no setter. A source
//! own key `"__proto__"` becomes an own data property of the copy, and the
//! copy's prototype stays `%Object.prototype%`. `Object.assign` (20.1.2.1)
//! writes each key with Set(to, key, v, true): the same key runs the
//! `%Object.prototype%` `__proto__` setter (B.2.2.1.2) and changes the
//! target's prototype.
use super::*;

fn dump_of(src: &str) -> String {
    let path = "main.ts".to_string();
    let module = perry_parser::parse_typescript(src, &path).expect("parses");
    let hir = perry_hir::lower_module(&module, "main", &path).expect("lowers");
    let list: Vec<(String, &perry_hir::Module)> = vec![(path, &hir)];
    // DECISIONS 217: `Object.assign`'s Set under a copied `"__proto__"` runs
    // the setter only with `--allow-computed-proto-writes`
    // (`tests::computed_proto_writes`); the spread / rest defines do not
    // depend on it.
    let mut cfg = FactsConfig {
        computed_proto_writes: true,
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

const PROGRAM: &str = "class P { v = 1; }
    const p: any = new P();
    const spread: any = { ...{ [\"__proto__\"]: p } };
    const assigned: any = Object.assign({}, { [\"__proto__\"]: p });
    const { a, ...rest }: any = { a: 1, [\"__proto__\"]: p };
    const sp: any = Object.getPrototypeOf(spread);
    sp.spreadProto = 1;
    const ap: any = Object.getPrototypeOf(assigned);
    ap.assignProto = 1;
    const rp: any = Object.getPrototypeOf(rest);
    rp.restProto = 1;
    for (const k in spread) {
        const v: any = spread[k];
        v.spreadOwn = 1;
    }
    for (const k in rest) {
        const v: any = rest[k];
        v.restOwn = 1;
    }
    console.log(a);";

/// `{...{["__proto__"]: p}}` and object rest leave the copy's prototype
/// alone: the prototype the program reads is `%Object.prototype%`, never
/// the `P` instance.
#[test]
fn spread_and_rest_run_no_proto_setter() {
    let dump = dump_of(PROGRAM);
    for key in ["spreadProto", "restProto"] {
        let line = recv_line(&dump, key);
        assert!(!line.contains("main.ts:P"), "{key}: {line}\n{dump}");
        assert!(line.contains("Object.prototype"), "{key}: {line}\n{dump}");
    }
}

/// The copy owns an enumerable `"__proto__"`: a for-in over it yields the
/// key and reads the `P` instance.
#[test]
fn spread_and_rest_define_own_proto_key() {
    let dump = dump_of(PROGRAM);
    for key in ["spreadOwn", "restOwn"] {
        let line = recv_line(&dump, key);
        assert!(line.contains("main.ts:P"), "{key}: {line}\n{dump}");
    }
}

/// `Object.assign({}, {["__proto__"]: p})` runs the setter: the target's
/// prototype is the `P` instance.
#[test]
fn assign_runs_proto_setter() {
    let dump = dump_of(PROGRAM);
    let line = recv_line(&dump, "assignProto");
    assert!(line.contains("main.ts:P"), "{line}\n{dump}");
}
