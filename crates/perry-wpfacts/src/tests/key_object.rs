//! Rule R-KEY-OBJECT (ECMA-262 7.1.19 ToPropertyKey -> 7.1.1 ToPrimitive,
//! hint string -> 7.1.1.1 OrdinaryToPrimitive -> 20.1.3.6
//! Object.prototype.toString): an ordinary object used as a computed key,
//! with no `@@toPrimitive`, no `toString` but the intrinsic and no
//! `@@toStringTag` on its chain, is the one name "[object Object]". Each
//! `never` has a twin that runs: the sabotage (the rule off), a member that
//! changes the conversion, or the name itself being present.
use super::prim_eq::{hit_of, never, objs, runs, src};
use super::*;

/// `cache[k]` of an empty literal: a function only when the key may name a
/// member of Object.prototype (or the property the head adds).
fn read(decl: &str, key: &str) -> String {
    format!(
        r#"
{decl}
const cache: any = {{}};
function look(k: any) {{ const v = cache[k]; if (typeof v === "function") {{ holder.hit = {{ h: 1 }}; }} return v; }}
look({key});
"#
    )
}

fn sabotaged(head: &str) -> bool {
    let cfg = FactsConfig {
        sabotage: Some("keyobject".into()),
        ..FactsConfig::default()
    };
    let (top, n) = hit_of(&facts_with(&src(head), cfg));
    top || n > 0
}

const PLAIN: &str = "class S { n = 1; }";

#[test]
fn a_plain_instance_key_reads_one_name() {
    let head = read(PLAIN, "new S()");
    never(&head);
    assert!(sabotaged(&head), "sabotage keyobject: the general key");
    // The name itself is read.
    runs(&format!(
        r#"{head}
cache["[object Object]"] = () => 1; look(new S());"#
    ));
    // A literal and `new f()`.
    never(&read("", "{ a: 1 }"));
    never(&read(
        "function F(this: any) { this.a = 1; }",
        "new (F as any)()",
    ));
}

#[test]
fn strings_beside_objects_keep_their_names() {
    let head = read(PLAIN, r#"process.argv.length > 9 ? new S() : "void""#);
    never(&head);
    assert!(sabotaged(&head));
    runs(&format!("{head}\ncache.void = () => 1; look(\"void\");"));
}

#[test]
fn a_tostring_of_its_own_is_the_general_key() {
    // own method, inherited method, added later, own field
    runs(&read(
        r#"class S { toString() { return "constructor"; } }"#,
        "new S()",
    ));
    runs(&read(
        r#"class B { toString() { return "constructor"; } } class S extends B { n = 1; }"#,
        "new S()",
    ));
    runs(&read(
        &format!("{PLAIN}\n(S.prototype as any).toString = () => \"constructor\";"),
        "new S()",
    ));
    runs(&read(
        r#"class S { toString: any = () => "constructor"; }"#,
        "new S()",
    ));
    runs(&read(
        r#"class S { static make() { const s: any = new S(); s.toString = () => "constructor"; return s; } }"#,
        "S.make()",
    ));
}

#[test]
fn value_of_alone_changes_no_key() {
    // Hint string: toString first; the intrinsic returns a String, so the
    // key is still "[object Object]". The model's read of `toString` may
    // carry `undefined` beside the intrinsic, which probes `valueOf`: the
    // general key (sound, not exact).
    runs(&read(
        r#"class S { valueOf() { return "constructor"; } }"#,
        "new S()",
    ));
    // A toString that is no function: valueOf runs.
    runs(&read(
        r#"class S { toString: any = undefined; valueOf() { return "constructor"; } }"#,
        "new S()",
    ));
}

#[test]
fn to_primitive_and_to_string_tag_are_the_general_key() {
    runs(&read(
        r#"class S { [Symbol.toPrimitive]() { return "constructor"; } }"#,
        "new S()",
    ));
    for decl in [
        r#"class S { [Symbol.toStringTag] = "T"; }"#,
        r#"class S { get [Symbol.toStringTag]() { return "T"; } }"#,
        r#"class B { get [Symbol.toStringTag]() { return "T"; } } class S extends B { n = 1; }"#,
    ] {
        runs(&format!(
            r#"{}
cache["[object T]"] = () => 1; look(new S());"#,
            read(decl, "new S()")
        ));
    }
}

#[test]
fn an_unknown_key_write_onto_the_chain_is_the_general_key() {
    let any_key = r#"const names = ["a", "b"]; const kk: any = names[process.argv.length] + process.argv[1];"#;
    runs(&read(
        &format!("{PLAIN}\n{any_key}\nconst s: any = new S(); s[kk] = () => \"constructor\";"),
        "s",
    ));
    runs(&read(
        &format!("{PLAIN}\n{any_key}\n(S.prototype as any)[kk] = () => \"constructor\";"),
        "new S()",
    ));
}

#[test]
fn other_kinds_of_key_objects_stay_as_they_were() {
    // An Array joins, a function shows its source, a Date and a boxed
    // String have their own conversions, a Proxy runs its traps: any key.
    for key in [
        r#"["constructor"]"#,
        "() => 1",
        "new Date(0)",
        r#"new String("constructor")"#,
        r#"new Proxy({}, { get() { return () => "constructor"; } })"#,
    ] {
        runs(&read("", key));
    }
    // A null-prototype object has no toString: TypeError, no read. Not this
    // rule's object (its chain does not end at Object.prototype).
    let _ = facts(&src(&read("", "Object.create(null)")));
    // A Symbol key is itself.
    never(&read("", r#"Symbol("constructor")"#));
    // A class object is a function.
    runs(&read(
        r#"class S { static toString() { return "constructor"; } }"#,
        "S",
    ));
}

#[test]
fn a_replaced_object_prototype_to_string_is_refused_or_general() {
    // %Object.prototype% is replace-locked at run time; the model must not
    // claim the name while the program may have replaced the member.
    runs(&read(
        r#"(Object.prototype as any).toString = function () { return "constructor"; };"#,
        "{ a: 1 }",
    ));
}

#[test]
fn a_store_writes_the_one_name() {
    let store = |test: &str| {
        format!(
            r#"
{PLAIN}
const cache: any = {{}};
function put(k: any) {{ cache[k] = "v"; }}
put(new S());
if ({test}) {{ holder.hit = {{ h: 1 }}; }}
"#
        )
    };
    never(&store(r#"cache.foo === "v""#));
    assert!(sabotaged(&store(r#"cache.foo === "v""#)));
    runs(&store(r#"cache["[object Object]"] === "v""#));
}

#[test]
fn a_call_runs_the_one_name() {
    let call = |name: &str| {
        format!(
            r#"
{PLAIN}
const o: any = {{ {name}() {{ holder.hit = {{ h: 1 }}; }}, keep() {{ return 1; }} }};
function run(k: any) {{ o[k](); }}
run(new S());
"#
        )
    };
    never(&call("other"));
    assert!(sabotaged(&call("other")));
    runs(&call(r#""[object Object]""#));
}

#[test]
fn a_delete_still_removes_any_name() {
    let del = |name: &str| {
        format!(
            r#"
{PLAIN}
const o: any = {{ {name}: "v" }};
function drop(k: any) {{ delete o[k]; }}
drop(new S());
if (o[{name}] === undefined) {{ holder.hit = {{ h: 1 }}; }}
"#
        )
    };
    // Not this rule's yet: `delete o[k]` under an object key removes any
    // name, as before (sound).
    runs(&del(r#""a""#));
    runs(&del(r#""[object Object]""#));
}

#[test]
fn a_define_still_writes_any_name() {
    let def = |test: &str| {
        format!(
            r#"
{PLAIN}
const o: any = {{}};
function def(k: any) {{ Object.defineProperty(o, k, {{ value: "v" }}); }}
def(new S());
if ({test}) {{ holder.hit = {{ h: 1 }}; }}
"#
        )
    };
    // Not this rule's yet: `Object.defineProperty(o, k, d)` under an
    // object key defines any name, as before (sound).
    runs(&def(r#"o.foo === "v""#));
    runs(&def(r#"o["[object Object]"] === "v""#));
}

#[test]
fn an_object_that_changes_later_reads_the_general_key_too() {
    // The key object gets its toString after the first read ran.
    runs(&format!(
        r#"{}
const s: any = new S(); look(s); s.toString = () => "constructor"; look(s);"#,
        read(PLAIN, "new S()")
    ));
}

/// `k` computed stores, each with a key that is one of `m` instances of a class `depth`
/// prototypes deep; the solve's work.
fn routed_work(k: usize, m: usize, depth: usize) -> u64 {
    let mut s = String::from("class C0 { x = 1; }\n");
    for i in 1..depth {
        s += &format!("class C{i} extends C{} {{}}\n", i - 1);
    }
    let c = format!("new C{}()", depth - 1);
    s += &format!("let v: any = {c}; let w: any = {c}; const o: any = {{}};\n");
    for i in 0..m {
        s += &format!("if (process.argv.length < {i}) v = {c}; else w = {c};\n");
    }
    for i in 0..k {
        s += &format!("o[process.argv.length > {i} ? v : w] = {i};\n");
    }
    s += "console.log(Object.keys(o).length);\n";
    facts(&s).stats.work
}

/// Every registration of a (computed key, key object) pair on a link of the object's chain is
/// solver work, so the work limit sees the rule: what a longer chain adds grows with the pairs.
#[test]
fn registrations_are_work() {
    let (k, m, deep) = (30, 20, 10);
    let per_key = |d| routed_work(k, m, d) - routed_work(1, m, d);
    let (long, short) = (per_key(deep), per_key(1));
    let pairs = ((k - 1) * m) as u64;
    assert!(
        long >= short + pairs * (deep as u64 - 1),
        "{pairs} pairs: {long} vs {short}"
    );
}

/// ECMA-262 20.1.2.4 step 2 and B.2.2.2 step 3 convert the key of a define alone: the receiver
/// (and here the holder of the accessor) is used as it is, so its `toString` never runs.
fn define(member: &str, call: &str) -> String {
    format!(
        r#"
class Key {{ n = 1; {member} }}
class Holder {{ n = 1; get toString() {{ holder.a = {{ h: 1 }}; return () => "h"; }} }}
const o: any = new Holder();
{call};
"#
    )
}

#[test]
fn a_define_converts_its_key_alone() {
    for call in [
        // No function: with one, a key that may be any name gives `o` an
        // accessor of unknown code (R-ANNEXB-ANY), which may read
        // `o.toString`.
        "try { o.__defineGetter__(new Key() as any, 1 as any); } catch (e) {}",
        "try { o.__defineSetter__(new Key() as any, 1 as any); } catch (e) {}",
        "Object.defineProperty(o, new Key() as any, { value: 1 })",
        "Object.defineProperty(o, new Key() as any, { get: () => 1 })",
    ] {
        for member in [
            r#"get toString() { holder.hit = { h: 1 }; return () => "k"; }"#,
            r#"get [Symbol.toStringTag]() { holder.hit = { h: 1 }; return "k"; }"#,
        ] {
            let head = define(member, call);
            runs(&head);
            let (top, n) = objs(&facts(&src(&head)), "a");
            assert!(!top && n == 0, "the holder's toString ran: {call}");
        }
    }
}
