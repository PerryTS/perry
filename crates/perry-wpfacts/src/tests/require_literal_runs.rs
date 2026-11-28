//! Rule REQLIT: a call whose argument is a Number literal runs the callee
//! per value of that literal, as a String constant does (rules M1/M3): the
//! parameter holds that one Number (ECMA-262 10.2.1: the call binds the
//! argument's value), and a computed read under it reads the one key its
//! ToPropertyKey gives (7.1.19: the canonical numeric String, 6.1.6.1.20).
//! The shape is a bundler's require function (ncc `__nccwpck_require__`,
//! webpack `__webpack_require__`): `req(1)` reads the cache and the module
//! table under key "1" only, so `new (req(1))()` constructs module 1's class
//! and no other module's. Controls: an id of unknown value (`process.argv`)
//! reads every module; a require passed on to a factory and called there
//! with a literal is per literal too.
use super::*;

/// Receivers of each `.p` read, in text order.
fn per_read(pf: &ProgramFacts) -> Vec<Vec<String>> {
    let mut v: Vec<(u32, Vec<String>)> = pf
        .sites
        .iter()
        .filter(|s| s.key == "p" && !s.is_call)
        .map(|s| {
            let mut r: Vec<String> = s
                .receivers
                .iter()
                .map(|r| r.rsplit(':').next().unwrap_or(r).to_string())
                .collect();
            r.sort();
            r.dedup();
            (s.byte_offset, r)
        })
        .collect();
    v.sort();
    v.into_iter().map(|x| x.1).collect()
}

/// A mini bundler: module table `mods`, cache `cache`, require `req`
/// (the ncc shape: cache hit returns `exports`, else a record is born,
/// cached, and the factory fills it). `use_` is the program after it.
fn bundle(use_: &str) -> String {
    format!(
        "class A {{ p = 1; }}
         class B {{ p = 2; }}
         const mods: any = {{
           1: function (m: any, e: any, t: any) {{ m.exports = A; }},
           2: function (m: any, e: any, t: any) {{ m.exports = B; }},
           3: function (m: any, e: any, t: any) {{
             const a: any = t(1);
             m.exports = function () {{ return new a(); }};
           }},
         }};
         const cache: any = {{}};
         function req(id: any): any {{
           const c: any = cache[id];
           if (c !== undefined) return c.exports;
           const m: any = (cache[id] = {{ id: id, loaded: false, exports: {{}} }});
           mods[id].call(m.exports, m, m.exports, req);
           m.loaded = true;
           return m.exports;
         }}
         {use_}"
    )
}

fn names(xs: &[&str]) -> Vec<String> {
    xs.iter().map(|x| x.to_string()).collect()
}

#[test]
fn literal_require_constructs_its_module_only() {
    let s = bundle(
        "const X: any = req(1);
         const Y: any = req(2);
         const x: any = new X();
         console.log(x.p);
         const y: any = new Y();
         console.log(y.p);",
    );
    let got = per_read(&facts(&s));
    assert_eq!(got, vec![names(&["A"]), names(&["B"])], "{s}");
}

#[test]
fn literal_require_inside_a_factory_is_per_literal() {
    let s = bundle(
        "const mk: any = req(3);
         const z: any = mk();
         console.log(z.p);
         const Y: any = req(2);
         const y: any = new Y();
         console.log(y.p);",
    );
    let got = per_read(&facts(&s));
    assert_eq!(got, vec![names(&["A"]), names(&["B"])], "{s}");
}

#[test]
fn unknown_id_require_reads_every_module() {
    let s = bundle(
        "const X: any = req(Number(process.argv[2]));
         const x: any = new X();
         console.log(x.p);",
    );
    let got = per_read(&facts(&s));
    assert_eq!(got.len(), 1, "{s}");
    for c in ["A", "B"] {
        assert!(got[0].contains(&c.to_string()), "{got:?}: {s}");
    }
}

/// A store and a read under the parameter, each in its own per-literal
/// run: `get(1)` reads what `put(1, ..)` wrote and nothing `put(2, ..)`
/// wrote (the property may still be absent where the solve is not
/// flow-sensitive: `undefined`, as under the String key "1"); a store
/// under a key of unknown value may write any key, so `get(1)` sees it too.
#[test]
fn literal_store_and_read_meet_by_key() {
    let s = "class A { p = 1; }
             class B { p = 2; }
             class C { p = 3; }
             const box: any = {};
             function put(k: any, v: any) { box[k] = v; }
             function get(k: any): any { return box[k]; }
             put(1, new A());
             put(2, new B());
             const a: any = get(1);
             console.log(a.p);
             const b: any = get(2);
             console.log(b.p);";
    let classes = |r: &Vec<String>| -> Vec<String> {
        r.iter().filter(|x| x.len() == 1).cloned().collect()
    };
    let got: Vec<Vec<String>> = per_read(&facts(s)).iter().map(classes).collect();
    assert_eq!(got, vec![names(&["A"]), names(&["B"])], "{s}");
    let u = format!("{s}\n put(Number(process.argv[2]), new C());");
    let got: Vec<Vec<String>> = per_read(&facts(&u)).iter().map(classes).collect();
    assert_eq!(got, vec![names(&["A", "C"]), names(&["B", "C"])], "{u}");
}

/// The receiver an Array: `at(0)` reads element 0 (10.4.2: an index of
/// the Array); an element store of unknown index may be any element.
#[test]
fn literal_index_of_an_array() {
    let s = "class A { p = 1; }
             class B { p = 2; }
             class C { p = 3; }
             const xs: any[] = [new A(), new B()];
             function at(i: any): any { return xs[i]; }
             const a: any = at(0);
             console.log(a.p);
             xs[Number(process.argv[2])] = new C();";
    let got = per_read(&facts(s));
    assert_eq!(got.len(), 1, "{s}");
    for c in ["A", "C"] {
        assert!(got[0].contains(&c.to_string()), "{got:?}: {s}");
    }
}

/// The parameter keeps its value in other uses: the record `{ id: k }`
/// holds the Number, and a String key "1" reads the same property.
#[test]
fn literal_run_param_is_the_number() {
    let s = "class A { p = 1; }
             class B { p = 2; }
             const box: any = { '1': new A(), '2': new B() };
             function get(k: any): any { const r: any = { id: k, v: box[k] }; return r; }
             const r: any = get(1);
             console.log(r.v.p);
             const n: number = r.id + 1;
             console.log(n);";
    let got = per_read(&facts(s));
    assert_eq!(got, vec![names(&["A"])], "{s}");
}
