//! R-FORIN-ENUM: a read `o[k]` under the key of `for (k in o)` gives only
//! enumerable members (ECMA-262 14.7.5.9 EnumerateObjectProperties). A
//! built-in member is born non-enumerable (clause 18) and becomes enumerable
//! by a definition, which keeps the attributes and the value its descriptor
//! does not name (10.1.6.3 ValidateAndApplyPropertyDescriptor).
use super::*;

/// Each `o` and the holder and name of a built-in member on its chain.
const RECEIVERS: [(&str, &str, &str); 14] = [
    ("new Uint8Array(2)", "Uint8Array.prototype", "constructor"),
    (
        "new Float64Array(2)",
        "Object.getPrototypeOf(Float64Array.prototype)",
        "join",
    ),
    ("new ArrayBuffer(8)", "ArrayBuffer.prototype", "slice"),
    (
        "new DataView(new ArrayBuffer(8))",
        "DataView.prototype",
        "getInt8",
    ),
    ("[1, 2]", "Array.prototype", "join"),
    ("new Map()", "Map.prototype", "get"),
    ("{ a: 1 }", "Object.prototype", "valueOf"),
    ("function f0() {}", "Function.prototype", "call"),
    ("new C0()", "Object.prototype", "valueOf"),
    ("\"ab\"", "String.prototype", "at"),
    (
        "Object.create(new Float64Array(2))",
        "Object.getPrototypeOf(Float64Array.prototype)",
        "join",
    ),
    (
        "Object.create(new ArrayBuffer(8))",
        "ArrayBuffer.prototype",
        "slice",
    ),
    (
        "Object.setPrototypeOf(new C0(), new DataView(new ArrayBuffer(8)))",
        "DataView.prototype",
        "getInt8",
    ),
    ("Math", "Math", "max"),
];

fn whole(src: &str, sabotage: Option<&str>) -> ProgramFacts {
    whole_with(src, sabotage, false)
}

/// `allow`: `--allow-computed-proto-writes`.
fn whole_with(src: &str, sabotage: Option<&str>, allow: bool) -> ProgramFacts {
    let path = "t.ts".to_string();
    let module = perry_parser::parse_typescript(src, &path).expect("parses");
    let hir = perry_hir::lower_module(&module, "t", &path).expect("lowers");
    crate::compute(
        &[(path, &hir)],
        &FactsConfig {
            sabotage: sabotage.map(Into::into),
            computed_proto_writes: allow,
            ..Default::default()
        },
    )
}

/// The values the loop reads off `o`, beside `event` on `holder`'s `name`.
fn read(o: &str, before: &str, after: &str, sabotage: Option<&str>) -> crate::derive::KindFact {
    let pf = whole(
        &format!(
            "class C0 {{ c = 1; }}
const o: any = {o};
const r: any = {{ keptv: undefined }};
function walk() {{ for (const k in o) {{ r.keptv = o[k]; }} }}
{before}
walk();
{after}
walk();
console.log(typeof r.keptv);"
        ),
        sabotage,
    );
    keptv(&pf)
}

fn keptv(pf: &ProgramFacts) -> crate::derive::KindFact {
    pf.templates
        .iter()
        .filter(|t| t.display.starts_with("t.ts"))
        .flat_map(|t| &t.fields)
        .find(|f| f.key == "keptv")
        .unwrap_or_else(|| panic!("no keptv\n{}", pf.dump_text()))
        .kind
        .clone()
}

fn redefine(holder: &str, name: &str, attrs: &str) -> String {
    format!("Object.defineProperty({holder}, \"{name}\", {{ {attrs} }});")
}

#[test]
fn a_member_made_enumerable_is_read() {
    for (o, holder, name) in RECEIVERS {
        let d = redefine(holder, name, "enumerable: true");
        let none = read(o, "", "", None);
        for (before, after) in [(d.as_str(), ""), ("", d.as_str())] {
            let k = read(o, before, after, None);
            assert_ne!(k, none, "{o}: {name} of {holder} is not read");
            let k = read(o, before, after, Some("forinmember"));
            assert_eq!(k, none, "{o}: the control reads {name} of {holder}");
        }
    }
}

#[test]
fn a_member_kept_non_enumerable_is_not_read() {
    for (o, holder, name) in RECEIVERS {
        let none = read(o, "", "", None);
        assert!(!none.top, "{o}: {none:?}");
        for attrs in ["writable: true", "enumerable: false"] {
            let k = read(o, &redefine(holder, name, attrs), "", None);
            assert_eq!(k, none, "{o}: {name} of {holder} with {attrs}");
        }
    }
}

#[test]
fn a_typed_array_gives_its_elements() {
    let k = read("new Float64Array(2)", "", "", None);
    assert!(!k.top && k.funcs == 0 && k.objs.is_empty(), "{k:?}");
    assert_eq!(
        k.prims,
        crate::model::prim::NUM | crate::model::prim::UNDEF,
        "{k:?}"
    );
    let k = read("new BigInt64Array(2)", "", "", None);
    assert_eq!(
        k.prims,
        crate::model::prim::BIGINT | crate::model::prim::UNDEF,
        "{k:?}"
    );
}

#[test]
fn an_added_member_is_read() {
    for (o, holder, _) in RECEIVERS {
        let none = read(o, "", "", None);
        let add = match holder {
            "Math" => "o.added = function fa() {};".to_owned(),
            _ => format!("({holder} as any).added = function fa() {{}};"),
        };
        let k = read(o, &add, "", None);
        assert_ne!(k, none, "{o}: an added key of {holder} is not read");
    }
}

/// Subjects an own enumerable key can be defined on.
const SUBJECTS: [&str; 7] = [
    "new Float32Array(4)",
    "[1, 2]",
    "new Map()",
    "{ b: 1 }",
    "new C0()",
    "function f0() {}",
    "new Proxy({ b: 1 }, {})",
];

/// `d[k] = s[k]` over all keys of `s`, which has the own enumerable key
/// `key` of value `value`; `after` reads `d`.
fn copy(
    s: &str,
    (key, value): (&str, &str),
    d: &str,
    after: &str,
    allow: bool,
) -> crate::derive::KindFact {
    keptv(&whole_with(
        &format!(
            "class C0 {{ c = 1; }}
const r: any = {{ keptv: undefined }};
const P: any = {{ tag: function fa() {{}} }};
const s: any = {s};
Object.defineProperty(s, \"{key}\", {{ value: {value}, enumerable: true }});
{d}
for (const k in s) d[k] = s[k];
{after}
console.log(typeof r.keptv);"
        ),
        None,
        allow,
    ))
}

/// 10.1.9.2 OrdinarySetWithOwnDescriptor: the [[Set]] under the copied key
/// `"__proto__"` runs the setter of `Object.prototype` (B.2.2.1.2), so `d`
/// inherits from the copied value. Without `--allow-computed-proto-writes`
/// the program stops before that write (`js_proto_key_guard`).
#[test]
fn a_copied_proto_key_gives_the_prototype() {
    let own = ("__proto__", "P");
    for s in SUBJECTS {
        let k = copy(s, own, "const d: any = {};", "r.keptv = d.tag;", true);
        assert!(k.top || k.funcs >= 1, "{s}: {k:?}");
    }
    for s in &SUBJECTS[..4] {
        let k = copy(s, own, "const d: any = {};", "r.keptv = d.tag;", false);
        assert!(!k.top && k.funcs == 0, "{s}: {k:?}");
    }
}

/// The [[Set]] of a copied key runs a setter of the target, of a link of its
/// chain, or the `set` trap of a Proxy.
#[test]
fn a_copied_key_runs_the_setter() {
    let set = "set a(v: any) { r.keptv = v; }";
    let targets = [
        format!("class D {{ {set} }} const d: any = new D();"),
        format!("const d: any = {{ {set} }};"),
        format!("const d: any = Object.create({{ {set} }});"),
        "const d: any = {}; Object.defineProperty(d, \"a\", { set(v: any) { r.keptv = v; } });"
            .to_owned(),
        "Object.defineProperty(Object.prototype, \"a\", { set(v: any) { r.keptv = v; } });
         const d: any = {};"
            .to_owned(),
        "const d: any = new Proxy({}, { set(t: any, k: any, v: any) { r.keptv = v; return true; } });"
            .to_owned(),
    ];
    for s in SUBJECTS {
        for d in &targets {
            let k = copy(s, ("a", "P.tag"), d, "", false);
            assert!(k.top || k.funcs >= 1, "{s} into {d}: {k:?}");
        }
    }
}

/// A [[Set]] that fails (10.1.9.2 step 2.a, 10.1.6.3) leaves the old value.
#[test]
fn a_copied_key_keeps_a_read_only_value() {
    for s in SUBJECTS {
        for d in [
            "const d: any = Object.freeze({ a: P.tag });",
            "const d: any = {}; Object.defineProperty(d, \"a\", { value: P.tag });",
            "const d: any = Object.create(Object.freeze({ a: P.tag }));",
        ] {
            let k = copy(s, ("a", "5"), d, "r.keptv = d.a;", false);
            assert!(k.top || k.funcs >= 1, "{s} into {d}: {k:?}");
        }
    }
}

/// The walk names the indices of an array or a typed array on the chain too
/// (14.7.5.9), and the copy stores its elements under them.
#[test]
fn a_copied_index_of_a_chain_link_is_read() {
    for s in [
        "Object.create(new Uint8Array(1))",
        "Object.create([5])",
        "Object.create((function (..._: any[]) { return arguments; })(5))",
        "Object.create(Object.create([5]))",
        "Object.setPrototypeOf(new C0(), new Float64Array(1))",
    ] {
        let pf = whole(
            &format!(
                "class C0 {{ c = \"s\"; }}
const o: any = {s};
const g: any = {{}};
const r: any = {{ keptv: undefined }};
for (const k in o) {{ g[k] = o[k]; }}
r.keptv = g[0];
console.log(r.keptv);"
            ),
            None,
        );
        let k = keptv(&pf);
        assert!(
            k.top || k.prims & crate::model::prim::NUM != 0,
            "{s}: {k:?}"
        );
    }
}
