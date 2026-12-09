//! Native function properties retain ordinary fields. These key-isolation
//! and mutation controls also exercise the named, numeric and computed
//! write paths through defineProperty, Object.assign and Reflect.set.
use super::*;

/// The read sites under `key` on the line holding `marker`.
fn at<'a>(pf: &'a ProgramFacts, src: &str, marker: &str, key: &str) -> Vec<&'a SiteFacts> {
    let m = src
        .find(marker)
        .unwrap_or_else(|| panic!("marker {marker}"));
    let start = src[..m].rfind('\n').map_or(0, |i| i + 1) as u32;
    let s: Vec<_> = (pf.sites.iter())
        .filter(|s| !s.is_call && s.key == key && (start..m as u32).contains(&s.byte_offset))
        .collect();
    assert!(!s.is_empty(), "no `{key}` site on the {marker} line");
    s
}

fn verdicts(pf: &ProgramFacts, src: &str, marker: &str, key: &str) -> String {
    let s = at(pf, src, marker, key);
    format!(
        "{:?}",
        s.iter()
            .map(|s| (&s.receivers, &s.verdict))
            .collect::<Vec<_>>()
    )
}

fn proven(pf: &ProgramFacts, src: &str, marker: &str, key: &str) -> bool {
    (at(pf, src, marker, key).iter()).all(|s| !matches!(s.verdict, Verdict::No(_)))
}

fn unproven(pf: &ProgramFacts, src: &str, marker: &str, key: &str) -> bool {
    (at(pf, src, marker, key).iter()).all(|s| matches!(s.verdict, Verdict::No(_)))
}

/// A program object kept on a native function value (an R1 field).
const BOX: &str = "class Box { n: number; constructor() { this.n = 1; } }\n\
    const f: any = [1, 2].map;\n\
    f.cache = new Box();\n";

/// What an array's computed read may be: an element or an `Array.prototype`
/// method (the anonymous native), the receiver of tsc's `node.jsDoc = v`.
const NODES: &str = "class Node { kind: number; constructor() { this.kind = 0; } }\n\
    const nodes: any = [new Node()];\n\
    const node = nodes[process.argv[2] ?? \"0\"];\n";

/// Site test 1: a declared key of one native (`Math.max.call`) replaced;
/// the read of another key on native function values (`cache`) keeps
/// the program's object. Main: every builtin function value is written,
/// `f.cache` is ⊤.
#[test]
fn a_declared_key_store_on_a_native_leaves_other_keys() {
    let src = format!(
        "{BOX}(Math.max as any).call = function () {{ return 0; }};\n\
         console.log(f.cache.n); // SITE-A\n"
    );
    let pf = facts(&src);
    assert!(
        proven(&pf, &src, "// SITE-A", "n"),
        "{}",
        verdicts(&pf, &src, "// SITE-A", "n")
    );
}

/// Site test 2 (tsc's shape, `node.jsDoc = v`): a store under a named key
/// into what may be an anonymous native writes that key only.
#[test]
fn a_named_store_into_a_maybe_native_leaves_other_keys() {
    let src = format!(
        "{BOX}{NODES}node.jsDoc = [1];\n\
         console.log(f.cache.n); // SITE-B\n"
    );
    let pf = facts(&src);
    assert!(
        proven(&pf, &src, "// SITE-B", "n"),
        "{}",
        verdicts(&pf, &src, "// SITE-B", "n")
    );
}

/// Twin: the store into what may be an anonymous native names `cache`
/// itself: the read sees the stored value (or is unproven).
#[test]
fn twin_the_stored_key_is_read() {
    let src = format!(
        "{BOX}{NODES}node.cache = [1];\n\
         console.log(f.cache.n); // SITE-C\n"
    );
    let pf = facts(&src);
    assert!(
        stored_or_unproven(&pf, &src, "// SITE-C"),
        "{}",
        verdicts(&pf, &src, "// SITE-C", "n")
    );
}

/// Twin: a computed key may name `cache`.
#[test]
fn twin_a_computed_key_store_may_name_every_key() {
    let src = format!(
        "{BOX}{NODES}node[process.argv[3] ?? \"k\"] = [1];\n\
         console.log(f.cache.n); // SITE-D\n"
    );
    let pf = facts(&src);
    assert!(
        stored_or_unproven(&pf, &src, "// SITE-D"),
        "{}",
        verdicts(&pf, &src, "// SITE-D", "n")
    );
}

/// Twin: the store naming `cache` comes after the read in program order,
/// in a later iteration and from a later call: the read made before turns
/// its stored alternatives once the later write arrives.
#[test]
fn twin_a_later_store_reaches_an_earlier_read() {
    let src = format!(
        "{BOX}{NODES}function later(x: any) {{ x.cache = [1]; }}\n\
         for (let i = 0; i < 2; i++) {{\n\
           console.log(f.cache.n); // SITE-E\n\
           if (i > 0) later(node);\n\
         }}\n"
    );
    let pf = facts(&src);
    assert!(
        stored_or_unproven(&pf, &src, "// SITE-E"),
        "{}",
        verdicts(&pf, &src, "// SITE-E", "n")
    );
}

/// Site test 3: an element store into what may be an anonymous native
/// writes its element (numeric) keys, never `cache`. (Its twin, a computed
/// read of a native, is unproven without any store: the read may yield a
/// `Function.prototype` member.)
#[test]
fn an_element_store_into_a_maybe_native_leaves_named_keys() {
    let src = format!(
        "{BOX}{NODES}node[0] = [1];\n\
         console.log(f.cache.n); // SITE-F\n"
    );
    let pf = facts(&src);
    assert!(
        proven(&pf, &src, "// SITE-F", "n"),
        "{}",
        verdicts(&pf, &src, "// SITE-F", "n")
    );
}

/// STR2J: a read that must not be proven unless its receivers name
/// `class` (the value the program put there).
fn proven_wrong(pf: &ProgramFacts, src: &str, marker: &str, key: &str, class: &str) -> bool {
    (at(pf, src, marker, key).iter()).any(|s| {
        !matches!(s.verdict, Verdict::No(_)) && !s.receivers.iter().any(|r| r.contains(class))
    })
}

/// A twin's read: unproven, or proven with the stored array literal `[1]`
/// among its receivers. A store into a builtin function value is an own
/// data key of that value (OrdinarySet, 10.1.9.2), so the solver may follow
/// the stored value to the read instead of giving it to the runtime.
fn stored_or_unproven(pf: &ProgramFacts, src: &str, marker: &str) -> bool {
    unproven(pf, src, marker, "n") || !proven_wrong(pf, src, marker, "n", "[lit#")
}

/// STR2J twins: writes into what may be an anonymous native that are not
/// plain assignments, or reach the read late. Each names `cache` (or the
/// key read), so the read stays unproven or names the stored value.
fn twin(case: &str, write: &str, read: &str) {
    let src = format!("{BOX}{NODES}{write}{read} // SITE-{case}\n");
    let pf = facts(&src);
    let m = format!("// SITE-{case}");
    assert!(
        stored_or_unproven(&pf, &src, &m),
        "{case}: {}",
        verdicts(&pf, &src, &m, "n")
    );
}

const READ: &str = "console.log(f.cache.n);";

#[test]
fn twin_define_property_named_key() {
    twin(
        "G1",
        "Object.defineProperty(node, \"cache\", { value: [1] });\n",
        READ,
    );
}

#[test]
fn twin_define_property_unknown_key() {
    twin(
        "G2",
        "Object.defineProperty(node, process.argv[3] ?? \"k\", { value: [1] });\n",
        READ,
    );
}

/// G3: a named accessor define writes `cache` alone (rule D3, ECMA-262
/// 10.1.6.3) and installs its getter under `cache`: the read sees what the
/// getter returns (the Array literal) beside the Box, so it may be proven,
/// but never without the getter's value (STR2J).
#[test]
fn twin_define_property_accessor() {
    let src = format!(
        "{BOX}{NODES}Object.defineProperty(node, \"cache\", {{ get() {{ return [1]; }} }});\n{READ} // SITE-G3\n"
    );
    let pf = facts(&src);
    assert!(
        unproven(&pf, &src, "// SITE-G3", "n")
            || !proven_wrong(&pf, &src, "// SITE-G3", "n", "[lit#"),
        "G3: {}",
        verdicts(&pf, &src, "// SITE-G3", "n")
    );
}

#[test]
fn twin_object_assign() {
    twin("G4", "Object.assign(node, { cache: [1] });\n", READ);
}

#[test]
fn twin_reflect_set() {
    twin("G5", "Reflect.set(node, \"cache\", [1]);\n", READ);
}

#[test]
fn twin_symbol_key() {
    twin(
        "G9",
        "const s = Symbol(\"k\");\n(f as any)[s] = new Box();\nnode[s] = [1];\n",
        "const v = (f as any)[s]; console.log(v.n);",
    );
}

#[test]
fn twin_element_store_meets_a_numeric_string_key() {
    twin(
        "G10",
        "(f as any)[\"0\"] = new Box();\nnode[0] = [1];\n",
        "const v = (f as any)[\"0\"]; console.log(v.n);",
    );
}

#[test]
fn twin_numeric_string_store_meets_an_element_read() {
    twin(
        "G10b",
        "(f as any)[0] = new Box();\nnode[\"0\"] = [1];\n",
        "const v = (f as any)[0]; console.log(v.n);",
    );
}

#[test]
fn twin_computed_key_of_two_literals() {
    twin(
        "G11",
        "const k = process.argv[3] ? \"cache\" : \"other\";\nnode[k] = [1];\n",
        READ,
    );
}

#[test]
fn twin_store_into_an_unknown_holder() {
    twin(
        "G12",
        "(globalThis as any).keep = f;\n\
         const h: any = (globalThis as any)[process.argv[3] ?? \"keep\"];\n\
         h.cache = [1];\n",
        READ,
    );
}

#[test]
fn twin_a_late_store_from_a_callback() {
    let src = format!(
        "{BOX}{NODES}for (let i = 0; i < 2; i++) {{\n\
           console.log(f.cache.n); // SITE-G13\n\
           if (i > 0) [0].forEach(() => {{ node.cache = [1]; }});\n\
         }}\n"
    );
    let pf = facts(&src);
    assert!(
        stored_or_unproven(&pf, &src, "// SITE-G13"),
        "{}",
        verdicts(&pf, &src, "// SITE-G13", "n")
    );
}

#[test]
fn twin_a_late_store_into_an_unknown_holder_from_a_callback() {
    let src = format!(
        "{BOX}{NODES}(globalThis as any).keep = f;\n\
         for (let i = 0; i < 2; i++) {{\n\
           console.log(f.cache.n); // SITE-G14\n\
           if (i > 0) [0].forEach(() => {{\n\
             const h: any = (globalThis as any)[process.argv[3] ?? \"keep\"];\n\
             h.cache = [1];\n\
           }});\n\
         }}\n"
    );
    let pf = facts(&src);
    assert!(
        unproven(&pf, &src, "// SITE-G14", "n"),
        "{}",
        verdicts(&pf, &src, "// SITE-G14", "n")
    );
}

/// The read of `.n` on the line holding `marker` is proven and its
/// receivers name the array literal `[1]` the given prototype holds (the
/// one array literal reaching the read: `[lit#`), never that prototype
/// object itself (`{lit#`). A prototype change is OrdinarySetPrototypeOf
/// (ECMA-262 10.1.2): it writes no own property of the builtin function,
/// so the read is that function's own fields, the given prototype's member
/// (10.1.8.1 OrdinaryGet) and `Function.prototype`'s chain, exactly
/// (SETPROTO-NOSEED; `PERRY_FACTS_E6NOSEED=0` seeds every field and leaves
/// the read unproven).
fn reads_the_given_member(pf: &ProgramFacts, src: &str, marker: &str) -> bool {
    (at(pf, src, marker, "n").iter()).all(|s| {
        !matches!(s.verdict, Verdict::No(_))
            && s.receivers.iter().any(|r| r.contains("[lit#"))
            && !s.receivers.iter().any(|r| r.contains("{lit#"))
    })
}

/// The prototype of what may be `f` replaced: an inherited read of `f`
/// yields the new prototype's member.
#[test]
fn set_prototype_of_reaches_inherited_reads() {
    let src = format!(
        "{BOX}{NODES}Object.setPrototypeOf(node, {{ other: [1] }});\n\
         console.log((f as any).other.n); // SITE-G7\n"
    );
    let pf = facts(&src);
    assert!(
        reads_the_given_member(&pf, &src, "// SITE-G7"),
        "{}",
        verdicts(&pf, &src, "// SITE-G7", "n")
    );
}

/// Control for the two tests around it: without the prototype change no
/// array reaches `f.other`.
#[test]
fn without_a_prototype_change_no_member_is_inherited() {
    let src = format!(
        "{BOX}{NODES}const p: any = {{ other: [1] }};\n\
         console.log(p.other, (f as any).other.n); // SITE-G7c\n"
    );
    let pf = facts(&src);
    assert!(
        (at(&pf, &src, "// SITE-G7c", "n").iter())
            .all(|s| !s.receivers.iter().any(|r| r.contains("[lit#"))),
        "{}",
        verdicts(&pf, &src, "// SITE-G7c", "n")
    );
}

/// A declared own member deleted: the read falls to the prototype chain.
#[test]
fn delete_of_a_declared_member_falls_to_the_chain() {
    let src = format!(
        "{BOX}{NODES}Object.setPrototypeOf(node, {{ length: [1] }});\n\
         delete node.length;\n\
         console.log((f as any).length.n); // SITE-G6\n"
    );
    let pf = facts(&src);
    assert!(
        reads_the_given_member(&pf, &src, "// SITE-G6"),
        "{}",
        verdicts(&pf, &src, "// SITE-G6", "n")
    );
}

/// A store on `Function.prototype`: every builtin function value inherits
/// it.
#[test]
fn a_function_prototype_store_reaches_builtin_function_values() {
    let src = format!(
        "{BOX}(Function.prototype as any).other = [1];\n\
         console.log((Math.max as any).other.n); // SITE-G8\n\
         console.log((f as any).other.n); // SITE-G8b\n"
    );
    let pf = facts(&src);
    for m in ["// SITE-G8", "// SITE-G8b"] {
        assert!(
            !proven_wrong(&pf, &src, m, "n", "Array"),
            "{m}: {}",
            verdicts(&pf, &src, m, "n")
        );
    }
}

#[test]
fn twin_object_assign_of_a_getter() {
    twin(
        "G4b",
        "Object.assign(node, { get cache() { return [1]; } });\n",
        READ,
    );
}

#[test]
fn twin_object_assign_of_a_computed_key() {
    twin(
        "G4c",
        "Object.assign(node, { [process.argv[3] ?? \"k\"]: [1] });\n",
        READ,
    );
}

#[test]
fn twin_object_assign_of_a_key_added_later() {
    twin(
        "G4d",
        "const src: any = {};\nObject.assign(node, src);\nsrc.cache = [1];\nObject.assign(node, src);\n",
        READ,
    );
}

/// Site test: `Object.assign` into what may be an anonymous native writes
/// the source's keys only.
#[test]
fn an_object_assign_into_a_maybe_native_leaves_other_keys() {
    let src = format!(
        "{BOX}{NODES}Object.assign(node, {{ jsDoc: [1] }});\n\
         console.log(f.cache.n); // SITE-G4e\n"
    );
    let pf = facts(&src);
    assert!(
        proven(&pf, &src, "// SITE-G4e", "n"),
        "{}",
        verdicts(&pf, &src, "// SITE-G4e", "n")
    );
}

/// `__proto__` assigned on what may be `f`: an inherited read of `f`
/// yields the new prototype's member.
#[test]
fn a_proto_store_reaches_inherited_reads() {
    let src = format!(
        "{BOX}{NODES}node.__proto__ = {{ other: [1] }};\n\
         console.log((f as any).other.n); // SITE-G7b\n"
    );
    let pf = facts(&src);
    assert!(
        !proven_wrong(&pf, &src, "// SITE-G7b", "n", "[lit#"),
        "{}",
        verdicts(&pf, &src, "// SITE-G7b", "n")
    );
}

/// ToPrimitive of a built-in function value (ECMA-262 7.1.1.1
/// OrdinaryToPrimitive): it has no own `@@toPrimitive`, `toString` or
/// `valueOf`, so the calls are `Function.prototype.toString` (20.2.3.5, a
/// String, its `this` handed to nobody) and `Object.prototype.valueOf`
/// (20.1.3.7, returns `this`): nothing of the function escapes. Control:
/// once `Function.prototype` reached unknown code and the program stores
/// into ⊤, its `toString` may be any function, which then holds the
/// receiver. Only a program store can write it: unknown code (the runtime
/// and the host, closed world, owner 2026-11-14) never writes an intrinsic
/// it is handed (owner premise 2026-11-19).
fn to_primitive_src(control: &str) -> String {
    format!(
        "{BOX}{control}\n\
         const s: any = \"abc\".at;\n\
         (s as any).cache = new Box();\n\
         console.log(\"\" + s, `${{s}}`, String(s));\n\
         console.log(s.cache.n); // SITE-TP\n"
    )
}

#[test]
fn to_primitive_of_a_builtin_function_calls_the_intrinsic_methods() {
    let src = to_primitive_src("");
    let pf = facts(&src);
    assert!(
        proven(&pf, &src, "// SITE-TP", "n"),
        "{}",
        verdicts(&pf, &src, "// SITE-TP", "n")
    );
    // `Function.prototype` handed to unknown code, which does not write it;
    // a later call of that code with no argument does not give it back (a
    // realm function holds no state of its own: what a call returns is
    // reached from its arguments): the program's computed store into that
    // result writes no `toString` of it.
    let src = to_primitive_src(
        "const u: any = (globalThis as any)[process.argv[2]];\n\
         u(Function.prototype);\n\
         const w: any = u();\n\
         w[process.argv[3]] = u();",
    );
    let pf = facts(&src);
    assert!(
        proven(&pf, &src, "// SITE-TP", "n"),
        "{}",
        verdicts(&pf, &src, "// SITE-TP", "n")
    );
    // Control: unknown code may hand `Function.prototype` back (`Object(x)`
    // returns `x`): a computed program store into that result may write its
    // `toString` with an unknown function, which then holds the receiver.
    let src = to_primitive_src(
        "const u: any = (globalThis as any)[process.argv[2]];\n\
         const w: any = u(Function.prototype);\n\
         w[process.argv[3]] = u();",
    );
    let pf = facts(&src);
    assert!(
        unproven(&pf, &src, "// SITE-TP", "n"),
        "{}",
        verdicts(&pf, &src, "// SITE-TP", "n")
    );
}
