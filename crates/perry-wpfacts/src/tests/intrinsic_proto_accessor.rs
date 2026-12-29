//! An accessor on an intrinsic prototype whose key or function the analysis
//! does not know: each lookup that reaches the prototype runs it with its
//! receiver as `this` (ECMA-262 10.1.8.1 OrdinaryGet step 8, 10.1.9.2
//! OrdinarySetWithOwnDescriptor step 7), as one of a known key is run.
//! Where the runtime refuses every new key (`add_locked_proto`) it stands
//! under `constructor`.
use super::*;

const CELL: &str = "declare function unknown(): any;
class V { n = 1; witness(): number { return this.n; } }
const key = (a: any, b: any) => [a, b].join(\"\");\n";
const O: &str = "const o: any = { a: new V() };";
const ARR: &str = "const o: any = [new V()];";

fn proven(src: &str) -> bool {
    let pf = facts(src);
    let v: Vec<_> = pf.sites.iter().filter(|s| s.key == "witness").collect();
    assert_eq!(v.len(), 1, "{v:?}");
    !matches!(v[0].verdict, crate::Verdict::No(_))
}

/// Before and after the lookup in source order.
fn lost(define: &str, birth: &str, lookup: &str, end: &str) {
    for body in [
        format!("{CELL}{birth}{define}{lookup}{end}"),
        format!("{CELL}{birth}{lookup}{define}{end}"),
    ] {
        assert!(!proven(&body), "{define}{lookup}");
    }
}

#[test]
fn a_lookup_runs_an_accessor_of_unknown_key_on_object_prototype() {
    let get = r#"Object.defineProperty(Object.prototype, key("constr", "uctor"), {
        get(this: any) { this.a = unknown(); return 1; }, configurable: true });"#;
    let set = r#"Object.defineProperty(Object.prototype, key("constr", "uctor"), {
        set(this: any, v: any) { this.a = unknown(); }, configurable: true });"#;
    let end = "console.log(o.a.witness());";
    for lookup in [
        "console.log(o.constructor);",
        "o.constructor();",
        "const { constructor: q } = o; console.log(q);",
        "console.log(Reflect.get(o, \"constructor\"));",
        "class K { r(this: any) { return super.constructor; } } K.prototype.r.call(o);",
    ] {
        lost(get, O, lookup, end);
    }
    lost(set, O, "o.constructor = 5;", end);
}

#[test]
fn a_lookup_runs_an_accessor_of_unknown_key_on_array_prototype() {
    let end = "console.log(o[0].witness());";
    for define in [
        r#"Object.defineProperty(Array.prototype, key("zo", "rk"), {
            get(this: any) { this[0] = unknown(); return 1; }, configurable: true });"#,
        r#"(Array.prototype as any).__defineGetter__(key("zo", "rk"),
            function (this: any) { this[0] = unknown(); return 1; });"#,
        r#"(Array.prototype as any).__defineGetter__("zork",
            function (this: any) { this[0] = unknown(); return 1; });"#,
    ] {
        lost(define, ARR, "console.log(o.zork);", end);
    }
}

/// An unknown function takes the receiver.
#[test]
fn an_unknown_function_on_an_intrinsic_prototype_takes_the_receiver() {
    let ext = "import { ext } from \"foreign\";\n";
    for (holder, k, birth, lookup, end) in [
        (
            "Object",
            "\"constructor\"",
            O,
            "o.constructor",
            "o.a.witness()",
        ),
        (
            "Object",
            "key(\"constr\", \"uctor\")",
            O,
            "o.constructor",
            "o.a.witness()",
        ),
        ("Array", "\"zork\"", ARR, "o.zork", "o[0].witness()"),
    ] {
        let src = format!(
            "{ext}{CELL}{birth}
            Object.defineProperty({holder}.prototype, {k}, {{ get: ext, configurable: true }});
            console.log({lookup}); console.log({end});"
        );
        assert!(!proven(&src), "{src}");
    }
}

/// No lookup reaches it: the facts stay.
#[test]
fn an_unread_accessor_of_unknown_key_costs_nothing() {
    let src = format!(
        r#"{CELL}{O}
        Object.defineProperty(Object.prototype, key("constr", "uctor"), {{
            get(this: any) {{ this.a = unknown(); return 1; }}, configurable: true }});
        console.log(o.a.witness());"#
    );
    assert!(proven(&src));
}

/// The work of a program that copies the descriptors of `names` under keys
/// the analysis does not know.
fn copy_work(names: &str) -> u64 {
    let src = format!(
        r#"const TA: any = Object.getPrototypeOf(Uint8Array.prototype);
        const names = [{names}];
        const saved = names.map((n) => Object.getOwnPropertyDescriptor(TA, n)!);
        function calls(t: string) {{
            for (const [k, make] of [["u8", () => new Uint8Array([3, 1, 2])],
                ["buf", () => Buffer.from([3, 1, 2])],
                ["bag", () => Object.assign(new Int16Array([3, 1, 2]), {{ extra: 1 }})],
            ] as [string, () => any][]) {{ console.log(t, k, make().fill(9, 1)); }}
        }}
        calls("before");
        names.forEach((n, i) => {{ delete TA[n]; Object.defineProperty(TA, n, saved[i]); }});
        calls("after");"#
    );
    let pf = facts_with(
        &src,
        FactsConfig {
            max_work: Some(100_000_000),
            ..FactsConfig::default()
        },
    );
    assert!(!pf.stats.aborted, "work {}", pf.stats.work);
    pf.stats.work
}

/// A descriptor copied under an unknown key brings every member of the
/// prototype as its possible getter. Natives under a key nobody knows stand
/// there as the one unknown function, so no native runs per receiver. The
/// bound is absolute: the work depends on the order of the solve (an escaped
/// object leaves a set `⊤` is in), 0.3 M to 2.6 M in the orders tried.
#[test]
fn natives_copied_under_unknown_keys_do_not_multiply() {
    let four = copy_work(r#""fill", "subarray", "at", "sort""#);
    let eight =
        copy_work(r#""fill", "subarray", "at", "sort", "copyWithin", "set", "reduce", "indexOf""#);
    eprintln!("work {four} {eight}");
    assert!(four.max(eight) <= 6_000_000, "{four} {eight}");
}

/// A native under an unknown key takes the receiver as an unknown function
/// does: a setter that gives it another prototype.
#[test]
fn a_native_setter_under_an_unknown_key_takes_the_receiver() {
    let set = r#"const d: any = Object.getOwnPropertyDescriptor(Object.prototype, "__proto__");
        Object.defineProperty(Array.prototype, key("zo", "rk"), { set: d.set, configurable: true });"#;
    lost(
        set,
        ARR,
        "o.zork = { witness: unknown() };",
        "console.log(o[0].witness());",
    );
}

/// A program function under an unknown key runs as itself; beside a native
/// both run.
#[test]
fn a_program_function_under_an_unknown_key_keeps_its_own_run() {
    let define = |get: &str| {
        format!(
            r#"{CELL}{O} function quiet(this: any) {{ return 1; }}
            function loud(this: any) {{ this.a = unknown(); return 1; }}
            const native: any = Object.prototype.valueOf;
            Object.defineProperty(Object.prototype, key("constr", "uctor"), {{
                get: {get}, configurable: true }});
            console.log(o.constructor); console.log(o.a.witness());"#
        )
    };
    assert!(proven(&define("quiet")));
    assert!(!proven(&define("loud")));
    assert!(!proven(&define("process.argv[2] ? loud : native")));
    assert!(!proven(&define("process.argv[2] ? quiet : native")));
}

/// [[Get]] and [[Set]] ask for one key (10.1.8.1, 10.1.9.2): an element
/// access, whose key is a canonical numeric String, runs no accessor under
/// `constructor`, one of the program nor one copied under an unknown key.
/// Control `accsplit`: an access under a computed key runs it (not every
/// one here: a native's index walk waits for an accessor under an index).
/// The loop prints no element: the formatter's look at a `V` is an access of
/// its own, under keys the analysis does not name.
#[test]
fn an_element_access_runs_no_constructor_accessor() {
    let get = r#"Object.defineProperty(Object.prototype, "constructor", {
        get(this: any) { this[0] = unknown(); return 1; }, configurable: true });"#;
    let any = r#"Object.defineProperty(Object.prototype, process.argv[2], { get: Math.max });"#;
    let end = "console.log(o[0].witness());";
    let mut flipped = 0;
    for define in [get, any] {
        for lookup in [
            "console.log(o.indexOf(2));",
            "let q: any; for (let i = 0; i < process.argv.length; i++) q = o[i];",
        ] {
            for body in [
                format!("{CELL}{ARR}{define}{lookup}{end}"),
                format!("{CELL}{ARR}{lookup}{define}{end}"),
            ] {
                assert!(proven(&body), "{define}{lookup}");
                let off = facts_with(
                    &body,
                    FactsConfig {
                        sabotage: Some("accsplit".into()),
                        ..FactsConfig::default()
                    },
                );
                let site = off.sites.iter().find(|s| s.key == "witness").unwrap();
                flipped += matches!(site.verdict, crate::Verdict::No(_)) as u32;
            }
        }
    }
    assert!(flipped > 0, "control");
}

/// The same loop printing each element: the formatter's look at a `V` runs the
/// accessor with the `V` as `this`, and the array keeps its element. (Under
/// `process.argv[2]` the exact answer is the same; the analysis lets the
/// formatter's look at an object run an accessor of every key.)
#[test]
fn printing_an_element_changes_no_other() {
    let get = r#"Object.defineProperty(Object.prototype, "constructor", {
        get(this: any) { this[0] = unknown(); return 1; }, configurable: true });"#;
    let print = "for (let i = 0; i < process.argv.length; i++) console.log(o[i]);";
    let end = "console.log(o[0].witness());";
    for body in [
        format!("{CELL}{ARR}{get}{print}{end}"),
        format!("{CELL}{ARR}{print}{get}{end}"),
    ] {
        assert!(proven(&body), "{body}");
    }
}

/// A lookup under a key of known shape made before the install runs the
/// accessor its shape admits, also where a lookup of another object under a
/// key of no shape made the holder's group of every key.
#[test]
fn an_install_runs_for_the_shaped_lookups_before_it() {
    let mut late = String::from("const h0: any = { v: Array.prototype };\n");
    for i in 0..30 {
        late += &format!("const h{}: any = {{ v: h{i}.v }};\n", i + 1);
    }
    let src = format!(
        r#"{CELL}{ARR}
        const other: any = [1];
        (Array.prototype as any).__defineGetter__("foo", function () {{ return 1; }});
        console.log(other[process.argv[2]]);
        console.log(o["zo" + process.argv[3]]);
        {late}
        h30.v.__defineGetter__("zork", function (this: any) {{ this[0] = unknown(); return 1; }});
        console.log(o[0].witness());"#
    );
    assert!(!proven(&src));
}

/// An element access runs the accessor of its own index: a numeric name on
/// `Array.prototype` answers a hole, a read past the end and a store past the
/// end (10.4.2 has no [[Get]] of its own, 10.1.8.1 step 2).
/// Control `accnumeric`: a computed key names no numeric accessor.
#[test]
fn an_element_access_runs_the_accessor_of_its_index() {
    let get = "get(this: any) { this[0] = unknown(); return 1; }, configurable: true";
    let set = "set(this: any, v: any) { this[0] = unknown(); }, configurable: true";
    let hole = "const o: any = [new V(), , 1];";
    let rest = "function mk(...r: any[]) { return r; } const o: any = mk(new V());";
    let sub = "class A extends Array<any> {} const o: any = new A(); o[0] = new V();";
    let created = "const P0: any = {}; const o: any = Object.create(P0); o[0] = new V();";
    let end = "console.log(o[0].witness());";
    let run = "for (let i = 0; i < process.argv.length + 9; i++) console.log(o[i]);";
    let one = "console.log(o[process.argv.length]);";
    let put = "o[process.argv.length] = 5;";
    let mut flipped = 0;
    for (birth, acc, lookup) in [
        (ARR, get, run),
        (ARR, get, one),
        (ARR, get, "console.log(o[process.argv[2]]);"),
        (ARR, get, "console.log(o[\"\" + process.argv.length]);"),
        (ARR, get, "console.log(o.indexOf(2));"),
        (hole, get, run),
        (hole, get, "for (const x of o) console.log(x);"),
        (rest, get, one),
        (ARR, set, put),
        (rest, set, put),
        (sub, get, run),
        (sub, get, one),
        (sub, get, "console.log(o[process.argv[2]]);"),
        (sub, set, put),
        (created, get, one),
        (created, set, put),
    ] {
        for k in ["\"1\"", "\"2\"", "key(\"\", 2)", "process.argv.length"] {
            let holder = if birth.contains("class A") {
                "A.prototype"
            } else if birth.contains("P0") {
                "P0"
            } else {
                "Array.prototype"
            };
            let define = format!("Object.defineProperty({holder}, {k}, {{ {acc} }});");
            lost(&define, birth, lookup, end);
            let off = facts_with(
                &format!("{CELL}{birth}{define}{lookup}{end}"),
                FactsConfig {
                    sabotage: Some("accnumeric".into()),
                    ..FactsConfig::default()
                },
            );
            let site = off.sites.iter().find(|s| s.key == "witness").unwrap();
            flipped += !matches!(site.verdict, crate::Verdict::No(_)) as u32;
        }
    }
    assert!(flipped > 0, "control");
}

/// A key nobody knows may be any String or Symbol: it runs the accessor
/// under a name, an index or a Symbol, on an array, a rest array, a typed
/// array and an arguments object.
#[test]
fn an_access_under_an_unknown_key_runs_every_accessor() {
    let get = "{ get(this: any) { this[0] = unknown(); return 1; }, configurable: true }";
    let rest = "function mk(...r: any[]) { return r; } const o: any = mk(new V());";
    let end = "console.log(o[0].witness());";
    for birth in [ARR, rest] {
        for k in ["\"zork\"", "\"3\"", "Symbol.for(\"q\")", "Symbol()"] {
            let define = format!("Object.defineProperty(Array.prototype, {k}, {get});");
            for lookup in [
                "function r(q: any, k: any) { return q[k]; } console.log(r(o, unknown()));",
                "console.log(Reflect.get(o, unknown()));",
            ] {
                lost(&define, birth, lookup, end);
            }
        }
    }
    let args = "function mk(..._: any[]) { return arguments; } const o: any = mk(new V());";
    let define = format!("Object.defineProperty(Object.prototype, \"constructor\", {get});");
    lost(&define, args, "console.log(o[unknown()]);", end);
    let get = "{ get(this: any) { this.a = unknown(); return 1; }, configurable: true }";
    let ta = "const o: any = new Uint8Array(4); o.a = new V();";
    for k in ["\"zork\"", "Symbol()"] {
        let define = format!("Object.defineProperty(Uint8Array.prototype, {k}, {get});");
        lost(
            &define,
            ta,
            "console.log(o[unknown()]);",
            "console.log(o.a.witness());",
        );
    }
}

/// The accessors an access under a key of each shape runs: [[Get]] and
/// [[Set]] ask for one property key (10.1.8.1, 10.1.9.2) at every link of the
/// chain, `in` and `delete` call none (10.1.7.1, 10.1.10.1). The getter
/// writes a field of the object the receiver holds, and the end reads that
/// field off the object itself: no chain is asked for it.
/// Rows: the access key; columns: the accessor's key (an index, a name, a
/// Symbol, an unknown String, an unknown value). `+` it runs, `.` it does
/// not, `~` it does not and the analysis runs it.
fn key_table(birth: &str, holder: &str, lookup: impl Fn(&str) -> String, rows: [&str; 8]) {
    const KEYS: [&str; 8] = [
        "process.argv.length",
        "\"\" + process.argv.length",
        "process.argv[2]",
        "S",
        "T",
        "unknown()",
        "\"length\"",
        "\"zork\"",
    ];
    const ACCS: [&str; 5] = ["\"3\"", "\"zork\"", "S", "key(\"zo\", \"rk\")", "unknown()"];
    for (k, row) in KEYS.iter().zip(rows) {
        for (a, want) in ACCS.iter().zip(row.chars()) {
            let look = lookup(k);
            let half = match look.contains("= 5") {
                true => "set(this: any, x: any) { this[0].f = unknown(); }",
                false => "get(this: any) { this[0].f = unknown(); return () => 1; }",
            };
            let src = format!(
                "{CELL}class H {{ f: any = new V(); }} const v: any = new H();
                const S = Symbol.for(\"q\"); const T = Symbol();
                {birth}
                Object.defineProperty({holder}, {a}, {{ {half}, configurable: true }});
                {look} console.log(v.f.witness());"
            );
            match want {
                '+' => assert!(!proven(&src), "{k} runs {a}: {look}"),
                '.' => assert!(proven(&src), "{k} runs no {a}: {look}"),
                _ => {}
            }
        }
    }
}

const HELD: &str = "const o: any = [v];";
const MADE: &str = "const P0: any = {}; const o: any = Object.create(P0); o[0] = v;";

#[test]
fn a_read_runs_the_accessors_its_key_may_name() {
    let rows = [
        "+.~++", "+.~++", "++~++", "..+~+", "..~~+", "+++++", ".....", ".+~++",
    ];
    key_table(
        HELD,
        "Array.prototype",
        |k| format!("console.log(o[{k}]);"),
        rows,
    );
    let rows = [
        "+~~++", "+~~++", "++~++", "..+~+", "...~+", "+++++", "...~~", ".+.++",
    ];
    key_table(MADE, "P0", |k| format!("console.log(o[{k}]);"), rows);
}

#[test]
fn a_store_runs_the_setters_its_key_may_name() {
    let rows = [
        "+~~++", "+~~++", "++~++", "..+~+", "..~~+", "+++++", ".....", ".+~++",
    ];
    key_table(HELD, "Array.prototype", |k| format!("o[{k}] = 5;"), rows);
    let rows = [
        "+~~++", "+~.++", "++.++", "..+~+", "...~+", "+++++", "...~~", ".+.++",
    ];
    key_table(MADE, "P0", |k| format!("o[{k}] = 5;"), rows);
}

#[test]
fn a_method_call_runs_the_getters_its_key_may_name() {
    let rows = [
        "+~~++", "+~~++", "++~++", "~.+~+", "~.~~+", "+++++", "..~~~", "~+~++",
    ];
    key_table(HELD, "Array.prototype", |k| format!("o[{k}]();"), rows);
}

#[test]
fn other_accesses_run_the_accessors_their_key_may_name() {
    let destructured = |k: &str| format!("const {{ [{k}]: q }} = o; console.log(q);");
    let rows = [
        "+.~++", "+.~++", "++~++", "..+~+", "..~~+", "+++++", ".....", ".+~++",
    ];
    key_table(HELD, "Array.prototype", destructured, rows);
    // A record the runtime made is an array-like holder of its own.
    let json = "const o: any = JSON.parse(\"[1]\"); o[0] = v;";
    let rows = [
        "~~~~~", "~~~~~", "~+~~~", "~~~~~", "~~~~~", "~+~~~", "~~~~~", "~~~~~",
    ];
    key_table(
        json,
        "Array.prototype",
        |k| format!("console.log(o[{k}]);"),
        rows,
    );
    let rest = "function mk(...r: any[]) { return r; } const o: any = mk(v);";
    key_table(
        rest,
        "Array.prototype",
        |k| format!("console.log(Reflect.get(o, {k}));"),
        rows,
    );
    let none = [
        "~~~~~", "~~~~~", ".....", "~~~~~", "~~~~~", ".....", "~~~~~", "~~~~~",
    ];
    key_table(
        HELD,
        "Array.prototype",
        |k| format!("console.log(({k}) in o);"),
        none,
    );
    key_table(
        HELD,
        "Array.prototype",
        |k| format!("console.log(delete o[{k}]);"),
        none,
    );
    // An iteration reads each index below the length: a hole asks the chain.
    let hole = "const o: any = [v, , 1];";
    let index = ["+.~++", "", "", "", "", "", "", ""];
    for look in [
        "for (const x of o) console.log(x);",
        "console.log([...o]);",
        "console.log(Math.max(...o));",
        "const [x, y] = o; console.log(y);",
    ] {
        key_table(hole, "Array.prototype", |_| look.into(), index);
    }
}

/// Beside an unseen module the prototype may arrive as the unknown value
/// alone: the lookups that reach a built-in prototype run a known getter or
/// setter installed on it too.
#[test]
fn an_accessor_on_an_unknown_holder_runs_beside_an_unseen_module() {
    let ext = "import { ext } from \"foreign\";\n";
    let get = "get(this: any) { this.a = unknown(); return 1; }";
    let set = "set(this: any, x: any) { this.a = unknown(); }";
    let elem = "get(this: any) { this[0] = unknown(); return 1; }";
    let (a, e) = ("o.a.witness()", "o[0].witness()");
    let read = "console.log(o.constructor);";
    for (holder, k, half, birth, lookup, end) in [
        ("Object", "\"constructor\"", get, O, read, a),
        ("Object", "key(\"constr\", \"uctor\")", get, O, read, a),
        ("Object", "\"constructor\"", set, O, "o.constructor = 5;", a),
        ("Array", "\"zork\"", elem, ARR, "console.log(o.zork);", e),
        ("Array", "unknown()", elem, ARR, "console.log(o.zork);", e),
        (
            "Array",
            "\"zork\"",
            elem,
            ARR,
            "console.log(o[unknown()]);",
            e,
        ),
    ] {
        let define = format!(
            "Object.defineProperty({holder}.prototype, {k}, {{ {half}, configurable: true }});"
        );
        lost(
            &format!("{ext}{define}"),
            birth,
            lookup,
            &format!("console.log({end});"),
        );
    }
    // Nothing asks for the key: the facts stay.
    let src = format!(
        "{ext}{CELL}{O} Object.defineProperty(Object.prototype, \"constructor\", {{ {get}, configurable: true }});
        console.log({a});"
    );
    assert!(proven(&src));
}

/// The `length` of an array the runtime makes is a Number (10.4.2), so an
/// element read under it runs no accessor of a name.
/// Control `hostlen`: it may be any primitive.
#[test]
fn the_length_of_a_runtime_array_is_an_index_key() {
    let zork = r#"Object.defineProperty(Array.prototype, "zork", {
        get(this: any) { this[0] = unknown(); return 1; }, configurable: true });"#;
    for len in ["process.argv.length", "Reflect.ownKeys(o).length"] {
        let src = format!("{CELL}{ARR}{zork} const q = o[{len}]; console.log(o[0].witness());");
        assert!(proven(&src), "{len}");
        // The own-keys result's `length` was a Number before the rule.
        if len != "process.argv.length" {
            continue;
        }
        let off = facts_with(
            &src,
            FactsConfig {
                sabotage: Some("hostlen".into()),
                ..FactsConfig::default()
            },
        );
        let site = off.sites.iter().find(|s| s.key == "witness").unwrap();
        assert!(matches!(site.verdict, crate::Verdict::No(_)), "off {len}");
    }
}

/// The formatter shows an array's own properties and its holes. Of the chain
/// it gets `[util.inspect.custom]` and `@@toStringTag` alone (node
/// lib/internal/util/inspect.js `formatValue`, `formatRaw`), so an accessor
/// under a String runs for no array it shows. (The analysis keeps no shape for
/// an accessor's computed key: one of an unknown String counts as one that may
/// be a Symbol, and runs.)
fn printed(birth: &str, holder: &str, key: &str, print: &str) -> bool {
    proven(&format!(
        "import {{ inspect }} from \"util\";
        {CELL}class H {{ f: any = new V(); }} const v: any = new H(); const o: any = {birth};
        Object.defineProperty({holder}, {key}, {{
            get(this: any) {{ this[0].f = unknown(); return undefined; }}, configurable: true }});
        {print} console.log(v.f.witness());"
    ))
}

#[test]
fn printing_an_array_runs_no_accessor_of_a_string_key() {
    for birth in ["[v]", "[v, , 1]"] {
        for print in ["o", "[o]", "{ o }", "1, o"] {
            let print = format!("console.log({print});");
            for key in ["\"zork\"", "\"constructor\""] {
                assert!(
                    printed(birth, "Array.prototype", key, &print),
                    "{key} {print}"
                );
            }
        }
    }
}

#[test]
fn printing_an_array_runs_the_accessors_the_formatter_gets() {
    for holder in ["Array.prototype", "Object.prototype"] {
        for key in [
            "Symbol.toStringTag",
            "inspect.custom",
            "Symbol.for(\"nodejs.util.inspect.custom\")",
            "unknown()",
        ] {
            for print in [
                "console.log(o);",
                "console.log([o]);",
                "console.log({ o });",
                "console.log(\"%o\", o);",
                "console.log(inspect(o));",
            ] {
                assert!(
                    !printed("[v]", holder, key, print),
                    "{holder} {key} {print}"
                );
            }
        }
    }
}

/// An argument a format specifier may consume is converted (ToString,
/// ToNumber, JSON.stringify): those lookups are the conversion's.
#[test]
fn a_format_specifier_runs_the_accessors_of_its_conversion() {
    for (key, spec) in [("toString", "%s"), ("join", "%d"), ("toJSON", "%j")] {
        let print = format!("console.log(\"{spec}\", o);");
        let key = format!("\"{key}\"");
        assert!(
            !printed("[v]", "Array.prototype", &key, &print),
            "{key} {print}"
        );
    }
}
