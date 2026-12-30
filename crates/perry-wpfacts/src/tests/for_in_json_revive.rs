//! VS Code marshalling `revive` (workbench.js:64192) over a `JSON.parse`
//! object: `for (const key in obj) if (Object.hasOwnProperty.call(obj, key))
//! obj[key] = revive(obj[key], depth + 1)`. A revived value (`new RegExp`,
//! `new Date`) is stored back into the walked object, so a later call walks
//! the RegExp or Date instance itself. Its for-in yields only enumerable
//! String keys (ECMA-262 14.7.5.9, 14.7.5.10): a Date has no own property
//! (21.4.2.1), a RegExp only the non-enumerable `lastIndex` (22.2.3.1
//! RegExpAlloc), and no built-in member of `%RegExp.prototype%`,
//! `%Date.prototype%` or `%Object.prototype%` is enumerable (clause 18). So
//! `obj[key]` there reads only what the program wrote
//! (`builtins::enum_free_instance`), never `RegExp.prototype.exec` or
//! `Date.prototype.valueOf`, which would reach the revived object's
//! `toJSON` under any key.
use super::call_shadow::call_of;
use super::*;

const GUARDED: &str = "for (const key in obj) { if (Object.hasOwnProperty.call(obj, key)) { obj[key] = revive(obj[key], depth + 1); } }";
const PLAIN: &str = "for (const key in obj) { obj[key] = revive(obj[key], depth + 1); }";
const REGEXP: &str = "case 2: return new RegExp(obj.source, obj.flags);";
const DATE: &str = "case 17: return new Date(obj.source);";
const V: &str = "case 9: return new V();";

/// `revive` with the `switch (obj.$mid)` arms `cases` and the object walk
/// `walk`, run over `JSON.parse(argv)`; `c.len()` on what the result holds
/// under `cb`. `pre` runs first.
fn fixture(pre: &str, cases: &str, walk: &str) -> String {
    format!(
        r#"
class V {{ k = 1; len() {{ return this.k; }} }}
class W {{ k = 2; len() {{ return this.k; }} }}
{pre}
function revive(obj: any, depth = 0): any {{
  if (!obj || depth > 200) {{ return obj; }}
  if (typeof obj === "object") {{
    switch (obj.$mid) {{
      {cases}
    }}
    if (Array.isArray(obj)) {{
      for (let i = 0; i < obj.length; ++i) {{ obj[i] = revive(obj[i], depth + 1); }}
    }} else {{
      {walk}
    }}
  }}
  return obj;
}}
const d: any = revive(JSON.parse(process.argv[2]));
const c: any = d.cb;
console.log(c.len());
"#
    )
}

/// Is `c.len()`'s receiver ⊤, and its receivers.
fn receivers(pre: &str, cases: &str, walk: &str) -> (bool, Vec<String>) {
    let pf = facts(&fixture(pre, cases, walk));
    let s = call_of(&pf, "len");
    (s.top, s.receivers.clone())
}

/// No ⊤ and no built-in value among the receivers of `c.len()`.
fn no_builtin(pre: &str, cases: &str, walk: &str) {
    let (top, r) = receivers(pre, cases, walk);
    assert!(
        !top && r.iter().all(|r| !r.starts_with("builtin")),
        "top={top} receivers={r:?}"
    );
}

// ---- unproven on the base (the walk of a revived RegExp or Date read every
// member of its chain), proven with the rule ----

/// The workbench form: the own-property guard, RegExp, Date and an object.
#[test]
fn revive_guarded_reads_no_builtin_member() {
    no_builtin("", &format!("{REGEXP} {DATE} {V}"), GUARDED);
}

#[test]
fn revive_unguarded_reads_no_builtin_member() {
    no_builtin("", &format!("{REGEXP} {DATE} {V}"), PLAIN);
}

#[test]
fn walk_of_a_revived_regexp_reads_no_regexp_member() {
    no_builtin("", &format!("{REGEXP} {V}"), PLAIN);
}

#[test]
fn walk_of_a_revived_date_reads_no_date_member() {
    no_builtin("", &format!("{DATE} {V}"), PLAIN);
}

// ---- controls ----

/// The `JSON.parse` objects alone were exact before (ENUM2, `enum_obj`).
#[test]
fn walk_of_json_objects_alone_reads_no_builtin_member() {
    no_builtin("", V, GUARDED);
    no_builtin("", V, PLAIN);
}

/// An enumerable own key the program puts on the RegExp is a key of the
/// walk: its value reaches the read.
#[test]
fn a_regexp_expando_reaches_the_read() {
    let cases = format!(
        "case 2: {{ const r: any = new RegExp(obj.source, obj.flags); r.extra = new W(); return r; }} {V}"
    );
    // `extra` alone holds it: each key keeps its own value (R-FORIN-SELF).
    let pf = facts(&fixture("", &cases, PLAIN).replace("d.cb;", "d.extra;"));
    let site = call_of(&pf, "len");
    let (top, r) = (site.top, site.receivers.clone());
    assert!(
        top || r.iter().any(|r| r == "t.ts:W"),
        "top={top} receivers={r:?}"
    );
    assert!(
        r.iter().all(|r| !r.starts_with("builtin")),
        "receivers={r:?}"
    );
}

/// `Object.defineProperty` with `enumerable: true` on the RegExp: the same.
#[test]
fn a_regexp_enumerable_definition_reaches_the_read() {
    let cases = format!(
        "case 2: {{ const r: any = new RegExp(obj.source, obj.flags); Object.defineProperty(r, \"extra\", {{ enumerable: true, value: new W() }}); return r; }} {V}"
    );
    // `extra` alone holds it: each key keeps its own value (R-FORIN-SELF).
    let pf = facts(&fixture("", &cases, PLAIN).replace("d.cb;", "d.extra;"));
    let site = call_of(&pf, "len");
    let (top, r) = (site.top, site.receivers.clone());
    assert!(
        top || r.iter().any(|r| r == "t.ts:W"),
        "top={top} receivers={r:?}"
    );
}

/// A member the program writes on `RegExp.prototype` is enumerable: the
/// walk of a RegExp yields it and the read finds it (or the write leaves
/// the chain unknown).
#[test]
fn a_program_member_of_regexp_prototype_reaches_the_read() {
    let (top, r) = receivers(
        "(RegExp.prototype as any).extra = new W();",
        &format!("{REGEXP} {V}"),
        PLAIN,
    );
    assert!(
        top || r.iter().any(|r| r == "t.ts:W"),
        "top={top} receivers={r:?}"
    );
}

/// Program-made enumerable members of `Object.prototype` (a store, an
/// enumerable definition) stay unproven.
#[test]
fn enumerable_object_prototype_members_stay_unproven() {
    for pre in [
        "(Object.prototype as any).extra = function () { return 1; };",
        "Object.defineProperty(Object.prototype, \"extra\", { enumerable: true, value: function () { return 1; } });",
    ] {
        // The walk of a RegExp or Date yields `extra`: the program's own
        // function reaches the read.
        let (top, r) = receivers(pre, &format!("{REGEXP} {DATE} {V}"), PLAIN);
        assert!(
            top || r
                .iter()
                .any(|r| r.starts_with("builtin") || r.starts_with("fn:")),
            "{pre}: top={top} receivers={r:?}"
        );
    }
}
