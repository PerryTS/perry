//! Rule PROTO-SET: a `__proto__` [[Set]] that runs the `%Object.prototype%`
//! setter (ECMA-262 B.2.2.1.2) creates no own property, so it adds no
//! for-in key: a for-in over the object never yields `"__proto__"`, and its
//! `o[k]` never reads the object's prototype through the getter. An own
//! `"__proto__"` made by a definition stays an own enumerable key.
use super::*;

fn facts_of(src: &str) -> ProgramFacts {
    let path = "main.ts".to_string();
    let module = perry_parser::parse_typescript(src, &path).expect("parses");
    let hir = perry_hir::lower_module(&module, "main", &path).expect("lowers");
    let list: Vec<(String, &perry_hir::Module)> = vec![(path, &hir)];
    let mut cfg = FactsConfig::default();
    cfg.max_work.get_or_insert(50_000_000);
    crate::compute(&list, &cfg)
}

/// The workbench shape (`validateAndRegisterProperties`): `write` stores
/// into `D` under `__proto__`, then a for-in over `D` stores on each value
/// and deletes the key (E7DEL2: `D[key]` reads the walk key by name).
fn program(write: &str, del: bool) -> String {
    let del = match del {
        true => "if (process.argv.length > 7) { delete D[key]; }",
        false => "",
    };
    format!(
        "class N {{ v = 1; }}
        class W {{ v = 4; }}
        const S: any = {{ a: {{ v: 1 }}, b: {{ v: 2 }} }};
        const D: any = {{ c: {{ v: 3 }} }};
        const pp: any = D.__proto__;
        {write}
        const out: any[] = [];
        for (const key in D) {{
            const p: any = D[key];
            p.section = new N();
            out.push(p);
            {del}
        }}
        console.log(out.length, pp === null);"
    )
}

/// The `.section` store site of the loop: its receivers.
fn section_recv(src: &str) -> (String, String) {
    let pf = facts_of(src);
    let dump = pf.dump_text();
    let line = dump
        .lines()
        .find(|l| l.starts_with("S ") && l.contains(".section") && l.contains("recv="))
        .unwrap_or_else(|| panic!("no .section site\n{dump}"))
        .to_string();
    (line, dump)
}

/// The workbench case: a computed store whose key shape may spell
/// `"__proto__"` (`k + "__"`) into `D`, which has a `__proto__` field node
/// (the read `D.__proto__`). The store makes no own `"__proto__"`, so the
/// for-in over `D` (whose `delete` makes `D[key]` read the walk key by
/// name) never reads `D.__proto__`, `%Object.prototype%`, and
/// `p.section = ...` never stores onto it.
#[test]
fn proto_set_shaped_store_adds_no_for_in_key() {
    let (line, dump) = section_recv(&program("D[String(process.argv[2]) + \"__\"] = S.a;", true));
    assert!(!line.contains("Object.prototype"), "{line}\n{dump}");
}

/// A named `D.__proto__ = v` on a literal runs the setter: `D`'s layout
/// gets no written `__proto__` field (no own property, no for-in key).
#[test]
fn proto_set_named_store_writes_no_own_field() {
    let src = "const P: any = { a: 1 };
        const D: any = { c: 3 };
        D.__proto__ = P;
        for (const k in D) {
            console.log(k);
        }";
    let pf = facts_of(src);
    let dump = pf.dump_text();
    let d = pf
        .templates
        .iter()
        .find(|t| t.fields.iter().any(|f| f.key == "c"))
        .unwrap_or_else(|| panic!("no D\n{dump}"));
    let written = d.fields.iter().any(|f| f.key == "__proto__" && !f.readonly);
    assert!(!written, "{dump}");
}

/// An own enumerable `"__proto__"` made by `defineProperty` stays a for-in
/// key of `D`: the loop reads its value.
#[test]
fn proto_set_defined_own_key_stays_enumerable() {
    let def = "Object.defineProperty(D, \"__proto__\", { value: new W(), enumerable: true, writable: true, configurable: true });";
    let (line, dump) = section_recv(&program(def, true));
    assert!(line.contains("main.ts:W"), "{line}\n{dump}");
}

/// A literal born with a `null` prototype has no `__proto__` accessor on its
/// chain: the store makes an own enumerable `"__proto__"`, which the for-in
/// yields.
#[test]
fn proto_set_null_proto_store_makes_own_key() {
    let src = "class N { v = 1; }
        class W { v = 4; }
        const D: any = { __proto__: null, c: { v: 3 } };
        D.__proto__ = new W();
        const out: any[] = [];
        for (const key in D) {
            const p: any = D[key];
            p.section = new N();
            out.push(p);
        }
        console.log(out.length);";
    let (line, dump) = section_recv(src);
    assert!(line.contains("main.ts:W"), "{line}\n{dump}");
}

/// Does `D` (the literal holding key `c`) get a written `__proto__` field?
fn proto_field_written(src: &str) -> (bool, String) {
    let pf = facts_of(src);
    let dump = pf.dump_text();
    let d = pf
        .templates
        .iter()
        .find(|t| t.fields.iter().any(|f| f.key == "c"))
        .unwrap_or_else(|| panic!("no D\n{dump}"));
    (
        d.fields.iter().any(|f| f.key == "__proto__" && !f.readonly),
        dump,
    )
}

/// A `defineProperty` through unknown code under an unknown key (it may
/// name any key of any built-in prototype, `reshaped_any`) cannot make an
/// own `"__proto__"` on a locked built-in prototype (DEC 250, G1) nor
/// change `%Object.prototype%`'s accessor: a named `D.__proto__ = P` on a
/// literal still runs the setter and writes no own field.
#[test]
fn proto_set_unknown_define_keeps_the_builtin_accessor() {
    let src = "declare function external(): any;
        const T: any = external();
        Object.defineProperty(T, String(process.argv[2]), { value: 1, enumerable: true });
        const P: any = { a: 1 };
        const D: any = { c: 3 };
        D.__proto__ = P;
        for (const k in D) {
            console.log(k);
        }";
    let (written, dump) = proto_field_written(src);
    assert!(!written, "{dump}");
}

/// A runtime prototype (`EventEmitter.prototype`, a `NativeProto` link) is
/// not locked: after the same unknown `defineProperty` it may hold an own
/// `"__proto__"`, so a store into a literal whose prototype it is may make
/// an own field. Without the unknown define the setter is sure there too.
#[test]
fn proto_set_unknown_define_reaches_a_runtime_prototype() {
    let body = "const P: any = { a: 1 };
        const D: any = { __proto__: EventEmitter.prototype, c: 3 };
        D.__proto__ = P;
        for (const k in D) {
            console.log(k);
        }";
    let head = "import { EventEmitter } from \"events\";
        declare function external(): any;";
    let plain = format!("{head}\n{body}");
    let (written, dump) = proto_field_written(&plain);
    assert!(
        !written,
        "premise: the setter is sure without the define\n{dump}"
    );
    let reshaped = format!(
        "{head}
        const T: any = external();
        Object.defineProperty(T, String(process.argv[2]), {{ value: 1, enumerable: true }});
        {body}"
    );
    let (written, dump) = proto_field_written(&reshaped);
    assert!(written, "{dump}");
}
