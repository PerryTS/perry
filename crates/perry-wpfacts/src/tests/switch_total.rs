//! Rule R-SWITCH-TOTAL: a body that completes normally only by leaving a
//! `switch` without `default` unmatched returns `undefined` only when its
//! discriminant may hold a value strictly equal to no case literal
//! (ECMA-262 14.12.2 CaseBlockEvaluation, 14.12.3 CaseClauseIsSelected,
//! 7.2.15 IsStrictlyEqual, 10.2.1.4), per value. Each fixture tests the
//! result with `=== undefined` (rule R-PRIM-EQ): the arm that stores into
//! a `holder` field runs in the solve exactly when the result may be
//! `undefined`. Every `never` has a twin that runs.
use super::*;

fn stored(pf: &ProgramFacts, key: &str) -> bool {
    let fs: Vec<_> = pf
        .templates
        .iter()
        .flat_map(|t| &t.fields)
        .filter(|f| f.key == key)
        .collect();
    assert!(!fs.is_empty(), "no field {key}\n{}", pf.dump_text());
    fs.iter().any(|f| f.kind.top || !f.kind.objs.is_empty())
}

fn src(head: &str) -> String {
    format!(
        r#"
const holder: any = {{ a: null, b: null, c: null, d: null, keep: null }};
{head}
holder.keep = {{ k: 1 }};
console.log(holder.a, holder.b, holder.c, holder.d, holder.keep);
"#
    )
}

/// Which of `holder.a` .. `holder.d` the solve stores an object into.
fn arms(head: &str) -> String {
    arms_with(head, FactsConfig::default())
}

fn arms_with(head: &str, cfg: FactsConfig) -> String {
    let pf = facts_with(&src(head), cfg);
    ["a", "b", "c", "d"]
        .into_iter()
        .filter(|k| stored(&pf, k))
        .collect()
}

const KIND: &str = r#"
function ch(k: any): any {
  switch (k) {
    case "gray":
    case "indexed":
      return 1;
    case "rgb":
      return 3;
  }
}
"#;

#[test]
fn a_discriminant_that_matches_a_case_returns_no_undefined() {
    assert_eq!(
        arms(&format!(
            r#"{KIND}
if (ch("gray") === undefined) holder.a = {{ h: 1 }};
if (ch("rgb") === undefined) holder.b = {{ h: 1 }};
"#
        )),
        ""
    );
}

#[test]
fn each_caller_gets_its_own_answer() {
    // (a) every value matches; (b) a String that is no case; (c) an
    // object; (d) a value nothing is known about.
    assert_eq!(
        arms(&format!(
            r#"{KIND}
if (ch("indexed") === undefined) holder.a = {{ h: 1 }};
if (ch("cmyk") === undefined) holder.b = {{ h: 1 }};
if (ch({{ kind: "gray" }}) === undefined) holder.c = {{ h: 1 }};
if (ch(JSON.parse(process.argv[2] ?? "1")) === undefined) holder.d = {{ h: 1 }};
"#
        )),
        "bcd"
    );
}

#[test]
fn a_kind_no_case_has_opens_it() {
    assert_eq!(
        arms(&format!(
            r#"{KIND}
if (ch(3) === undefined) holder.a = {{ h: 1 }};
if (ch(undefined) === undefined) holder.b = {{ h: 1 }};
if (ch(null) === undefined) holder.c = {{ h: 1 }};
if (ch(true) === undefined) holder.d = {{ h: 1 }};
"#
        )),
        "abcd"
    );
}

#[test]
fn a_field_discriminant_is_decided_by_the_objects_that_reach_it() {
    let head = r#"
function ch(ct: any): any {
  switch (ct.kind) {
    case "gray":
      return 1;
    case "rgb":
      return 3;
  }
}
class Img { ct: any; constructor(ct: any) { this.ct = ct; } bpp(): any { return ch(this.ct); } }
const i = new Img({ kind: "gray" });
const j = new Img({ kind: "rgb" });
if (i.bpp() === undefined) holder.a = { h: 1 };
if (j.bpp() === undefined) holder.b = { h: 1 };
"#;
    assert_eq!(arms(head), "");
    // A store of another String into a `kind` that reaches the read.
    assert_ne!(
        arms(&format!(
            "{head}\nconst k = new Img({{ kind: \"cmyk\" }}); if (k.bpp() === undefined) holder.c = {{ h: 1 }};"
        )),
        ""
    );
    assert_ne!(arms(&format!("{head}\ni.ct.kind = \"cmyk\";")), "");
}

#[test]
fn boolean_null_and_undefined_cases_are_each_one_value() {
    let f = r#"
function f(v: any): any {
  switch (v) {
    case true:
      return 1;
    case null:
      return 2;
    case undefined:
      return 3;
  }
}
"#;
    assert_eq!(
        arms(&format!(
            r#"{f}
if (f(true) === undefined) holder.a = {{ h: 1 }};
if (f(null) === undefined) holder.b = {{ h: 1 }};
if (f(undefined) === undefined) holder.c = {{ h: 1 }};
if (f(false) === undefined) holder.d = {{ h: 1 }};
"#
        )),
        "d"
    );
}

#[test]
fn a_module_binding_discriminant_is_read_inside_the_body() {
    // The discriminant is the module's node, not the body's: the rule
    // stands on a read of it in the body. `pick` also returns its
    // parameter, so its result is part of what each call copies.
    let head = r#"
let mode: any = "gray";
function pick(o: any): any {
  if (o) return o;
  switch (mode) {
    case "gray":
      return 1;
    case "rgb":
      return 3;
  }
}
if (pick(0) === undefined) holder.a = { h: 1 };
if (pick(null) === undefined) holder.b = { h: 1 };
"#;
    assert_eq!(arms(head), "");
    assert_eq!(
        arms(&format!(
            "{head}\nfunction set(m: any) {{ mode = m; }}\nset(\"cmyk\");"
        )),
        "ab"
    );
}

#[test]
fn a_captured_discriminant_is_read_inside_the_closure() {
    let head = r#"
function mk(kind: any): any {
  return (o: any): any => {
    if (o) return o;
    switch (kind) {
      case "gray":
        return 1;
      case "rgb":
        return 3;
    }
  };
}
const g = mk("gray");
const r = mk("rgb");
if (g(0) === undefined) holder.a = { h: 1 };
if (r(0) === undefined) holder.b = { h: 1 };
"#;
    assert_eq!(arms(head), "");
    assert_ne!(
        arms(&format!(
            "{head}\nconst x = mk(\"cmyk\"); if (x(0) === undefined) holder.c = {{ h: 1 }};"
        )),
        ""
    );
}

/// `body` is a function body the rule refuses: `f("a")` matches a case,
/// and the result may still be `undefined`.
fn refused(body: &str) {
    let head = format!(
        "function f(k: any, n: any): any {{ {body} }}\nif (f(\"a\", 1) === undefined) holder.a = {{ h: 1 }};"
    );
    assert_eq!(arms(&head), "a", "{body}");
}

#[test]
fn a_switch_that_can_be_left_another_way_is_refused() {
    // (iii) a `break`, a clause that falls out of the last clause.
    refused(r#"switch (k) { case "a": if (n) break; return 1; case "b": return 2; }"#);
    refused(r#"switch (k) { case "a": return 1; case "b": if (n) return 2; }"#);
    // (iii) a labeled `break` or `continue` out to an outer statement.
    refused(r#"out: { switch (k) { case "a": if (n) break out; return 1; case "b": return 2; } }"#);
    refused(
        r#"lp: for (let i = 0; i < 2; i++) { switch (k) { case "a": if (n) continue lp; return 1; case "b": return 2; } }"#,
    );
    refused(
        r#"for (let i = 0; i < 2; i++) { switch (k) { case "a": if (n) continue; return 1; case "b": return 2; } }"#,
    );
    // (iii) a `return` under a `finally` that may complete normally.
    refused(
        r#"switch (k) { case "a": try { return 1; } finally { if (n) console.log(n); } case "b": return 2; }"#,
    );
    // (iv) a `finally` after it.
    refused(
        r#"try { switch (k) { case "a": if (n) throw 1; return 1; case "b": return 2; } } finally { console.log(n); }"#,
    );
    // (ii) a Number test, a test that is no literal.
    refused(r#"switch (k) { case "a": return 1; case 2: return 2; }"#);
    refused(r#"switch (k) { case "a": return 1; case String(n): return 2; }"#);
    // (i) is another rule's: with a `default` nothing completes.
    assert_eq!(
        arms(
            r#"function f(k: any): any { switch (k) { case "a": return 1; default: return 2; } }
if (f("zz") === undefined) holder.a = { h: 1 };"#
        ),
        ""
    );
}

#[test]
fn a_clause_the_break_sentence_does_not_cover_is_still_decided() {
    // A `break` of an inner loop and a `finally` that cannot complete
    // stay inside the clause.
    assert_eq!(
        arms(
            r#"function f(k: any, n: any): any {
  switch (k) {
    case "a":
      for (let i = 0; i < n; i++) { if (i > 2) break; }
      return 1;
    case "b":
      try { n.x(); } finally { return 2; }
  }
}
if (f("a", 4) === undefined) holder.a = { h: 1 };
if (f("b", 4) === undefined) holder.b = { h: 1 };
if (f("c", 4) === undefined) holder.c = { h: 1 };"#
        ),
        "c"
    );
}

#[test]
fn statements_before_the_switch_keep_the_rule() {
    assert_eq!(
        arms(
            r#"function f(k: any, n: any): any {
  if (n > 3) return 0;
  let t = n + 1;
  switch (k) {
    case "a":
      return t;
    case "b":
      throw new Error("b");
  }
}
if (f("a", 4) === undefined) holder.a = { h: 1 };
if (f("a", 1) === undefined) holder.b = { h: 1 };
if (f("zz", 1) === undefined) holder.c = { h: 1 };"#
        ),
        "c"
    );
}

#[test]
fn a_method_is_decided_per_receiver() {
    assert_eq!(
        arms(
            r#"class C {
  kind: any;
  constructor(kind: any) { this.kind = kind; }
  ch(): any { switch (this.kind) { case "gray": return 1; case "rgb": return 3; } }
}
class D {
  kind: any;
  constructor(kind: any) { this.kind = kind; }
  ch(): any { switch (this.kind) { case "gray": return 1; case "rgb": return 3; } }
}
if (new C("gray").ch() === undefined) holder.a = { h: 1 };
if (new C("rgb").ch() === undefined) holder.b = { h: 1 };
if (new D("gray").ch() === undefined) holder.c = { h: 1 };
if (new D("cmyk").ch() === undefined) holder.d = { h: 1 };"#
        ),
        // Each receiver's call is its own: the `D` born with "gray" too.
        "d"
    );
}

#[test]
fn a_generator_and_an_async_body_keep_their_results() {
    // A generator's result is a runtime object and an async body's is a
    // promise: whatever the body returns stays behind them.
    let pf = facts(&src(
        r#"function* g(k: any): any { switch (k) { case "a": return 1; case "b": return 2; } }
async function h(k: any): Promise<any> { switch (k) { case "a": return 1; case "b": return 2; } }
const it = g("zz");
if (it.next().value === undefined) holder.a = { h: 1 };
h("zz").then((v: any) => { if (v === undefined) holder.b = { h: 1 }; });
h("a").then((v: any) => { if (v === undefined) holder.c = { h: 1 }; });"#,
    ));
    assert!(stored(&pf, "a"), "{}", pf.dump_text());
    assert!(stored(&pf, "b"), "{}", pf.dump_text());
}

#[test]
fn the_dump_lists_the_bodies_the_rule_decides() {
    let pf = facts(&src(&format!(
        "{KIND}\nfunction other(k: any): any {{ switch (k) {{ case \"a\": return 1; }} }}\nconsole.log(ch(\"gray\"), other(1));"
    )));
    let text = pf.dump_text();
    let lines: Vec<&str> = text
        .lines()
        .filter(|l| l.starts_with("# switch_total "))
        .collect();
    assert_eq!(lines.len(), 2, "{text}");
    assert_eq!(
        lines.iter().filter(|l| l.ends_with("open=0")).count(),
        1,
        "{text}"
    );
    assert_eq!(
        lines.iter().filter(|l| l.ends_with("open=1")).count(),
        1,
        "{text}"
    );
}

#[test]
fn sabotage_keeps_an_open_switch_shut() {
    let head = format!("{KIND}\nif (ch(\"cmyk\") === undefined) holder.a = {{ h: 1 }};");
    assert_eq!(arms(&head), "a", "the arm runs without the sabotage");
    assert_eq!(
        arms_with(
            &head,
            FactsConfig {
                sabotage: Some("switchtotal".into()),
                ..FactsConfig::default()
            }
        ),
        "",
        "the sabotage says the result is never undefined"
    );
}

/// The functions the rule decided in `src`, each with the number of
/// summary instances (runs) the solve made of it; 0 for a body that has no
/// summary (one a rule touching another body's node refuses).
fn decided_runs(src: &str) -> Vec<usize> {
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = Box::leak(Box::new(foreign_code(
        perry_hir::lower_module(&module, "t", "t.ts").expect("lowers"),
    )));
    let mut g = crate::r#gen::Gen::new(vec![("t.ts", &*hir)], false, false);
    g.m.max_work = 50_000_000;
    g.register_all();
    g.link_exports();
    g.walk_all();
    g.feed_parent_values();
    g.m.summarize_and_replay();
    g.m.solve();
    assert!(!g.m.switch_totals.is_empty(), "the rule decided no body");
    g.m.switch_totals
        .iter()
        .map(|&(_, f, _)| {
            if g.m.sum.of.contains_key(&f) {
                g.m.sum.insts.iter().filter(|it| it.f == f).count()
            } else {
                0
            }
        })
        .collect()
}

/// A discriminant that is another body's node, read by a body that runs
/// as a summary instance for each of two callers: the rule belongs to
/// each instance's own copy of the read and feeds that instance's own
/// result. On the shared node it would feed one result, and the other
/// caller would be told `undefined` cannot come back.
#[test]
fn a_module_discriminant_decides_each_instance_of_the_body() {
    let head = r#"
let mode: any = "gray";
function pick(o: any): any {
  if (o) return o;
  switch (mode) {
    case "gray":
      return 1;
    case "rgb":
      return 3;
  }
}
if (pick(0) === undefined) holder.a = { h: 1 };
if (pick(null) === undefined) holder.b = { h: 1 };
"#;
    assert!(
        decided_runs(&src(head)).iter().all(|&n| n >= 2),
        "{:?}",
        decided_runs(&src(head))
    );
    // Every value `mode` holds matches a case: neither caller gets `undefined`.
    assert_eq!(arms(head), "");
    // A value no case equals reaches `mode`: both callers may.
    let open = format!("{head}\nfunction set(m: any) {{ mode = m; }}\nset(\"cmyk\");");
    assert_eq!(arms(&open), "ab");
    assert!(decided_runs(&src(&open)).iter().all(|&n| n >= 2));
}

#[test]
fn a_captured_discriminant_decides_each_instance_of_the_closure() {
    // Each caller is its own closure over its own `kind`, called twice.
    let head = r#"
function mk(kind: any): any {
  return (o: any): any => {
    if (o) return o;
    switch (kind) {
      case "gray":
        return 1;
      case "rgb":
        return 3;
    }
  };
}
const g = mk("gray");
const r = mk("cmyk");
if (g(0) === undefined) holder.a = { h: 1 };
if (g(null) === undefined) holder.b = { h: 1 };
if (r(0) === undefined) holder.c = { h: 1 };
if (r(null) === undefined) holder.d = { h: 1 };
"#;
    assert!(
        decided_runs(&src(head)).iter().all(|&n| n >= 2),
        "{:?}",
        decided_runs(&src(head))
    );
    // `g` holds a matching kind; `r` holds one no case equals.
    assert_eq!(arms(head), "cd");
}

#[test]
fn a_grandparent_discriminant_decides_each_instance_of_the_closure() {
    let head = r#"
function mk(kind: any): any {
  return () => (o: any): any => {
    if (o) return o;
    switch (kind) {
      case "gray":
        return 1;
      case "rgb":
        return 3;
    }
  };
}
const g = mk("gray")();
const r = mk("cmyk")();
if (g(0) === undefined) holder.a = { h: 1 };
if (g(null) === undefined) holder.b = { h: 1 };
if (r(0) === undefined) holder.c = { h: 1 };
if (r(null) === undefined) holder.d = { h: 1 };
"#;
    assert!(
        decided_runs(&src(head)).iter().all(|&n| n >= 2),
        "{:?}",
        decided_runs(&src(head))
    );
    assert_eq!(arms(head), "cd");
}

#[test]
fn a_method_reads_a_module_discriminant_per_receiver() {
    let head = r#"
let mode: any = "gray";
class K {
  m(o: any): any {
    if (o) return o;
    switch (mode) {
      case "gray":
        return 1;
      case "rgb":
        return 3;
    }
  }
}
const x = new K();
const y = new K();
if (x.m(0) === undefined) holder.a = { h: 1 };
if (y.m(null) === undefined) holder.b = { h: 1 };
"#;
    assert!(
        decided_runs(&src(head)).iter().all(|&n| n >= 2),
        "{:?}",
        decided_runs(&src(head))
    );
    assert_eq!(arms(head), "");
}
