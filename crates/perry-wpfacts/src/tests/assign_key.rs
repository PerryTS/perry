//! Rule ASSIGN-KEY: `Object.assign(d, s)` Sets each own enumerable key of `s` on `d` (ECMA-262
//! 20.1.2.1 step 3.a.iii.2.b); on a builtin object without a refusing inherited property that is
//! CreateDataProperty (10.1.9.2 OrdinarySetWithOwnDescriptor), an own property that ends every
//! later lookup of the key on `d` (10.1.8.1 OrdinaryGet) before it reaches the prototype's member.
//! A key the model does not name (a JSON value's, a computed key, a getter's result, an unmodeled
//! source's) may be any name, so no member of `d` stays a `NativeMember`; a source whose keys are
//! all named, or all canonical numeric names (an Array's, a typed array's, a String wrapper's
//! indices), keeps the members those keys cannot name.
use super::*;

/// The verdicts of the method calls under `key`, in source order.
fn calls(src: &str, key: &str, sabotage: Option<&str>) -> Vec<Verdict> {
    let pf = facts_with(
        src,
        FactsConfig {
            sabotage: sabotage.map(str::to_string),
            ..FactsConfig::default()
        },
    );
    let mut s: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| s.key == key && s.is_call)
        .collect();
    s.sort_by_key(|s| (s.module, s.byte_offset));
    s.iter().map(|s| s.verdict.clone()).collect()
}

fn native(v: &[Verdict]) -> bool {
    !v.is_empty() && v.iter().all(|v| *v == Verdict::NativeMember)
}

fn none_native(v: &[Verdict]) -> bool {
    !v.is_empty() && v.iter().all(|v| matches!(v, Verdict::No(_)))
}

/// (birth, member key, call): one receiver per family of `derive::native_own_free`'s record arm.
const TARGETS: &[(&str, &str, &str)] = &[
    ("new Map()", "get", "o.get(1)"),
    ("new WeakMap()", "get", "o.get(o)"),
    ("new (Set as any)()", "has", "o.has(1)"),
    ("new WeakSet()", "has", "o.has(o)"),
    ("/a/", "test", "o.test('a')"),
    ("Promise.resolve(1)", "then", "o.then(() => 1)"),
    ("Buffer.from('ab')", "readUInt8", "o.readUInt8(0)"),
    ("new Uint8Array(4)", "fill", "o.fill(1)"),
    (
        "new DataView(new ArrayBuffer(8))",
        "getUint8",
        "o.getUint8(0)",
    ),
];

/// Copies whose source has a key the model does not name (`KEY`: the member's name).
const UNNAMED: &[&str] = &[
    "Object.assign(o, JSON.parse(process.argv[2]));",
    "Object.assign(o, { [process.argv[2]]: 1 });",
    "Object.assign(o, { get [process.argv[2]]() { return 1; } });",
    "const s: any = {}; s[process.argv[2]] = 1; Object.assign(o, s);",
    "Object.assign(o, eval(process.argv[2]));",
    "const p = o; Object.assign(p, JSON.parse(process.argv[2]));",
    "const f = (t: any) => Object.assign(t, JSON.parse(process.argv[2])); f(o);",
    "(globalThis as any)[process.argv[2]] = 1; Object.assign(o, globalThis);",
    "const f: any = Math.max; f[process.argv[2]] = 1; Object.assign(o, f);",
    "Object.assign(o, new Proxy({}, { ownKeys: () => [String(process.argv[2])], getOwnPropertyDescriptor: () => ({ value: 1, enumerable: true, configurable: true }) }));",
    "Object.assign(o, { get KEY() { return 1; } });",
    "Object.assign(o, { KEY: 1 });",
];

/// Copies whose keys cannot name the member.
const NAMED: &[&str] = &[
    "Object.assign(o, { other: 1 });",
    "Object.assign(o, { ['x_' + process.argv[2]]: 1 });",
    "Object.assign(o, new Uint8Array(2));",
    "Object.assign(o, [1, 2]);",
    "Object.assign(o, new String('ab'));",
    "Object.assign(o, 'ab');",
    "Object.assign(other, JSON.parse(process.argv[2]));",
];

/// The copy before the call, and after the first call (a proof holds for every run of the site).
fn programs(birth: &str, write: &str, call: &str, key: &str) -> [String; 2] {
    let w = write.replace("KEY", key);
    [
        format!(
            "function main() {{ const o: any = {birth}; const other: any = {birth}; {w} return {call}; }}\nconsole.log(main());"
        ),
        format!(
            "function main() {{ const o: any = {birth}; const other: any = {birth}; const r = {call}; {w} return [r, {call}]; }}\nconsole.log(main());"
        ),
    ]
}

/// One line per (target, copy, order): control, verdicts, and what was expected.
fn table(sabotage: Option<&str>) -> (Vec<String>, Vec<String>) {
    let (mut rows, mut bad) = (Vec::new(), Vec::new());
    for &(birth, key, call) in TARGETS {
        let control = calls(&programs(birth, "", call, key)[0], key, sabotage);
        let control = native(&control);
        for (list, shadows) in [(UNNAMED, true), (NAMED, false)] {
            for write in list {
                for (i, src) in programs(birth, write, call, key).iter().enumerate() {
                    let v = calls(src, key, sabotage);
                    let ok = match shadows {
                        true => none_native(&v),
                        // Never stronger than the control.
                        false => native(&v) == control,
                    };
                    let row = format!(
                        "{} {birth} | {write} | order {i} | control native {control} | {v:?}",
                        if ok { "ok " } else { "BAD" }
                    );
                    if !ok {
                        bad.push(row.clone());
                    }
                    rows.push(row);
                }
            }
        }
    }
    (rows, bad)
}

#[test]
fn a_copy_of_an_unnamed_key_onto_a_builtin_object_ends_its_native_members() {
    let (rows, bad) = table(None);
    eprintln!("{}", rows.join("\n"));
    assert!(bad.is_empty(), "\n{}", bad.join("\n"));
}

/// The controls the rows above rest on: without a copy each of these is a `NativeMember`, so a
/// row that expects one is no vacuous pass.
#[test]
fn the_receivers_of_the_copy_rows_are_native_members_without_a_copy() {
    for &(birth, key, call) in &TARGETS[..6] {
        let v = calls(&programs(birth, "", call, key)[0], key, None);
        assert!(native(&v), "{birth} {key}: {v:?}");
    }
}

/// Negative control (`assignkey`): without the copy's write record the JSON-keyed copy leaves
/// the Map's and the RegExp's member proven, which the table above must catch.
#[test]
fn assign_key_sabotage_is_caught() {
    for &(birth, key, call) in [TARGETS[0], TARGETS[4]].iter() {
        for src in programs(birth, UNNAMED[0], call, key) {
            let v = calls(&src, key, Some("assignkey"));
            assert!(
                native(&v),
                "sabotage must keep the false proof: {src}: {v:?}"
            );
            let v = calls(&src, key, None);
            assert!(none_native(&v), "{src}: {v:?}");
        }
    }
}

/// A subclass instance is a collection too (its [[MapData]] is the base constructor's): the copy
/// writes its own keys as it does a plain Map's.
#[test]
fn a_copy_onto_a_map_subclass_instance_ends_its_native_members() {
    for write in [
        "Object.assign(o, JSON.parse(process.argv[2]));",
        "o[process.argv[2]] = 1;",
    ] {
        let src = format!(
            "class M extends Map {{}}\nfunction main() {{ const o: any = new M(); {write} return o.get(1); }}\nconsole.log(main());"
        );
        let v = calls(&src, "get", None);
        assert!(none_native(&v), "{src}: {v:?}");
    }
}
