//! Rule R-KEY-UNION (`Model::strs_keys`; ECMA-262 7.1.19: a String key is
//! itself): the solver entries of a computed key (`00*`, `01*`, ..) are read,
//! written, called and defined under one shape, their union, and each
//! constant of the key under its own name.
use super::*;
use crate::model::{Atom, Key, Model};

/// The numbers of the classes `A<i>` whose field `p<i>` the reads of `v`
/// under `.tag` may see.
fn seen(src: &str) -> Vec<String> {
    seen_by(&facts(src))
}

/// `seen` with a union that lacks one of its entries (negative control).
fn seen_less(src: &str) -> Vec<String> {
    seen_by(&sabotaged(src, "keyunion-drop"))
}

fn sabotaged(src: &str, name: &str) -> ProgramFacts {
    facts_with(
        src,
        FactsConfig {
            sabotage: Some(name.into()),
            ..Default::default()
        },
    )
}

fn seen_by(pf: &ProgramFacts) -> Vec<String> {
    let mut r: Vec<String> = pf
        .sites
        .iter()
        .filter(|s| s.key == "tag" && !s.is_call)
        .flat_map(|s| s.receivers.iter())
        .map(|r| r.rsplit(':').next().unwrap_or(r).to_string())
        .filter(|r| r.len() == 1)
        .collect();
    r.sort();
    r.dedup();
    r
}

const CLASSES: &str = "class A { tag = 1; } class B { tag = 2; } class C { tag = 3; }
    class D { tag = 4; }
    const x = process.argv[2];
    const pick = process.argv.length;\n";

/// A key that is one of `parts`.
fn key(parts: &[&str]) -> String {
    let mut k = parts[parts.len() - 1].to_string();
    for (i, p) in parts.iter().enumerate().rev().skip(1) {
        k = format!("pick === {i} ? {p} : {k}");
    }
    format!("const k: string = {k};\n")
}

/// The keys of a string set of `consts` and prefixes.
fn keys_of(m: &mut Model, consts: &[&str], prefixes: &[String]) -> Vec<Key> {
    let mut v: Vec<Atom> = consts.iter().map(|c| m.atom(c)).collect();
    for p in prefixes {
        v.push(m.prefix_atom(p));
    }
    v.sort_unstable();
    v.dedup();
    let s = m.str_set(&v);
    let k = m.strs_keys(s);
    assert!(!k.any);
    k.keys.clone()
}

#[test]
fn the_prefixes_of_a_key_are_one_shape_and_each_constant_a_name() {
    let mut m = Model::default();
    let all: Vec<String> = (0..256).map(|i| format!("{i:02x}")).collect();
    let keys = keys_of(&mut m, &["get", "7"], &all);
    let named = keys.iter().filter(|k| matches!(k, Key::Named(_))).count();
    assert_eq!((keys.len(), named), (3, 2), "{keys:?}");
    let shape = *keys.iter().find(|k| matches!(k, Key::Any(_))).unwrap();
    // Every entry's names, none of the constants, no built-in member.
    for p in &all {
        assert!(m.key_may_name_str(shape, &format!("{p}-1")), "{p}");
    }
    for n in ["get", "constructor", "__proto__", "toString", "0", "g0"] {
        assert!(!m.key_may_name_str(shape, n), "{n}");
    }
    // `10*` may spell a Number key, as its own shape says.
    assert!(m.key_may_name_str(shape, crate::model::NUM_KEY));
    // One entry is its own shape: a union with itself is no new one.
    let one = keys_of(&mut m, &[], &["zz".to_string()]);
    let glob = m.glob_shape(vec!["zz".to_string(), String::new()]);
    assert_eq!(one, [Key::Any(glob)]);
    // None of these prefixes may begin a Number.
    let two = keys_of(&mut m, &[], &["a".to_string(), "b".to_string()]);
    assert_eq!(two.len(), 1);
    assert!(!m.key_may_name_str(two[0], crate::model::NUM_KEY));
    // `__proto__` and `constructor` are names of the union when one entry
    // may spell them.
    let proto = keys_of(&mut m, &[], &["__pro".to_string(), "con".to_string()]);
    assert_eq!(proto.len(), 1);
    assert!(m.key_may_name_str(proto[0], "__proto__"));
    assert!(m.key_may_name_str(proto[0], "constructor"));
    // Negative controls: a key per entry, a union that lacks an entry.
    for (sabotage, len) in [(1, 258), (2, 3)] {
        let mut m = Model {
            key_union_sabotage: sabotage,
            ..Model::default()
        };
        let keys = keys_of(&mut m, &["get", "7"], &all);
        assert_eq!(keys.len(), len);
        let names = |p: &String| {
            let n = format!("{p}-1");
            keys.iter().any(|&k| m.key_may_name_str(k, &n))
        };
        assert_eq!(all.iter().all(names), sabotage == 1);
    }
}

/// K node classes registered under a uuid of a 256-entry table.
fn table_program(k: usize, entries: usize) -> String {
    let lut: Vec<String> = (0..entries).map(|i| format!("'{i:02x}'")).collect();
    let mut s = format!(
        "const lut = [{}];
         function uuid() {{ const a = Math.random() * 0xffffffff | 0;
           return (lut[a & 0xff] + lut[a >> 8 & 0xff] + '-' + lut[a >> 16 & 0xff]).toLowerCase(); }}
         const reg: any = {{}};
         class N {{ uuid = uuid(); tag = 1;
           put(m: any) {{ let d = m.nodes[this.uuid];
             if (d === undefined) {{ d = {{ uuid: this.uuid, tag: 2 }}; m.nodes[d.uuid] = d; }}
             return d; }} }}\n",
        lut.join(",")
    );
    for i in 0..k {
        s += &format!(
            "class N{i} extends N {{ v{i} = 1; }}
             console.log(new N{i}().put({{ nodes: {{}}, i: {i} }}).tag);\n"
        );
    }
    s
}

#[test]
fn a_table_of_256_prefixes_costs_as_one_prefix() {
    let work = |entries, sabotage: &str| {
        let pf = sabotaged(&table_program(12, entries), sabotage);
        let tag = pf.sites.iter().filter(|s| s.key == "tag" && !s.is_call);
        assert!(tag.clone().count() >= 12);
        for s in tag {
            assert!(!s.receivers.is_empty(), "{s:?}");
        }
        pf.stats.work
    };
    let (one, all) = (work(1, ""), work(256, ""));
    assert!(all < 4 * one, "1 entry: {one}, 256 entries: {all}");
    // Negative control: a read and a store per entry.
    let each = work(256, "keyunion-each");
    assert!(each > 4 * all, "union: {all}, each entry: {each}");
}

#[test]
fn a_union_reads_what_its_entries_name_and_nothing_else() {
    let src = |k: &str| {
        format!(
            "{CLASSES}{k}const o: any = {{ get1: new A(), set1: new B(), other: new C(), \"5\": new D() }};
             const v = o[k]; if (v) console.log(v.tag);"
        )
    };
    let two = key(&["'get' + x", "'set' + x"]);
    assert_eq!(seen(&src(&two)), ["A", "B"]);
    assert_eq!(seen_less(&src(&two)).len(), 1, "negative control");
    assert_eq!(seen(&src(&key(&["'get' + x", "'zet' + x"]))), ["A"]);
    // A constant beside the entries keeps its own named read.
    let mixed = key(&["'get' + x", "'zet' + x", "'other'"]);
    assert_eq!(seen(&src(&mixed)), ["A", "C"]);
    // A glob that may spell a Number key reads the numeric name.
    let num = key(&["'get' + x", "'5' + x"]);
    assert_eq!(seen(&src(&num)), ["A", "D"]);
    // An unknown key beside the entries reads every member.
    let any = key(&["'get' + x", "'set' + x", "x"]);
    assert_eq!(seen(&src(&any)), ["A", "B", "C", "D"]);
}

#[test]
fn a_store_under_a_union_reaches_the_names_it_admits() {
    let src = |k: &str, read: &str| {
        format!(
            "{CLASSES}{k}const o: any = {{}};
             o[k] = new A();
             const v = o.{read}; if (v) console.log(v.tag);"
        )
    };
    let two = key(&["'get' + x", "'set' + x"]);
    assert_eq!(seen(&src(&two, "get1")), ["A"]);
    assert_eq!(seen(&src(&two, "set1")), ["A"]);
    assert_eq!(seen(&src(&two, "other")), Vec::<String>::new());
    let less = ["get1", "set1"].map(|n| seen_less(&src(&two, n)).len());
    assert_eq!(less[0] + less[1], 1, "negative control");
    // Another key's entry meets the store's.
    let back = "const j = 'set' + process.argv[3]; const w = o[j]; if (w) console.log(w.tag);";
    let both = format!("{CLASSES}{two}const o: any = {{}}; o[k] = new B(); {back}");
    assert_eq!(seen(&both), ["B"]);
    let not = format!(
        "{CLASSES}{two}const o: any = {{}}; o[k] = new B(); {}",
        back.replace("'set'", "'zet'")
    );
    assert_eq!(seen(&not), Vec::<String>::new());
}

#[test]
fn a_field_stored_later_joins_the_union() {
    let two = key(&["'get' + x", "'set' + x"]);
    let src = format!(
        "{CLASSES}{two}const o: any = {{}};
         function read() {{ const v = o[k]; if (v) console.log(v.tag); }}
         read(); o.get1 = new A(); o.set1 = new B(); o.other = new C(); read();"
    );
    assert_eq!(seen(&src), ["A", "B"]);
    assert_eq!(seen_less(&src).len(), 1, "negative control");
}

/// A key that gains an entry after the read, the store and the call were
/// made under its first ones: each is made again under the new union.
#[test]
fn a_key_that_gains_an_entry_is_used_under_the_new_union() {
    let late = "let k: string = pick === 1 ? 'get' + x : 'zet' + x;
         const f1 = (s: string) => { k = s; }; const f2 = (g: any) => { g('set' + x); };
         const f3 = (h: any) => { h(f1); }; f3(f2);\n";
    let read = format!(
        "{CLASSES}{late}const o: any = {{ get1: new A(), set1: new B(), other: new C() }};
         const v = o[k]; if (v) console.log(v.tag);"
    );
    let call = format!(
        "{CLASSES}{late}const o: any = {{ getA() {{ return new A(); }}, setB() {{ return new B(); }},
           other() {{ return new C(); }} }};
         const v = o[k](); if (v) console.log(v.tag);"
    );
    for src in [&read, &call] {
        assert_eq!(seen(src), ["A", "B"]);
        assert!(seen_less(src).len() < 2, "negative control");
    }
    for name in ["get1", "set1"] {
        let store = format!(
            "{CLASSES}{late}const o: any = {{}}; o[k] = new A();
             const v = o.{name}; if (v) console.log(v.tag);"
        );
        assert_eq!(seen(&store), ["A"], "{name}");
    }
}

/// The own-property queries and defines take the same keys.
#[test]
fn a_union_describes_and_defines_the_names_it_admits() {
    let two = key(&["'get' + x", "'set' + x"]);
    let query = format!(
        "{CLASSES}{two}const o: any = {{ get1: new A(), set1: new B(), other: new C() }};
         const d: any = Object.getOwnPropertyDescriptor(o, k);
         if (d) {{ const v = d.value; if (v) console.log(v.tag); }}"
    );
    assert_eq!(seen(&query), ["A", "B"]);
    assert_eq!(seen_less(&query).len(), 1, "negative control");
    let define = |name: &str| {
        format!(
            "{CLASSES}{two}const o: any = {{}};
             Object.defineProperty(o, k, {{ value: new A() }});
             const v = o.{name}; if (v) console.log(v.tag);"
        )
    };
    assert_eq!(seen(&define("get1")), ["A"]);
    assert_eq!(seen(&define("set1")), ["A"]);
    let less = ["get1", "set1"].map(|n| seen_less(&define(n)).len());
    assert_eq!(less[0] + less[1], 1, "negative control");
}

/// A class value and the global object as the receiver.
#[test]
fn a_union_reads_statics_and_globals() {
    let two = key(&["'get' + x", "'set' + x"]);
    let statics = format!(
        "{CLASSES}{two}class S {{ static get getA() {{ return new A(); }}
           static set1 = new B(); }}
         const o: any = S; const v = o[k]; if (v) console.log(v.tag);"
    );
    let global = format!(
        "{CLASSES}{two}const g: any = globalThis; g.get1 = new A(); g.set1 = new B();
         const v = g[k]; if (v) console.log(v.tag);"
    );
    for src in [&statics, &global] {
        let pf = facts(src);
        let open = pf
            .sites
            .iter()
            .any(|s| s.key == "tag" && s.receivers.is_empty());
        let all = seen_by(&pf);
        assert!(
            open || ["A", "B"].iter().all(|c| all.iter().any(|a| a == c)),
            "{all:?}"
        );
    }
}

#[test]
fn a_union_calls_the_methods_and_getters_it_admits() {
    let two = key(&["'get' + x", "'set' + x"]);
    let call = format!(
        "{CLASSES}{two}const o: any = {{ getA() {{ return new A(); }}, setB() {{ return new B(); }},
           other() {{ return new C(); }} }};
         const v = o[k](); if (v) console.log(v.tag);"
    );
    assert_eq!(seen(&call), ["A", "B"]);
    assert_eq!(seen_less(&call).len(), 1, "negative control");
    let getter = format!(
        "{CLASSES}{two}class P {{ get getA() {{ return new A(); }} get other() {{ return new C(); }} }}
         class Q extends P {{ get setB() {{ return new B(); }} }}
         const o: any = new Q(); const v = o[k]; if (v) console.log(v.tag);"
    );
    assert_eq!(seen(&getter), ["A", "B"]);
    assert_eq!(seen_less(&getter).len(), 1, "negative control");
}

/// `constructor`: a union with an entry that may spell it reads it, one
/// without does not; a class value as the receiver keeps its statics apart.
#[test]
fn a_union_names_constructor_when_one_entry_may_spell_it() {
    let src = |k: &str| {
        format!(
            "{CLASSES}{k}class S {{ static tag = 5; q = 1; }} const o: any = new S();
             const v = o[k]; if (v) console.log(v.tag);"
        )
    };
    let with = facts(&src(&key(&["'zz' + x", "'con' + x"])));
    let without = facts(&src(&key(&["'zz' + x", "'yy' + x"])));
    let sees = |pf: &ProgramFacts| {
        pf.sites
            .iter()
            .filter(|s| s.key == "tag" && !s.is_call)
            .any(|s| s.receivers.iter().any(|r| r.ends_with('S')))
    };
    assert!(sees(&with));
    assert!(!sees(&without));
}
