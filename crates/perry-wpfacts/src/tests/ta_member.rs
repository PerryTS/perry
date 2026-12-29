//! Method calls on typed arrays the realm makes (R-TA-MEMBER).
use super::*;

fn solve(src: &str, cfg: FactsConfig) -> ProgramFacts {
    let pf = facts_with(
        src,
        FactsConfig {
            diagnostics: true,
            ..cfg
        },
    );
    assert!(!pf.stats.aborted, "{src}");
    pf
}

fn sabotaged(c: &str) -> FactsConfig {
    FactsConfig {
        sabotage: Some(c.to_string()),
        ..FactsConfig::default()
    }
}

/// Fact `name` of the last `.key(..)` call of the text: `1` or `0(<why>)`.
fn fact(pf: &ProgramFacts, key: &str, name: &str) -> String {
    let at = |l: &str| -> Option<u32> {
        let l = l.strip_prefix("# method_site module=0 site=callee:")?;
        let (at, rest) = l.split_once(' ')?;
        rest.starts_with(&format!("key={key} "))
            .then(|| at.parse().ok())?
    };
    let line = pf.rep_probe.iter().filter(|l| at(l).is_some());
    let line = line
        .max_by_key(|l| at(l))
        .unwrap_or_else(|| panic!("no call of {key}"));
    let (_, v) = line.split_once(&format!(" {name}=")).expect("the fact");
    match v.strip_prefix("0(") {
        Some(why) => format!("0({})", &why[..why.find(')').expect("a reason")]),
        None => v[..1].to_string(),
    }
}

/// `map` and `filter` of a Buffer make a Buffer, whose `subarray`, `slice`
/// and `fill` are `Buffer.prototype`'s; `with`, `toSorted` and `toReversed`
/// make a Uint8Array, as every method of another kind does. (The species of a
/// Buffer is an unknown constructor: its results are beside the Buffer.)
#[test]
fn a_buffer_maps_and_filters_to_a_buffer() {
    // May the receiver of the last call be a Buffer?
    let made = |recv: &str, m: &str, cfg| {
        let s = format!(
            "function main() {{ const b: any = {recv}; return b.{m}.fill(0); }}\nconsole.log(main());"
        );
        let text = solve(&s, cfg).dump_text();
        let line = text
            .lines()
            .find(|l| l.starts_with("S ") && l.contains(" .fill call=1"));
        let line = line.unwrap_or_else(|| panic!("no call: {s}"));
        line.contains("obj:Buffer@")
    };
    for m in ["map((x: number) => x)", "filter((x: number) => x > 1)"] {
        let buffer = "Buffer.from([1, 2])";
        assert!(made(buffer, m, FactsConfig::default()), "{m}");
        assert!(!made(buffer, m, sabotaged("tamember:1b")), "{m}");
        assert!(!made("new Int8Array(2)", m, FactsConfig::default()), "{m}");
    }
    for m in ["with(0, 1)", "toSorted()", "toReversed()"] {
        let of = made("Buffer.from([1, 2])", m, FactsConfig::default());
        assert!(!of, "{m}");
    }
}

const MEMBER: &str = "typed_array_member_or_nullish";

/// `main` gets a typed array `v` from `made`, runs `also` and calls `call` on
/// `v`. (A local whose declaration shows its kind has its `slice` lowered to
/// an array operation, which is no member call.)
fn program(top: &str, make: &str, also: &str, call: &str) -> String {
    format!(
        "{top}\nfunction made(i: number): any {{ return {make}; }}\nfunction main(i: number) {{ const v: any = made(i); {also} return {call}; }}\nconsole.log(main(process.argv.length));"
    )
}

/// The verdict of the last call of `key` and the site's member fact, which
/// must say the same.
fn proven(src: &str, key: &str, cfg: FactsConfig) -> bool {
    let pf = solve(src, cfg);
    let last = pf.sites.iter().filter(|s| s.key == key && s.is_call);
    let last = last
        .max_by_key(|s| s.byte_offset)
        .unwrap_or_else(|| panic!("no call: {src}"));
    let member = fact(&pf, key, MEMBER) == "1";
    assert_eq!(member, last.verdict == Verdict::NativeMember, "{src}");
    member
}

const CALLS: [(&str, &str); 8] = [
    ("set", "v.set([1], 1)"),
    ("subarray", "v.subarray(1)"),
    ("slice", "v.slice(1)"),
    ("fill", "v.fill(1)"),
    ("copyWithin", "v.copyWithin(0, 1)"),
    ("sort", "v.sort()"),
    ("indexOf", "v.indexOf(1)"),
    ("map", "v.map((x: any) => x)"),
];

#[test]
fn a_method_of_every_kind_is_the_shared_one() {
    for kind in crate::builtins::TYPED_ARRAYS {
        for (key, call) in CALLS {
            let s = program("", &format!("new {kind}(4)"), "", call);
            assert!(proven(&s, key, FactsConfig::default()), "{kind} {key}");
        }
    }
    // Results of built-ins, two kinds together, a nullish value beside them.
    for make in [
        "new Uint8Array(4).subarray(1)",
        "new Int16Array(4).slice(1)",
        "Uint8Array.from([1, 2])",
        "new TextEncoder().encode('ab')",
        "i > 5 ? new Int8Array(2) : new Float64Array(2)",
        "i > 5 ? null : new Int8Array(2)",
        "i > 5 ? undefined : new Int8Array(2)",
    ] {
        let s = program("", make, "", "v.fill(1)");
        assert!(proven(&s, "fill", FactsConfig::default()), "{make}");
    }
    // A relinked constructor changes the statics, not the methods.
    let relinked = "Object.setPrototypeOf(Uint8Array, { from() {} });";
    let s = program(relinked, "new Uint8Array(4)", "", "v.fill(1)");
    assert!(proven(&s, "fill", FactsConfig::default()));
}

/// `(condition, top level, birth, statements, key, call)`: each program is
/// refused, and the control without that condition is not. Of conditions
/// joined by `+` each refuses the program by itself.
#[test]
fn each_condition_refuses_its_programs() {
    let u8 = "new Uint8Array(4)";
    let k = "process.argv[2]";
    let rows: Vec<(&str, String, &str, String, &str, &str)> = vec![
        ("2", "".into(), u8, "".into(), "toHex", "v.toHex()"),
        ("2", "".into(), u8, "".into(), "length", "v.length()"),
        (
            "3",
            "".into(),
            u8,
            "Object.defineProperty(v, 'fill', { get() { return () => 7; } });".into(),
            "fill",
            "v.fill(1)",
        ),
        (
            "3",
            "".into(),
            u8,
            "v.__defineGetter__('fill', () => () => 7);".into(),
            "fill",
            "v.fill(1)",
        ),
        (
            "3",
            "".into(),
            u8,
            format!("const o: any = {{}}; o[{k}] = () => 7; Object.assign(v, o);"),
            "fill",
            "v.fill(1)",
        ),
        // A prototype the model cannot name.
        (
            "3+5",
            "".into(),
            u8,
            format!("Object.setPrototypeOf(v, {k} as any);"),
            "fill",
            "v.fill(1)",
        ),
        (
            "4+4a",
            format!("(Object.getPrototypeOf(Uint8Array.prototype) as any)[{k}] = () => 7;"),
            u8,
            "".into(),
            "fill",
            "v.fill(1)",
        ),
        (
            "4+4a+5a",
            "Object.setPrototypeOf(Uint8Array.prototype, {});".into(),
            u8,
            "".into(),
            "fill",
            "v.fill(1)",
        ),
        (
            "5a",
            "Object.setPrototypeOf(Object.getPrototypeOf(Uint8Array.prototype), {});".into(),
            u8,
            "".into(),
            "fill",
            "v.fill(1)",
        ),
    ];
    for (c, top, make, also, key, call) in &rows {
        let s = program(top, make, also, call);
        assert!(!proven(&s, key, FactsConfig::default()), "{c}: {s}");
        assert!(
            proven(&s, key, sabotaged(&format!("tamember:{c}"))),
            "{c} off: {s}"
        );
        for one in c.split('+').filter(|one| one != c) {
            let off = sabotaged(&format!("tamember:{one}"));
            assert!(!proven(&s, key, off), "only {one} off: {s}");
        }
    }
}

/// Programs more than one condition refuses.
#[test]
fn a_member_that_may_be_another_is_refused() {
    let u8 = "new Uint8Array(4)";
    let ta = "Object.getPrototypeOf(Uint8Array.prototype)";
    let k = "process.argv[2]";
    let own = [
        "v.fill = () => 7;".to_string(),
        format!("v[{k}] = () => 7;"),
        "Object.defineProperty(v, 'fill', { value: () => 7 });".into(),
        format!("Object.defineProperty(v, {k}, {{ value: () => 7 }});"),
        "Object.assign(v, { fill: () => 7 });".into(),
        "Object.assign(v, JSON.parse(process.argv[2]));".into(),
        "Object.setPrototypeOf(v, { fill: () => 7 });".into(),
        "Reflect.setPrototypeOf(v, null);".into(),
        "v.__proto__ = { fill: () => 7 };".into(),
    ];
    for also in &own {
        let s = program("", u8, also, "v.fill(1)");
        assert!(!proven(&s, "fill", FactsConfig::default()), "{also}");
    }
    // The same key after the view has named its ArrayBuffer, and the control
    // without the definition.
    let buffer = "v.buffer;";
    let defined = format!("{buffer} Object.defineProperty(v, {k}, {{ value: () => 7 }});");
    let s = program("", u8, &defined, "v.fill(1)");
    assert!(!proven(&s, "fill", FactsConfig::default()), "{s}");
    let s = program("", u8, buffer, "v.fill(1)");
    assert!(proven(&s, "fill", FactsConfig::default()), "{s}");
    let shared = [
        format!("({ta} as any).fill = () => 7;"),
        format!("const p: any = {ta}; p.fill = () => 7;"),
        format!("({ta} as any)[{k}] = () => 7;"),
        format!("delete ({ta} as any).fill;"),
        format!("delete ({ta} as any)[{k}];"),
        format!("Object.defineProperty({ta}, 'fill', {{ get() {{ return () => 7; }} }});"),
        format!("Object.defineProperty({ta}, {k}, {{ value: () => 7 }});"),
        "(Uint8Array.prototype as any).fill = () => 7;".into(),
        format!("(Uint8Array.prototype as any)[{k}] = () => 7;"),
        "Object.assign(Uint8Array.prototype, { fill: () => 7 });".into(),
        "Object.defineProperty(Uint8Array.prototype, 'fill', { value: () => 7 });".into(),
        format!("(Object.prototype as any)[{k}] = () => 7;"),
        "Object.setPrototypeOf(Uint8Array.prototype, { fill() { return 7; } });".into(),
        format!("Object.setPrototypeOf({ta}, {{ fill() {{ return 7; }} }});"),
        // Through a value that may be one of the holders.
        "Object.setPrototypeOf((globalThis as any)[process.argv[2]].prototype, { fill: () => 7 });"
            .into(),
        "(globalThis as any)[process.argv[2]].prototype.fill = () => 7;".into(),
    ];
    for top in &shared {
        let s = program(top, u8, "", "v.fill(1)");
        assert!(!proven(&s, "fill", FactsConfig::default()), "{top}");
    }
    // Another prototype given at birth.
    let nt = "function F() {} F.prototype = { fill: () => 7 }; class X extends Uint8Array { fill(): any { return 7; } }";
    for make in [
        "Reflect.construct(Uint8Array, [2], F as any)",
        "Reflect.construct(Uint8Array, [2], X)",
        "Reflect.construct(Uint8Array, [2], i > 5 ? F as any : X)",
        "Reflect.construct(Uint8Array, [2], (F as any).bind(null))",
        "Reflect.construct(Uint8Array, [2], (globalThis as any)[process.argv[2]])",
        "Reflect.construct(X, [2], Uint8Array)",
        "new X(2)",
        "new Proxy(new Uint8Array(2), {})",
        "i > 5 ? [1] : new Uint8Array(2)",
        "i > 5 ? { fill: () => 7 } : new Uint8Array(2)",
        "i > 5 ? 'ab' : new Uint8Array(2)",
        "Buffer.from([1])",
        "Buffer.from([1]).map((x: number) => x)",
        "new (Buffer.from([1]) as any).constructor(2)",
        "(Buffer.from([1]) as any).constructor.from([1, 2])",
        "new (Buffer as any)(2)",
        "i > 5 ? Buffer.from([1]) : new Uint8Array(2)",
    ] {
        let pf = solve(&program(nt, make, "", "v.fill(1)"), FactsConfig::default());
        // A call on a Proxy is no member site at all.
        let site = pf.rep_probe.iter().any(|l| l.contains(" key=fill "));
        assert!(site || make.contains("Proxy"), "{make}");
        assert!(!site || fact(&pf, "fill", MEMBER) != "1", "{make}");
    }
}

/// The new target's prototype reaches the receiver late: no worklist order
/// keeps an answer given before.
#[test]
fn a_given_prototype_is_seen_in_every_order() {
    use crate::model::WlOrder;
    let top = "const hold: any[] = []; function late(f: any) { hold.push(f); } \
               function pick(): any { return hold[0]; } \
               function F() {} F.prototype = { fill: () => 7 };";
    let make = "Reflect.construct(Uint8Array, [2], pick())";
    for order in [
        None,
        Some(WlOrder::Fifo),
        Some(WlOrder::Lifo),
        Some(WlOrder::Shuffle(1)),
        Some(WlOrder::Shuffle(7)),
    ] {
        let run = |call: &str, sabotage: Option<&str>| {
            let s = format!(
                "{top}\nfunction main() {{ const v: any = {call}; late(F); return v.fill(1); }}\nlate(Uint8Array); console.log(main(), main());"
            );
            let cfg = FactsConfig {
                wl_order: order,
                sabotage: sabotage.map(str::to_string),
                ..FactsConfig::default()
            };
            proven(&s, "fill", cfg)
        };
        assert!(run("new Uint8Array(2)", None), "{order:?}");
        assert!(!run(make, None), "{order:?}");
    }
}
