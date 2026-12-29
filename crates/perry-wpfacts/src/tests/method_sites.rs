//! Method sites (`method_sites`): what the solve proves of the receiver of
//! a by-name method call.

use crate::FactsConfig;
use perry_hir::folded_call::{SITE_TYPED_ARRAY, SITE_TYPED_ARRAY_MEMBER_OR_NULLISH, Site};

const SRC: &str = r#"
class Sub extends Float64Array { tag(): string { return "s"; } }
class Holder { k: Float64Array = new Float64Array(2); run(): any { return this.k.fill(1); } }
function real(a: Float64Array): any { return a.fill(1); }
function folded(b: Float64Array): any { return b.at(0); }
function lied(c: Float64Array): any { return c.fill(2); }
function sub(d: Float64Array): any { return d.fill(3); }
function nullish(e: Float64Array): any { return e.fill(4); }
function mixed(f: Float64Array): any { return f.at(1); }
const t = new Float64Array(4);
real(t);
folded(t);
lied({ fill() { return "F"; } } as any);
sub(new Sub(2));
nullish(null as any);
mixed(t);
mixed([1, 2] as any);
new Holder().run();
"#;

fn solve(sabotage: Option<&str>) -> crate::ProgramFacts {
    let module = perry_parser::parse_typescript(SRC, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let cfg = FactsConfig {
        diagnostics: true,
        max_work: Some(50_000_000),
        sabotage: sabotage.map(str::to_string),
        ..FactsConfig::default()
    };
    crate::compute(&[("t.ts".to_string(), &hir)], &cfg)
}

/// The dump lines of the sites of method `key` whose line contains `part`.
fn lines(pf: &crate::ProgramFacts, key: &str, part: &str) -> Vec<String> {
    let key = format!(" key={key} ");
    pf.rep_probe
        .iter()
        .filter(|l| l.starts_with("# method_site ") && l.contains(&key) && l.contains(part))
        .cloned()
        .collect()
}

/// The member token of the call `text` (`this.k.fill(1)`: `fill`); SWC offsets
/// are 1-based.
fn member_at(text: &str) -> u32 {
    let start = SRC.find(text).expect("site in source");
    (start + text.rfind('.').expect("a member call") + 2) as u32
}

/// The exported record of the callee site at `text` (SWC offsets are
/// 1-based).
fn callee(pf: &crate::ProgramFacts, text: &str, key: &str) -> Option<u16> {
    assert_eq!(SRC.matches(text).count(), 1, "`{text}` names one site");
    let site = Site::Callee(member_at(text));
    pf.bindings_for("t.ts")
        .expect("module bindings")
        .method_sites
        .iter()
        .find(|(s, k, _)| *s == site && k == key)
        .map(|(_, _, flags)| *flags)
}

/// A receiver that holds only realm-born typed arrays has the fact: an
/// unfolded call by its callee offset, through a parameter and a field.
#[test]
fn a_typed_array_receiver_has_the_fact() {
    let pf = solve(None);
    // The member is the built-in too (R-TA-MEMBER).
    let both = SITE_TYPED_ARRAY | SITE_TYPED_ARRAY_MEMBER_OR_NULLISH;
    assert_eq!(callee(&pf, "a.fill(1)", "fill"), Some(both));
    assert_eq!(callee(&pf, "this.k.fill(1)", "fill"), Some(both));
}

/// A folded node (`b.at(0)` is `Expr::ArrayAt`) has a site of its own, named
/// by the local its receiver reads.
#[test]
fn a_folded_node_has_a_site() {
    let pf = solve(None);
    let at = lines(&pf, "at", "site=local:");
    assert!(
        at.iter().any(|l| l.contains(" typed_array=1 ")),
        "the folded `b.at(0)` is a proven site: {at:?}"
    );
    assert!(
        at.iter().any(|l| l.contains(" typed_array=0(")),
        "the folded `f.at(1)` also holds an Array: {at:?}"
    );
}

/// The annotation proves nothing: an ordinary object, a subclass instance,
/// `null` and a mixed receiver have no fact, each with its reason.
#[test]
fn a_lying_annotation_has_no_fact() {
    let pf = solve(None);
    for (text, why) in [
        ("c.fill(2)", "receiver:not-typed-array"),
        ("d.fill(3)", "receiver:dropped"),
        ("e.fill(4)", "receiver:primitive"),
    ] {
        assert_eq!(callee(&pf, text, "fill"), None, "{text}");
        let offset = member_at(text);
        let l = lines(&pf, "fill", &format!("site=callee:{offset} "));
        assert!(
            l.len() == 1 && l[0].contains(&format!(" typed_array=0({why}) ")),
            "{text}: {l:?}"
        );
    }
}

/// The negative control claims every site.
#[test]
fn the_sabotage_claims_every_site() {
    let pf = solve(Some("tasite"));
    for text in ["c.fill(2)", "d.fill(3)", "e.fill(4)"] {
        assert_eq!(callee(&pf, text, "fill"), Some(SITE_TYPED_ARRAY), "{text}");
    }
}

/// The Array-member fact (`SITE_ARRAY_MEMBER`): one method name per shape.
mod array_member {
    use crate::FactsConfig;

    const SRC: &str = r#"
class H { k: number[] = [1, 2, 3]; run(): any { return this.k.slice(1); } }
function folded(a: number[]): number { return a.indexOf(1); }
function chain(b: number[]): any { return b.fill(0); }
function own(c: number[]): any { return c.lastIndexOf(2); }
function lied(d: number[]): any { return d.includes(1); }
function nullish(e: number[]): any { return e.join(","); }
function popped(f: number[]): any { return f.pop(); }
const xs = [1, 2, 3];
folded(xs);
chain(xs);
popped(xs);
const o: any = [4, 5];
o.lastIndexOf = () => "OWN";
own(o);
lied({ length: 0, includes() { return "FAKE"; } } as any);
nullish(null as any);
new H().run();
"#;

    fn solve(sabotage: Option<&str>) -> crate::ProgramFacts {
        let module = perry_parser::parse_typescript(SRC, "t.ts").expect("parses");
        let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
        let cfg = FactsConfig {
            diagnostics: true,
            max_work: Some(50_000_000),
            sabotage: sabotage.map(str::to_string),
            ..FactsConfig::default()
        };
        crate::compute(&[("t.ts".to_string(), &hir)], &cfg)
    }

    /// The one dump line of the site of method `key`.
    fn line(pf: &crate::ProgramFacts, key: &str) -> String {
        let key = format!(" key={key} ");
        let l: Vec<&String> = pf
            .rep_probe
            .iter()
            .filter(|l| l.starts_with("# method_site ") && l.contains(&key))
            .collect();
        assert_eq!(l.len(), 1, "one site of{key}: {l:?}");
        l[0].clone()
    }

    /// The `name=` field of a dump line (its value up to the next space).
    fn field<'a>(l: &'a str, name: &str) -> &'a str {
        let at = format!(" {name}=");
        let start = l.find(&at).unwrap_or_else(|| panic!("no {name} in {l}")) + at.len();
        l[start..].split(' ').next().unwrap_or("")
    }

    /// An Array the program bore, with no own key of the name and no
    /// prototype write: the folded node by its local, the folded node by its
    /// receiver read, the unfolded call by its callee, `Expr::ArrayPop`.
    #[test]
    fn a_plain_array_site_is_a_member_site() {
        let pf = solve(None);
        for (key, site) in [
            ("indexOf", "site=local:"),
            ("slice", "site=callee:"),
            ("fill", "site=callee:"),
            ("pop", "site=local:"),
        ] {
            let l = line(&pf, key);
            assert!(l.contains(site) && field(&l, "array_member") == "1", "{l}");
        }
    }

    /// An own property of the name, an object behind the annotation and
    /// `null` are no member sites, each with its reason.
    #[test]
    fn an_unproven_receiver_is_no_member_site() {
        let pf = solve(None);
        for (key, why) in [
            ("lastIndexOf", "0(member:own-or-undescribed)"),
            ("includes", "0(receiver:not-array)"),
            ("join", "0(receiver:primitive)"),
        ] {
            let l = line(&pf, key);
            assert_eq!(field(&l, "array_member"), why, "{l}");
        }
        let exported = &pf.bindings_for("t.ts").expect("bindings").method_sites;
        for key in ["lastIndexOf", "includes", "join"] {
            assert!(
                !exported.iter().any(|(_, k, f)| k == key
                    && f & perry_hir::folded_call::SITE_ARRAY_MEMBER != 0),
                "{key} is exported as a member site"
            );
        }
    }

    /// The negative control claims every site.
    #[test]
    fn the_sabotage_claims_every_site() {
        let pf = solve(Some("arraysite"));
        for key in ["lastIndexOf", "includes", "join"] {
            let l = line(&pf, key);
            assert_eq!(field(&l, "array_member"), "1", "{l}");
        }
    }
}

/// Map / Set receivers (`SITE_MAP`, `SITE_SET`): a field that only ever holds
/// a realm-born Map has the Map fact at its folded `get` / `set` sites; a
/// parameter that is also handed an Array, an object or a Map subclass
/// instance has none; the sabotage claims every site.
mod collections {
    use crate::FactsConfig;
    use perry_hir::folded_call::{SITE_MAP, SITE_SET};

    const SRC: &str = r#"
class Sub extends Map<number, number> {}
class Holder {
  table: Map<string, number> = new Map<string, number>();
  seen: Set<number> = new Set<number>();
  run(k: string): any { this.table.set(k, 1); this.seen.add(2); return this.table.get(k); }
}
function onlyMaps(m: Map<number, number>): any { return m.get(1); }
function lied(m: Map<number, number>): any { return m.get(2); }
function subbed(m: Map<number, number>): any { return m.get(3); }
function sets(s: Set<number>): any { return s.has(4); }
new Holder().run("a");
onlyMaps(new Map<number, number>());
lied(new Map<number, number>());
lied([1, 2] as any);
lied({ get() { return 0; } } as any);
subbed(new Sub());
sets(new Set<number>());
sets(new Map<number, number>() as any);
"#;

    fn solve(sabotage: Option<&str>) -> crate::ProgramFacts {
        let module = perry_parser::parse_typescript(SRC, "t.ts").expect("parses");
        let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
        let cfg = FactsConfig {
            diagnostics: true,
            max_work: Some(50_000_000),
            sabotage: sabotage.map(str::to_string),
            ..FactsConfig::default()
        };
        crate::compute(&[("t.ts".to_string(), &hir)], &cfg)
    }

    /// The flags of every exported site of method `key`, sorted.
    fn flags(pf: &crate::ProgramFacts, key: &str) -> Vec<u16> {
        let mut out: Vec<u16> = pf
            .bindings_for("t.ts")
            .expect("module bindings")
            .method_sites
            .iter()
            .filter(|(_, k, _)| k == key)
            .map(|(_, _, f)| *f & (SITE_MAP | SITE_SET))
            .collect();
        out.sort_unstable();
        out
    }

    fn dump(pf: &crate::ProgramFacts, key: &str) -> Vec<String> {
        let key = format!(" key={key} ");
        pf.rep_probe
            .iter()
            .filter(|l| l.starts_with("# method_site ") && l.contains(&key))
            .cloned()
            .collect()
    }

    #[test]
    fn a_receiver_of_realm_born_collections_has_the_fact() {
        let pf = solve(None);
        // `this.table.set` and `this.seen.add`: one site each, proven.
        assert!(
            flags(&pf, "set").contains(&SITE_MAP),
            "{:?}",
            dump(&pf, "set")
        );
        assert!(
            flags(&pf, "add").contains(&SITE_SET),
            "{:?}",
            dump(&pf, "add")
        );
        // `get`: `this.table.get` and `onlyMaps` proven; `lied` (an Array, an
        // object) and `subbed` (a subclass instance) are not.
        let gets = dump(&pf, "get");
        assert_eq!(
            gets.iter().filter(|l| l.contains(" map=1 ")).count(),
            2,
            "{gets:?}"
        );
        assert_eq!(
            gets.iter().filter(|l| l.contains(" map=0(")).count(),
            2,
            "{gets:?}"
        );
        // `sets` also receives a Map: no Set fact.
        // A site without any fact is not exported.
        assert!(flags(&pf, "has").is_empty(), "{:?}", dump(&pf, "has"));
        assert!(
            dump(&pf, "has").iter().all(|l| l.contains(" set=0(")),
            "{:?}",
            dump(&pf, "has")
        );
    }

    #[test]
    fn the_sabotage_claims_every_site() {
        let pf = solve(Some("collsite"));
        for key in ["get", "has"] {
            for l in dump(&pf, key) {
                assert!(l.contains(" map=1 ") && l.contains(" set=1 "), "{l}");
            }
        }
    }
}

/// The direct Map call (`SITE_DIRECT_MAP`) on a receiver of any shape: a
/// binding that only ever holds a realm-born Map is certified like a field,
/// and a binding that also holds an object, or a Map with an own `get`, is
/// not.
mod direct_map {
    use crate::FactsConfig;
    use perry_hir::folded_call::{SITE_DIRECT_MAP, SITE_MAP, Site};

    const SRC: &str = r#"
const m: any = new Map();
let pick: any = new Map();
const owned: any = new Map();
owned.get = function (k: any) { return k; };
m.set("a", 1);
const v1 = m.get("a");
if (v1 === 1) pick = { get(k: any) { return k; } };
const v2 = pick.get("b");
const v3 = owned.get("c");
const r = (v1 === 1 ? m : m).get("d");
const h1 = m.has("e");
const d1 = m.delete("f");
const h2 = pick.has("g");
const h3 = owned.has("h");
"#;

    fn solve(sabotage: Option<&str>) -> crate::ProgramFacts {
        let module = perry_parser::parse_typescript(SRC, "t.ts").expect("parses");
        let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
        let cfg = FactsConfig {
            diagnostics: true,
            max_work: Some(50_000_000),
            sabotage: sabotage.map(str::to_string),
            ..FactsConfig::default()
        };
        crate::compute(&[("t.ts".to_string(), &hir)], &cfg)
    }

    /// The flags of the callee site of `text` (its last member token; SWC
    /// offsets are 1-based), 0 when none is exported.
    fn flags(pf: &crate::ProgramFacts, text: &str, key: &str) -> u16 {
        assert_eq!(SRC.matches(text).count(), 1, "`{text}` names one site");
        let start = SRC.find(text).expect("site in source");
        let at = (start + text.rfind('.').expect("a member call") + 2) as u32;
        pf.bindings_for("t.ts")
            .expect("module bindings")
            .method_sites
            .iter()
            .find(|(s, k, _)| *s == Site::Callee(at) && k == key)
            .map_or(0, |(_, _, f)| *f)
    }

    #[test]
    fn a_binding_of_realm_born_maps_is_a_direct_site() {
        let pf = solve(None);
        for (text, key) in [
            ("m.set(\"a\", 1)", "set"),
            ("m.get(\"a\")", "get"),
            ("m : m).get(\"d\")", "get"),
            ("m.has(\"e\")", "has"),
            ("m.delete(\"f\")", "delete"),
        ] {
            let f = flags(&pf, text, key);
            assert_eq!(
                f & (SITE_MAP | SITE_DIRECT_MAP),
                SITE_MAP | SITE_DIRECT_MAP,
                "{text}: {f}"
            );
        }
    }

    #[test]
    fn another_receiver_or_an_own_member_is_no_direct_site() {
        let pf = solve(None);
        for (text, key) in [
            ("pick.get(\"b\")", "get"),
            ("owned.get(\"c\")", "get"),
            ("pick.has(\"g\")", "has"),
        ] {
            let f = flags(&pf, text, key);
            assert_eq!(f & SITE_DIRECT_MAP, 0, "{text}: {f}");
        }
    }
}

/// MAPMIXED R-KIND-ARM (`SITE_DIRECT_MAP_ARM`): a receiver that holds
/// realm-born Maps beside ordinary objects (a literal, a class instance,
/// `Object.create(null)`) or primitives is certified on its Map arm; a Map
/// subclass (or a subclass of one), a Map with an own member, a WeakMap or a
/// function object beside the Maps is not.
mod map_arm {
    use crate::FactsConfig;
    use perry_hir::folded_call::{SITE_DIRECT_MAP, SITE_DIRECT_MAP_ARM, Site};

    const SRC: &str = r#"
class St { get(k: any) { return k; } set(k: any, v: any) { return this; } }
class SubMap extends Map { get(k: any) { return 1; } }
class Sub2 extends SubMap {}
const lit: any = { get(k: any) { return k; }, set(k: any, v: any) { return this; } };
const own: any = new Map();
own.get = function (k: any) { return k; };
function fo() {}
const p0: any[] = [lit, new Map()];
const p1: any[] = [new St(), new Map(), Object.create(null)];
const p2: any[] = [new Map(), undefined, "s"];
const p3: any[] = [new SubMap(), lit];
const p4: any[] = [new Sub2(), lit];
const p5: any[] = [own, lit];
const p6: any[] = [new WeakMap(), new Map()];
const p7: any[] = [fo, new Map()];
const i = Math.random() < 0.5 ? 1 : 0;
const r0 = p0[i]; r0.set("a", 1); const g0 = r0.get("a");
const r1 = p1[i]; const g1 = r1.get("b");
const r2 = p2[i]; const g2 = r2.get("c");
const r3 = p3[i]; const g3 = r3.get("d");
const r4 = p4[i]; const g4 = r4.get("e");
const r5 = p5[i]; const g5 = r5.get("f");
const r6 = p6[i]; const g6 = r6.has("g");
const r7 = p7[i]; const g7 = r7.get("h");
"#;

    fn solve() -> crate::ProgramFacts {
        let module = perry_parser::parse_typescript(SRC, "t.ts").expect("parses");
        let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
        let cfg = FactsConfig {
            diagnostics: true,
            max_work: Some(50_000_000),
            ..FactsConfig::default()
        };
        crate::compute(&[("t.ts".to_string(), &hir)], &cfg)
    }

    /// The flags of the callee site of `text` (its last member token; SWC
    /// offsets are 1-based), 0 when none is exported.
    fn flags(pf: &crate::ProgramFacts, text: &str, key: &str) -> u16 {
        assert_eq!(SRC.matches(text).count(), 1, "`{text}` names one site");
        let start = SRC.find(text).expect("site in source");
        let at = (start + text.rfind('.').expect("a member call") + 2) as u32;
        pf.bindings_for("t.ts")
            .expect("module bindings")
            .method_sites
            .iter()
            .find(|(s, k, _)| *s == Site::Callee(at) && k == key)
            .map_or(0, |(_, _, f)| *f)
    }

    #[test]
    fn maps_beside_ordinary_objects_or_primitives_are_a_map_arm() {
        let pf = solve();
        for (text, key) in [
            ("r0.set(\"a\", 1)", "set"),
            ("r0.get(\"a\")", "get"),
            ("r1.get(\"b\")", "get"),
            ("r2.get(\"c\")", "get"),
        ] {
            let f = flags(&pf, text, key);
            assert_eq!(
                f & (SITE_DIRECT_MAP_ARM | SITE_DIRECT_MAP),
                SITE_DIRECT_MAP_ARM,
                "{text}: {f}"
            );
        }
    }

    #[test]
    fn a_builtin_subclass_an_own_member_or_another_kind_is_no_map_arm() {
        let pf = solve();
        for (text, key) in [
            ("r3.get(\"d\")", "get"),
            ("r4.get(\"e\")", "get"),
            ("r5.get(\"f\")", "get"),
            ("r6.has(\"g\")", "has"),
            ("r7.get(\"h\")", "get"),
        ] {
            let f = flags(&pf, text, key);
            assert_eq!(f & SITE_DIRECT_MAP_ARM, 0, "{text}: {f}");
        }
    }
}

/// The member facts beside `null` / `undefined` and over strings: a proven
/// family member holds them, a receiver with its own member, a relinked
/// chain, a Proxy or a program write under the key does not.
mod member_or_nullish {
    use crate::FactsConfig;
    use perry_hir::folded_call::*;

    fn flags(src: &str, key: &str) -> u16 {
        let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
        let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
        let cfg = FactsConfig {
            max_work: Some(50_000_000),
            ..FactsConfig::default()
        };
        let pf = crate::compute(&[("t.ts".to_string(), &hir)], &cfg);
        pf.bindings[0]
            .method_sites
            .iter()
            .filter(|(site, k, _)| matches!(site, Site::Callee(_)) && k == key)
            .map(|(_, _, f)| *f)
            .fold(0, |a, b| a | b)
    }

    fn call(values: &str, call: &str, key: &str) -> u16 {
        flags(
            &format!(
                "const vs: any[] = [{values}]; const i = Math.random() < 0.5 ? 1 : 0;\n\
                 const r: any = vs[i]; const out: any = r.{call};\n"
            ),
            key,
        )
    }

    #[test]
    fn a_nullish_value_beside_one_family_keeps_the_member() {
        for (value, text, key, exact, or_nullish) in [
            (
                "[1]",
                "push(1, 2)",
                "push",
                SITE_ARRAY_MEMBER,
                SITE_ARRAY_MEMBER_OR_NULLISH,
            ),
            (
                "new Set([1])",
                "has(1)",
                "has",
                SITE_SET,
                SITE_SET_MEMBER_OR_NULLISH,
            ),
            (
                "new Map()",
                "get(1)",
                "get",
                SITE_MAP,
                SITE_MAP_MEMBER_OR_NULLISH,
            ),
            (
                "\"s\"",
                "startsWith(\"s\")",
                "startsWith",
                SITE_STRING_MEMBER,
                SITE_STRING_MEMBER_OR_NULLISH,
            ),
        ] {
            let nullish = call(&format!("{value}, null"), text, key);
            assert_eq!(
                nullish & (exact | or_nullish),
                or_nullish,
                "{text}: {nullish}"
            );
            let only = call(&format!("{value}, {value}"), text, key);
            assert_ne!(only & or_nullish, 0, "{text}: {only}");
            let mixed = call(&format!("{value}, {{ {key}() {{}} }}"), text, key);
            assert_eq!(mixed & (exact | or_nullish), 0, "{text}: {mixed}");
        }
    }

    #[test]
    fn a_shadowed_member_holds_no_fact() {
        let any = SITE_ARRAY_MEMBER | SITE_ARRAY_MEMBER_OR_NULLISH;
        for setup in [
            "a.push = function () { return 0; };",
            "Object.setPrototypeOf(a, { push() { return 0; } });",
            "Object.defineProperty(a, \"push\", { get() { return () => 0; } });",
            "a.__defineGetter__(\"push\", () => () => 0);",
            "Object.defineProperty(a, String(process.argv[2]), { get() { return () => 0; } });",
        ] {
            let f = flags(
                &format!("const a: any = [1]; {setup} const n = a.push(1, 2);"),
                "push",
            );
            assert_eq!(f & any, 0, "{setup}: {f}");
        }
        let proxy = flags("const a: any = new Proxy([1], {}); a.push(1, 2);", "push");
        assert_eq!(proxy & any, 0, "{proxy}");
        // A subclass's own method, and an own member of its instance.
        for setup in [
            "class A extends Array<any> { push() { return 0; } } const a: any = new A();",
            "class A extends Array<any> {} const a: any = new A(); a.push = () => 0;",
            "class A extends Array<any> {} const a: any = new A(); Object.defineProperty(a, \"push\", { get() { return () => 0; } });",
        ] {
            let f = flags(&format!("{setup} const n = a.push(1, 2);"), "push");
            assert_eq!(f & any, 0, "{setup}: {f}");
        }
    }

    /// The runtime refuses a write to a built-in prototype's own member
    /// (DEC 250, a TypeError): after a caught one the member is still the
    /// built-in, and the fact holds.
    #[test]
    fn a_refused_prototype_write_keeps_the_fact() {
        let f = flags(
            "const a: any = [1]; try { (Array.prototype as any).push = () => 0; } catch {} a.push(1, 2);",
            "push",
        );
        assert_ne!(f & SITE_ARRAY_MEMBER, 0, "{f}");
    }
}
