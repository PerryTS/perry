//! `Model::birth_proto_kept`: a builtin constructor makes its object with the
//! `prototype` of the new target (ECMA-262 10.1.13), so an object is one of
//! its builtin family only where its own prototype node says so. Each refusal
//! has its control (the same program with the birth prototype) and falls with
//! the sabotage `nobirthproto`.
use super::*;

const SABOTAGE: Option<&str> = Some("nobirthproto");

struct Solved {
    pf: ProgramFacts,
    src: String,
}

fn solve(src: &str, sabotage: Option<&str>) -> Solved {
    let pf = facts_with(
        src,
        FactsConfig {
            diagnostics: true,
            sabotage: sabotage.map(str::to_string),
            ..FactsConfig::default()
        },
    );
    assert!(!pf.stats.aborted, "{src}");
    Solved {
        pf,
        src: src.to_string(),
    }
}

impl Solved {
    /// The verdict of the last site of `key` in the text (a new target may
    /// store the key before).
    fn verdict(&self, key: &str) -> Verdict {
        let of_key = self.pf.sites.iter().filter(|s| s.key == key);
        let last = of_key.max_by_key(|s| s.byte_offset);
        last.unwrap_or_else(|| panic!("no site of {key}: {}", self.src))
            .verdict
            .clone()
    }

    fn native(&self, key: &str) -> bool {
        self.verdict(key) == Verdict::NativeMember
    }

    /// The `# quiet` line of `kind` at `text`.
    fn quiet(&self, kind: &str, text: &str) -> String {
        assert_eq!(self.src.matches(text).count(), 1, "`{text}`: one site");
        let at = self.src.find(text).expect("site") as u32 + 1;
        let head = format!("# quiet kind={kind} module=0 offset={at} ");
        let line = self.pf.rep_probe.iter().find_map(|l| l.strip_prefix(&head));
        line.unwrap_or_else(|| panic!("no `{head}`: {}", self.src))
            .to_string()
    }
}

/// Constructor, arguments, method, call of it on `v`.
const KINDS: [(&str, &str, &str, &str); 9] = [
    ("Map", "", "get", "v.get(1)"),
    ("Set", "", "has", "v.has(1)"),
    ("WeakMap", "", "get", "v.get({})"),
    ("Array", "", "push", "v.push(1)"),
    ("Array", "3", "map", "v.map((x: any) => x)"),
    ("RegExp", "'a'", "test", "v.test('a')"),
    ("Promise", "() => {}", "then", "v.then()"),
    ("URL", "'http://a.b'", "toJSON", "v.toJSON()"),
    ("DataView", "new ArrayBuffer(8)", "getInt8", "v.getInt8(0)"),
];

/// New targets whose prototype holds `m` (a function, a class, a subclass, a
/// function whose prototype does not lead back to the builtin one).
fn new_targets(kind: &str, m: &str) -> [String; 4] {
    [
        format!(
            "function NT() {{}} NT.prototype = Object.create({kind}.prototype); NT.prototype.{m} = function () {{ return 7; }};"
        ),
        format!("class NT {{ {m}() {{ return 7; }} }}"),
        format!("class NT extends {kind} {{ {m}() {{ return 7; }} }}"),
        "function NT() {}".to_string(),
    ]
}

#[test]
fn a_method_of_a_given_prototype_is_no_native_member() {
    for (kind, args, m, call) in KINDS {
        for nt in new_targets(kind, m) {
            let src = format!(
                "{nt}\nconst v: any = Reflect.construct({kind} as any, [{args}], NT as any);\nconsole.log({call});"
            );
            assert!(!solve(&src, None).native(m), "{src}");
            assert!(solve(&src, SABOTAGE).native(m), "sabotage: {src}");
        }
    }
}

#[test]
fn the_birth_prototype_keeps_the_native_member() {
    for (kind, args, m, call) in KINDS {
        for (nt, make) in [
            ("", format!("new ({kind} as any)({args})")),
            ("", format!("Reflect.construct({kind} as any, [{args}])")),
            (
                "",
                format!("Reflect.construct({kind} as any, [{args}], {kind} as any)"),
            ),
        ] {
            let src = format!("{nt}\nconst v: any = {make};\nconsole.log({call});");
            assert!(solve(&src, None).native(m), "{src}");
        }
    }
}

/// `Object.prototype` given: ⊤ stands for it in the prototype node.
#[test]
fn object_prototype_as_the_given_prototype_is_refused() {
    for (kind, args, m, call) in KINDS {
        let src = format!(
            "function NT() {{}} NT.prototype = Object.prototype;\nconst v: any = Reflect.construct({kind} as any, [{args}], NT as any);\nconsole.log({call});"
        );
        assert!(!solve(&src, None).native(m), "{src}");
    }
}

const ARRAY_NT: &str = "function NT() {} NT.prototype = Object.create(Array.prototype);\n";
const MADE: &str = "const v: any = Reflect.construct(Array, [1, 2, 3], NT as any);\n";
const PLAIN: &str = "const v: any = [1, 2, 3];\n";

/// Program `use_` over an array with the given and with its birth prototype.
fn pair(use_: &str, sabotage: Option<&str>) -> (Solved, Solved) {
    let of = |make: &str| solve(&format!("{ARRAY_NT}{make}{use_}"), sabotage);
    (of(MADE), of(PLAIN))
}

#[test]
fn a_key_the_array_family_lacks_may_be_on_the_given_prototype() {
    let (made, plain) = pair("console.log(v.foo);", None);
    assert_ne!(made.verdict("foo"), Verdict::OwnDataOrAbsent);
    assert_eq!(plain.verdict("foo"), Verdict::OwnDataOrAbsent);
    let (made, _) = pair("console.log(v.foo);", SABOTAGE);
    assert_eq!(made.verdict("foo"), Verdict::OwnDataOrAbsent);
}

#[test]
fn a_mixed_receiver_is_no_native_member() {
    let src = "function NT() {} NT.prototype = Object.create(Map.prototype);\nfunction f(v: any) { return v.get(1); }\nconsole.log(f(new Map()), f(Reflect.construct(Map, [], NT as any)));";
    assert!(!solve(src, None).native("get"));
    assert!(solve(src, SABOTAGE).native("get"));
}

/// A setter of the key may be on the given prototype.
#[test]
fn a_named_store_on_the_array_may_run_code() {
    let (made, plain) = pair("v.foo = 1;", None);
    assert!(matches!(made.verdict("foo"), Verdict::No(_)));
    assert_eq!(plain.verdict("foo"), Verdict::KnownObjectStore);
    let (made, _) = pair("v.foo = 1;", SABOTAGE);
    assert_eq!(made.verdict("foo"), Verdict::KnownObjectStore);
}

/// An index accessor may be on the given prototype: a read past the end and
/// a store there are not quiet.
#[test]
fn an_element_site_of_the_array_is_not_quiet() {
    for (use_, site) in [
        ("for (let i = 0; i < 5; i++) console.log(v[i]);", "v[i]"),
        ("for (let i = 0; i < 5; i++) v[i] = i;", "v[i]"),
    ] {
        let (made, plain) = pair(use_, None);
        assert_eq!(
            made.quiet("element", site),
            "refused=receiver:other-prototype"
        );
        assert_eq!(plain.quiet("element", site), "verdict=quiet");
        let (made, _) = pair(use_, SABOTAGE);
        assert_eq!(made.quiet("element", site), "verdict=quiet");
    }
}

/// `at(k)` is `this.f[k] ?? 0` only while nothing but the array answers.
#[test]
fn a_field_read_call_of_the_array_stays_a_call() {
    let count = |make: &str, sabotage| {
        let src = format!(
            "{ARRAY_NT}{make}class H {{ f: any = v; at(k: number): any {{ return this.f[k] ?? 0; }} }}\nconst h = new H();\nlet s = 0;\nfor (let i = 0; i < 5; i++) s += h.at(i);\nconsole.log(s);"
        );
        let pf = solve(&src, sabotage).pf;
        pf.bindings
            .iter()
            .map(|b| b.field_read_calls.len())
            .sum::<usize>()
    };
    assert_eq!(count(PLAIN, None), 1);
    assert_eq!(count(MADE, None), 0);
    assert_eq!(count(MADE, SABOTAGE), 1);
}

const VIEW: &str = "function NT() {} NT.prototype = Object.create(Uint8Array.prototype);\nconst s = new Uint8Array(4);\nconst v: any = ";
const VIEW_MADE: &str = "Reflect.construct(Uint8Array, [8], NT as any);\n";

#[test]
fn a_typed_array_key_that_may_be_undefined_is_not_absent() {
    let of = |make: &str, sabotage| {
        solve(
            &format!(
                "{VIEW}{make}function f(i: number) {{ return v[s[i]]; }}\nconsole.log(f(1), f(Date.now() & 15));"
            ),
            sabotage,
        )
        .quiet("ta-key-miss", "v[s[i]]")
    };
    assert_eq!(of("new Uint8Array(8);\n", None), "verdict=quiet");
    assert_eq!(of(VIEW_MADE, None), "refused=own:may-hold-the-name");
    assert_eq!(of(VIEW_MADE, SABOTAGE), "verdict=quiet");
}

#[test]
fn a_named_typed_array_store_may_run_code() {
    let of = |make: &str, sabotage| {
        solve(
            &format!(
                "{VIEW}{make}function f(k: string) {{ v[k] = 1; }}\nf(Date.now() > 5 ? \"foo\" : \"bar\");"
            ),
            sabotage,
        )
        .quiet("ta-store-key", "v[k]")
    };
    assert_eq!(of("new Uint8Array(8);\n", None), "verdict=quiet");
    assert_eq!(of(VIEW_MADE, None), "refused=key:may-intercept");
    assert_eq!(of(VIEW_MADE, SABOTAGE), "verdict=quiet");
}

/// The false side of `v instanceof C`, in every worklist order: `v` is there
/// however late its prototype arrives.
#[test]
fn an_object_with_a_given_prototype_reaches_the_false_side() {
    use crate::model::WlOrder;
    for (kind, args) in [("Array", "1, 2"), ("Date", "0"), ("Error", "'m'")] {
        for nt in [
            // The prototype comes out of a chain of calls the solve follows
            // after the test has seen the object.
            "function id(x: any): any { return x; }\nfunction NT() {}\nfunction set(p: any) { (NT as any).prototype = id(id(id(p))); }",
            "function id(x: any): any { return x; }\nconst NT: any = new Proxy(function () {}, { get(t: any, k: any) { return k === 'prototype' ? id(id(G)) : t[k]; } });\nfunction set(p: any) {}",
        ] {
            for order in [
                None,
                Some(WlOrder::Fifo),
                Some(WlOrder::Lifo),
                Some(WlOrder::Shuffle(7)),
            ] {
                let other = |sabotage: Option<&str>, new_target: &str| {
                    let src = format!(
                        "const G = {{ mark: 1 }};\n{nt}\nfunction g(x: any) {{ return x.mark; }}\nconst v: any = Reflect.construct({kind}, [{args}]{new_target});\nif (!(v instanceof {kind})) console.log(g(v));\nset(G);"
                    );
                    let pf = facts_with(
                        &src,
                        FactsConfig {
                            sabotage: sabotage.map(str::to_string),
                            wl_order: order,
                            ..FactsConfig::default()
                        },
                    );
                    site(&pf, "mark").receivers.len()
                };
                assert_eq!(other(None, ""), 0, "{kind} {order:?}");
                assert_eq!(other(None, ", NT as any"), 1, "{kind} {order:?} {nt}");
                assert_eq!(other(SABOTAGE, ", NT as any"), 0, "{kind} {order:?} {nt}");
            }
        }
    }
}

/// The same for an instance of a class over a builtin.
#[test]
fn a_class_instance_with_a_given_prototype_reaches_the_false_side() {
    let other = |sabotage: Option<&str>, new_target: &str| {
        let src = format!(
            "class E extends Error {{ k = 1; }}\nconst G = {{ mark: 1 }};\nconst NT: any = new Proxy(function () {{}}, {{ get(t: any, k: any) {{ return k === 'prototype' ? G : t[k]; }} }});\nfunction g(x: any) {{ return x.mark; }}\nconst v: any = Reflect.construct(E, ['m']{new_target});\nif (!(v instanceof Error)) console.log(g(v));"
        );
        site(&solve(&src, sabotage).pf, "mark").receivers.len()
    };
    assert_eq!(other(None, ""), 0);
    assert_eq!(other(None, ", NT"), 1);
    assert_eq!(other(SABOTAGE, ", NT"), 0);
}

/// An instance with a given prototype does not find the class's members.
#[test]
fn a_class_with_such_an_instance_is_no_unshadowed_class() {
    let any = |sabotage: Option<&str>, new_target: &str| {
        let src = format!(
            "class A {{ x = 1; m() {{ return 1; }} }}\nconst G = {{ m() {{ return 2; }} }};\nconst NT: any = new Proxy(function () {{}}, {{ get(t: any, k: any) {{ return k === 'prototype' ? G : t[k]; }} }});\nconst v: any = Reflect.construct(A, []{new_target});\nconsole.log(v.m());"
        );
        let pf = solve(&src, sabotage).pf;
        let classes: Vec<_> = pf
            .shadow_writes
            .values()
            .map(|w| w.inst_any.clone())
            .collect();
        assert!(!classes.is_empty());
        classes.into_iter().flatten().collect::<Vec<_>>()
    };
    assert_eq!(any(None, ""), Vec::<String>::new());
    assert_eq!(
        any(None, ", NT"),
        ["instance made with a given prototype".to_string()]
    );
    assert_eq!(any(SABOTAGE, ", NT"), Vec::<String>::new());
}
