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
    let classes =
        |r: &Vec<String>| -> Vec<String> { r.iter().filter(|x| x.len() == 1).cloned().collect() };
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

/// The ncc bundle shape (next/dist/compiled/jsonwebtoken): an IIFE, arrow
/// factories whose parameters shadow the table and the require, a `var`
/// cache record, a `try`/`finally` that deletes the record when the
/// factory throws (`delete r[t]`: rule PXINV's `Cons::DeleteIdx`, a
/// program rule of the require's summary), `.nmd` / `.ab` stores on the
/// require function, a composed `t(2).name`. `iife` / `tryfin` false: the
/// plain require with the delete alone.
fn ncc(iife: bool, tryfin: bool) -> String {
    let call = if tryfin {
        "var i: any = true;
         try { e[t].call(a.exports, a, a.exports, __nccwpck_require__); i = false; }
         finally { if (i) delete r[t]; }"
    } else {
        "var i: any = true;
         e[t].call(a.exports, a, a.exports, __nccwpck_require__); i = false;
         if (i) delete r[t];"
    };
    let body = format!(
        "var e: any = {{
           1: (e: any, r: any, t: any) => {{ \"use strict\"; e.exports = A; }},
           2: (e: any, r: any, t: any) => {{ e.exports = B; }},
           3: (e: any, r: any, t: any) => {{
             \"use strict\"; var n: any = t(2); var a: any = t(1); var b: any = t(2).name;
             e.exports = function () {{ return new a(); }};
           }},
         }};
         var r: any = {{}};
         function __nccwpck_require__(t: any): any {{
           var n: any = r[t];
           if (n !== undefined) {{ return n.exports; }}
           var a: any = (r[t] = {{ id: t, loaded: false, exports: {{}} }});
           {call}
           a.loaded = true;
           return a.exports;
         }}
         (() => {{
           (__nccwpck_require__ as any).nmd = (e: any) => {{
             e.paths = []; if (!e.children) e.children = []; return e;
           }};
         }})();
         if (typeof __nccwpck_require__ !== \"undefined\") (__nccwpck_require__ as any).ab = \"/x/\";
         var mk: any = __nccwpck_require__(3);
         const z: any = mk();
         console.log(z.p);
         const Y: any = __nccwpck_require__(2);
         const y: any = new Y();
         console.log(y.p);"
    );
    let body = if iife {
        format!("(() => {{ {body} }})();")
    } else {
        body
    };
    format!("class A {{ p = 1; }}\n class B {{ p = 2; }}\n {body}")
}

#[test]
fn ncc_bundle_require_is_per_literal() {
    let s = ncc(true, true);
    let got = per_read(&facts(&s));
    assert_eq!(got, vec![names(&["A"]), names(&["B"])], "{s}");
}

#[test]
fn require_deleting_its_record_is_per_literal() {
    let s = ncc(false, false);
    let got = per_read(&facts(&s));
    assert_eq!(got, vec![names(&["A"]), names(&["B"])], "{s}");
}

/// The semver ncc shape: module 1 (`Range`) exports its class first and
/// requires the debug module 4 and module 2 (`Comparator`) after it; module
/// 2 requires module 1 back (a require cycle, 2 -> 1 hits the cache) and
/// module 4; an index module 5 requires every module. A method of module
/// 1's class calls through its module-local `o = t(4)`: that is module 4's
/// export only (the require of literal 4 returns `r[4].exports`, 10.2.1).
/// `cycle` false: module 2 does not require module 1. `direct`: the
/// factory is called as `e[t](...)` (semver's ncc bundle), not by `.call`.
fn semver_like(cycle: bool, direct: bool) -> String {
    let fac = if direct {
        "e[t](a, a.exports, __nccwpck_require__);"
    } else {
        "e[t].call(a.exports, a, a.exports, __nccwpck_require__);"
    };
    let back = if cycle { "const q: any = t(1);" } else { "" };
    format!(
        "class D {{ p = 4; }}
         class E {{ p = 3; }}
         (() => {{
           var e: any = {{
             1: (e: any, r: any, t: any) => {{
               class R {{ m(): any {{ return new o(); }} }}
               e.exports = R;
               const o: any = t(4);
               const c: any = t(2);
             }},
             2: (e: any, r: any, t: any) => {{
               class C {{ p = 2; }}
               e.exports = C;
               {back}
               const o: any = t(4);
             }},
             3: (e: any, r: any, t: any) => {{ e.exports = E; }},
             4: (e: any, r: any, t: any) => {{ e.exports = D; }},
             5: (e: any, r: any, t: any) => {{
               e.exports = {{ Range: t(1), Comparator: t(2), E: t(3), D: t(4) }};
             }},
           }};
           var r: any = {{}};
           function __nccwpck_require__(t: any): any {{
             var n: any = r[t];
             if (n !== undefined) {{ return n.exports; }}
             var a: any = (r[t] = {{ id: t, loaded: false, exports: {{}} }});
             var i: any = true;
             try {{ {fac} i = false; }}
             finally {{ if (i) delete r[t]; }}
             return a.exports;
           }}
           const S: any = __nccwpck_require__(5);
           const x: any = new S.Range().m();
           console.log(x.p);
         }})();"
    )
}

#[test]
fn bundle_module_local_require_is_its_literal() {
    let s = semver_like(false, false);
    let got = per_read(&facts(&s));
    assert_eq!(got, vec![names(&["D"])], "{s}");
}

#[test]
fn bundle_module_local_require_in_a_cycle_is_its_literal() {
    let s = semver_like(true, false);
    let got = per_read(&facts(&s));
    assert_eq!(got, vec![names(&["D"])], "{s}");
}

#[test]
fn bundle_direct_factory_call_is_its_literal() {
    let s = semver_like(true, true);
    let got = per_read(&facts(&s));
    assert_eq!(got, vec![names(&["D"])], "{s}");
}

/// The ncc bundle shape of semver's `index.js`: the module record is
/// `{ exports: {} }`, nothing of the key in it (rule KEYBIRTH). `big`:
/// semver's own module ids; `extra`: more modules, each requiring module
/// 4 and exporting a function that calls it; `fncall`: module 4 exports a
/// function the Range method calls; `cached`: the ncc require (a cache
/// record stored under the key, deleted on a throw), else the minimal one.
fn ncc_record(big: bool, extra: usize, fncall: bool, cached: bool) -> String {
    let k = |i: usize| -> usize {
        if big {
            [0, 979, 468, 520, 604, 617][i]
        } else {
            i
        }
    };
    let (k1, k2, k3, k4, k5) = (k(1), k(2), k(3), k(4), k(5));
    let mut mods = String::new();
    let mut idx = String::new();
    for j in 0..extra {
        let n = if big { 700 + j * 7 } else { 10 + j };
        mods += &format!(
            "{n}: (e: any, r: any, t: any) => {{ const q: any = t({k4}); e.exports = (x: any): any => {{ q(\"f\", x); return x; }}; }},\n"
        );
        idx += &format!(", X{n}: t({n})");
    }
    let (m4, body) = if fncall {
        (
            "e.exports = (s: any): any => new D();",
            "return o(\"hyphen replace\");",
        )
    } else {
        ("e.exports = D;", "return new o();")
    };
    let req = if cached {
        "var n: any = r[t];
         if (n !== undefined) { return n.exports; }
         var a: any = (r[t] = { exports: {} });
         var i: any = true;
         try { e[t](a, a.exports, __nccwpck_require__); i = false; }
         finally { if (i) delete r[t]; }
         return a.exports;"
    } else {
        "var a: any = { exports: {} }; e[t](a, a.exports, __nccwpck_require__); return a.exports;"
    };
    format!(
        "class D {{ p = 4; }}
         class E {{ p = 3; }}
         (() => {{
           var e: any = {{
             {k1}: (e: any, r: any, t: any) => {{
               class R {{ m(): any {{ {body} }} }}
               e.exports = R;
               const o: any = t({k4});
               const c: any = t({k2});
             }},
             {k2}: (e: any, r: any, t: any) => {{
               class C {{ p = 2; }}
               e.exports = C;
               const q: any = t({k1});
               const o: any = t({k4});
             }},
             {k3}: (e: any, r: any, t: any) => {{ e.exports = E; }},
             {k4}: (e: any, r: any, t: any) => {{ {m4} }},
             {mods}
             {k5}: (e: any, r: any, t: any) => {{
               e.exports = {{ Range: t({k1}), Comparator: t({k2}), E: t({k3}), D: t({k4}){idx} }};
             }},
           }};
           var r: any = {{}};
           function __nccwpck_require__(t: any): any {{ {req} }}
           const S: any = __nccwpck_require__({k5});
           const x: any = new S.Range().m();
           console.log(x.p);
         }})();"
    )
}

#[test]
fn keyed_run_births_its_own_record() {
    let s = ncc_record(false, 0, false, false);
    assert_eq!(per_read(&facts(&s)), vec![names(&["D"])], "{s}");
}

#[test]
fn keyed_run_births_its_own_cached_record() {
    let s = ncc_record(false, 0, false, true);
    assert_eq!(per_read(&facts(&s)), vec![names(&["D"])], "{s}");
}

#[test]
fn keyed_run_records_under_semver_ids() {
    let s = ncc_record(true, 0, false, true);
    assert_eq!(per_read(&facts(&s)), vec![names(&["D"])], "{s}");
}

#[test]
fn keyed_run_records_of_many_modules() {
    let s = ncc_record(true, 12, false, true);
    assert_eq!(per_read(&facts(&s)), vec![names(&["D"])], "{s}");
}

#[test]
fn keyed_run_records_with_a_called_export() {
    let s = ncc_record(true, 12, true, true);
    assert_eq!(per_read(&facts(&s)), vec![names(&["D"])], "{s}");
}
