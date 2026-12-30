//! Rules R-MAP-GET-KEY (key objects) and R-KEY-RUN: what a Map holds under
//! one key object, read directly and through methods.

fn cfg(sabotage: &str) -> crate::FactsConfig {
    crate::FactsConfig {
        sabotage: (!sabotage.is_empty()).then(|| sabotage.into()),
        ..Default::default()
    }
}

/// `sink` takes integers only: its parameter's claim is the probe.
fn int(src: &str, sabotage: &str) -> bool {
    let src = format!(
        "function sink(m: number): number {{ return m & 7; }}\n\
         const more = process.argv.length;\n\
         declare function hostValue(): any; const unknown: any = hostValue;\n{src}"
    );
    let d = crate::tests::map_values::dump_with(&src, &cfg(sabotage));
    crate::tests::map_values::sink_is_int(&d)
}

/// `src` is not proven, and its exact twin, an integer for each "text", is.
fn only_the_text(src: &str) {
    assert!(!int(src, ""), "{src}");
    assert!(int(&src.replace("\"text\"", "6"), ""), "twin of {src}");
}

/// `a` -> 5, `b` -> "text" in a Map, `extra`, then `get(a)`.
fn direct(extra: &str) -> String {
    format!(
        "class K {{ z = 1; }}\n\
         const a: any = new K(); const b: any = new K();\n\
         const m: any = new Map<any, any>();\n\
         m.set(a, 5); m.set(b, \"text\");\n{extra}\n\
         for (let i = 0; i < 9; i++) {{ const v = m.get(a); sink(v === undefined ? i : v); }}"
    )
}

#[test]
fn a_get_under_a_key_object_reads_that_key_only() {
    for extra in [
        "",
        "m.set(1, \"one\"); m.set(\"s\", \"s\"); m.set(null, \"n\"); m.set(undefined, \"u\");",
        "m.delete(b); m.delete(a); m.clear();",
        "let n = 0; m.forEach((v: any) => { n++; }); for (const e of m) n++; [...m];",
        "const w = new WeakRef(b); m.set({}, \"lit\"); m.set([1], \"arr\"); m.set(() => 1, 7);",
    ] {
        assert!(int(&direct(extra), ""), "{extra}");
    }
}

/// Soundness: a key another token may name too stores under every key; ⊤ too.
#[test]
fn an_unknown_key_object_stores_under_every_key() {
    for (extra, twin) in [
        (
            "m.set(unknown.back(a), \"text\");",
            "m.set(unknown.back(a), 6);",
        ),
        (
            "const o: any = { a }; m.set(JSON.parse(\"{}\"), \"text\");",
            "const o: any = { a }; m.set(JSON.parse(\"{}\"), 6);",
        ),
        (
            "m.set(more > 9 ? a : b, \"text\");",
            "m.set(more > 9 ? a : b, 6);",
        ),
        (
            "const q: any = [a, b]; m.set(q[more & 1], \"text\");",
            "const q: any = [a, b]; m.set(q[more & 1], 6);",
        ),
        ("unknown.back(m);", "unknown.back(b);"),
        (
            "const args: any = [a, \"text\"]; m.set(...args);",
            "const args: any = [a, \"text\"]; m.set(args[0], 6);",
        ),
    ] {
        assert!(!int(&direct(extra), ""), "{extra}");
        assert!(int(&direct(twin), ""), "{twin}");
    }
}

/// A read under an unknown key, and every reader of all entries.
#[test]
fn an_unknown_read_takes_every_value() {
    for read in [
        "m.get([a, b][more & 1])",
        "[...m.values()][0]",
        "[...m][0][1]",
        "m.get(JSON.parse(\"{}\"))",
    ] {
        only_the_text(&format!("{}\nsink({read} ?? 1);", direct("")));
    }
}

/// A Map no `new Map` of the program bore, and a subclass with its own
/// members, keep one value set.
#[test]
fn a_grouped_map_and_a_subclass_are_not_split() {
    for make in [
        "const g: any = Map.groupBy([1, 2], (x: any) => (x === 1 ? a : b)); sink(g.get(a) ?? 1);",
        "class S extends Map<any, any> { set(k: any, v: any) { return super.set(b, v); } get(k: any) { return super.get(b); } }\n\
         const s: any = new S(); s.set(a, 5); s.set(b, \"text\"); sink(s.get(a) ?? 1);",
    ] {
        assert!(!int(&format!("{}\n{make}", direct("")), ""), "{make}");
        let one = make.replace("sink(", "void (");
        assert!(int(&format!("{}\n{one}", direct("")), ""), "{one}");
    }
}

#[test]
fn the_sabotages_of_the_map_lose_a_value() {
    let common =
        direct("const u: any = unknown.back(a); if (typeof u === \"object\") m.set(u, \"text\");");
    only_the_text(&common);
    for control in ["mapobjkey", "mapkeyident"] {
        assert!(int(&common, control), "{control}");
    }
}

/// Two nodes, one builder: `getData(k)` finds or makes the data of `k`.
fn helper(uses: &str) -> String {
    format!(
        "class A {{ x = 1; }} class B {{ y = 1; }} class C {{ w = 1; }}\n\
         class Builder {{\n\
           map: any = new WeakMap();\n\
           getData(k: any): any {{\n\
             let d = this.map.get(k);\n\
             if (d === undefined) {{ d = {{}}; this.map.set(k, d); }}\n\
             return d;\n\
           }}\n\
           props(k: any): any {{ return this.getData(k).props; }}\n\
           put(k: any, v: any): void {{ this.map.set(k, v); }}\n\
           read(k: any): any {{ return this.map.get(k); }}\n\
           mark(k: any, v: any): void {{ this.map.set(k, v); this.hit(k, v); }}\n\
           hit(k: any, v: any): void {{ k.hit = v; }}\n\
         }}\n\
         const g = new Builder(); const a: any = new A(); const b: any = new B(); const c: any = new C();\n\
         {uses}"
    )
}

#[test]
fn a_lookup_method_runs_per_key_object() {
    for uses in [
        "g.getData(a).props = 5; g.getData(b).props = \"text\"; sink(g.getData(a).props ?? 1);",
        "g.getData(b).props = \"text\"; g.getData(a).props = 5; sink(g.props(a) ?? 1);",
        "g.put(b, \"text\"); g.put(a, 5); sink(g.read(a) ?? 1);",
        "g.put(null, \"text\"); g.put(1, \"one\"); g.put(\"s\", \"s\"); g.put(a, 5); sink(g.read(a) ?? 1);",
        // One call place, null first, the object later.
        "let k: any = null; for (let i = 0; i < 3; i++) { g.getData(k); k = a; }\n\
         g.getData(b).props = \"text\"; g.getData(a).props = 5; sink(g.props(a) ?? 1);",
    ] {
        assert!(int(&helper(uses), ""), "{uses}");
    }
}

/// Soundness: a call that passes several keys, or one nobody names, writes
/// under each.
#[test]
fn a_call_with_several_keys_reaches_each_run() {
    for uses in [
        "g.put([a, b][more & 1], \"text\"); g.put(a, 5); sink(g.read(a) ?? 1);",
        "for (const k of [b, c, a]) g.put(k, \"text\"); g.put(a, 5); sink(g.read(a) ?? 1);",
        "g.put(unknown.back(a), \"text\"); g.put(a, 5); sink(g.read(a) ?? 1);",
        "g.put(a, 5); sink(g.read([a, b][more & 1]) ?? 1); g.put(b, \"text\");",
        "let k: any = b; const f = (x: any) => { g.put(x, \"text\"); };\n\
         f(k); Promise.resolve(a).then((x: any) => Promise.resolve(x)).then(f); g.put(a, 5); sink(g.read(a) ?? 1);",
    ] {
        only_the_text(&helper(uses));
    }
}

/// Each control claims an integer the program does not hold, or loses the
/// exact claim. `chain`: `k` holds `b`, `c`, `d`, then `last`, each found by
/// a run under the one before, so `last` arrives after the runs are bound.
#[test]
fn the_sabotages_of_the_runs() {
    let chain = |last: &str, uses: &str| {
        helper(&format!(
            "const w = new Builder(); const d: any = new C(); w.put(b, c); w.put(c, d); {last}\n\
             let k: any = b; let r: any = g; {uses}"
        ))
    };
    for (control, src) in [
        (
            "keynoident",
            helper(
                "const u: any = unknown.back(a); if (typeof u === \"object\") g.put(u, \"text\");\n\
                 g.put(a, 5); sink(g.read(a) ?? 1);",
            ),
        ),
        (
            "keysettle",
            chain(
                "w.put(d, a);",
                "for (let i = 0; i < 4; i++) { g.put(k, \"text\"); k = w.read(k); }\n\
                 g.put(a, 5); sink(g.read(a) ?? 1);",
            ),
        ),
        // The run of all other objects is there when `q` arrives.
        (
            "keylateobj",
            chain(
                "const p: any = () => 1; const q: any = () => 2; q.hit = 5; w.put(d, q);",
                "for (let i = 0; i < 4; i++) { g.mark(i ? k : p, \"text\"); k = w.read(k); }\n\
                 sink(q.hit ?? 1);",
            ),
        ),
        // `h` is read back from the Map under `a`, so the run bound for it
        // comes after `a` has been seen, in every order.
        (
            "keylaterun",
            helper(
                "const h: any = new Builder();\n\
                 let r: any = g; let v: any = { next: h, val: 5 };\n\
                 for (let i = 0; i < 4; i++) { r.put(a, v); const n: any = g.read(a);\n\
                 if (n !== undefined && n.next) { r = n.next; v = { val: \"text\" }; } }\n\
                 const z: any = h.read(a); sink(z === undefined ? 1 : z.val);",
            ),
        ),
    ] {
        only_the_text(&src);
        assert!(int(&src, control), "{control}");
    }
}

/// `keywhole` (the argument's whole value flows to the key parameter) loses
/// the exact claim and makes no false one.
#[test]
fn the_whole_key_sabotage_loses_the_exact_claim() {
    let exact = helper(
        "for (const k of [a, b]) g.getData(k);\n\
         g.getData(b).props = \"text\"; g.getData(a).props = 5; sink(g.props(a) ?? 1);",
    );
    assert!(int(&exact, "") && !int(&exact, "keywhole"));
}

/// The split ends: each step looks its object up under what the step before
/// made. An object a method makes counts as the method's receiver, so the
/// chains here go through an object a constructor made, or a new text.
/// Without the rule that ends them none finishes.
#[test]
fn a_chain_that_makes_its_next_key_ends() {
    let find = |make: &str| {
        format!(
            "let v = this.m.get(k); if (v === undefined) {{ v = {make}; this.m.set(k, v); }} return v;"
        )
    };
    let (one, lit, two) = (find("new T()"), find("{ t: [new T()] }"), find("new T()"));
    let go = |step: &str| {
        format!(
            "go(k: any): any {{ let d = k; for (let i = 0; i < 9; i++) d = {step}; return d; }}"
        )
    };
    for (name, body) in [
        (
            "constructor",
            format!("data(k: any): any {{ {one} }} {}", go("this.data(d).inner")),
        ),
        (
            "literal",
            format!(
                "data(k: any): any {{ {lit} }} {}",
                go("this.data(d).t[0].inner")
            ),
        ),
        (
            "second method",
            format!(
                "data(k: any): any {{ {one} }} more(k: any): any {{ {two} }} {}",
                go("this.more(this.data(d).inner).inner")
            ),
        ),
        (
            "text",
            "walk(k: any, q: any): any { const v = this.m.get(k); this.m.set(k, 1);\n\
             return more > 3 ? v : this.walk(q, q + \"_\"); }\n\
             go(k: any): any { return this.walk(\"a\", \"b\"); }"
                .to_string(),
        ),
    ] {
        let src = format!(
            "const more = process.argv.length;\n\
             class T {{ inner: any; constructor() {{ this.inner = {{}}; }} }}\n\
             class W {{ m: any = new Map(); {body} }}\n\
             console.log(new W().go(new T()));"
        );
        for (control, ends) in [("", true), ("keyendless", false)] {
            let limited = crate::FactsConfig {
                max_work: Some(200_000),
                ..cfg(control)
            };
            let d = crate::tests::map_values::dump_with(&src, &limited);
            assert_eq!(d.contains("FACT"), ends, "{name} {control}");
        }
    }
}
