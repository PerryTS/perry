//! ORDERFIX1: the facts do not depend on the worklist order. A monotone
//! fixpoint reaches the same least solution in every order; a rule that reads
//! a node lattice (its String constants, Symbol identities or interval)
//! without being re-run when only that lattice grows (`Cons::carries_strs`,
//! `carries_syms`, `carries_range`) loses whatever arrives after its first
//! run, and which order loses it is luck. Each fixture is solved under FIFO,
//! LIFO and three seeded shuffles; the order-independent dump must match.
//!
//! `cloneU` (ORDERDEP1 f2): the outer for-in body holds an inner for-in, so
//! it is one shared named run whose key node holds the constants of every
//! subject; `dst[u] = {}` is `StoreKeyed` on that key. Under LIFO the second
//! constant arrives alone (a strs-only delta) and, without `StoreKeyed` in
//! `carries_strs`, `dst.a` was never stored: the facts said `x.a` reads
//! `undefined` only, where node prints `{}`.

use super::*;
use crate::model::WlOrder;

const ORDERS: [WlOrder; 5] = [
    WlOrder::Fifo,
    WlOrder::Lifo,
    WlOrder::Shuffle(1),
    WlOrder::Shuffle(2),
    WlOrder::Shuffle(3),
];

const F2: &str = r#"function cloneU(src: any): any {
  const dst: any = {};
  for (const u in src) {
    dst[u] = {};
    for (const p in src[u]) {}
  }
  return dst;
}
const x: any = cloneU({ a: {} });
cloneU({ b: {} });
console.log(x.a);
"#;

const ESCAPED_BESIDE_TOP: &str = r#"const k: any = JSON.parse('"c"');
const q: any = { b: { a: 2 } };
q.__defineGetter__(k, () => 3);
console.log(q.b);
"#;

/// The callbacks meet `o` first and the unknown value later: a copy into an
/// unknown target is a write through it, as a store is.
const ESCAPED_COPY: &str = r#"const f: any = new Function(process.argv[4]);
const o: any = {};
const list: any[] = [o];
function each(cb: any): void { for (const x of list) cb(x); }
each((x: any) => { x.m1 = 1; });
each((x: any) => { Object.assign(x, { m2: 2 }); });
each((x: any) => { Reflect.set(x, "m3", 3); });
o.lit = 1;
f.call(o);
list.push(f());
console.log(o.m1, o.m2, o.m3, o.lit, o.none);
"#;

/// The ORDERDEP1 fixtures (`/root/ORDERDEP1/fx`): the `cloneUniforms` shape
/// cut down one statement at a time, plus one per rule ORDERFIX1 added to a
/// re-run list.
const FIXTURES: &[(&str, &str)] = &[
    ("f2", F2),
    (
        // R-ANNEXB-ANY: a key of two constants and an unknown String, two
        // functions, two receivers.
        "annexb_unknown_key",
        r#"const ks: any[] = ["a", "b", JSON.parse('"c"')];
function def(o: any, k: any, f: any): void { o.__defineGetter__(k, f); }
function g(this: any): any { return this.a; }
const p: any = { a: 1 };
const q: any = { b: { a: 2 } };
function r(): any { return 3; }
def(p, ks[0], g);
def(r, ks[1], r);
def(q, ks[2], r);
console.log(p.a, q.b, (r as any).b);
"#,
    ),
    // An escaped object beside an unknown value: whether the formatter's
    // hook read meets the object itself depends on which arrives first, so
    // its layout lists no key only a read made.
    ("escaped_beside_top", ESCAPED_BESIDE_TOP),
    ("escaped_copy_late_top", ESCAPED_COPY),
    (
        // One source copied at two sites, one of which meets an unknown
        // value: each site's writes are its own.
        "escaped_copy_two_sites",
        r#"const f: any = new Function(process.argv[4]);
const o: any = {};
const c: any = { ck: 1, cj: 2 };
function a(w: any): void { Object.assign(w, c); }
function b(w: any): void { Object.assign(w, c); }
a(o);
b(o);
a(f());
f.call(o);
console.log(o.ck, o.cj, o.none);
"#,
    ),
    (
        "escaped_two_receivers",
        r#"const k: any = JSON.parse('"c"');
const p: any = { a: 1 };
const q: any = { b: { a: 2 } };
function g(this: any): any { return this.a; }
p.__defineGetter__(k, g);
q.__defineGetter__(k, g);
console.log(p.a, q.b);
"#,
    ),
    (
        "c1",
        r#"function cloneU(src: any): any {
  const dst: any = {};
  for (const u in src) {
    dst[u] = {};
    for (const p in src[u]) dst[u][p] = 0;
  }
  return dst;
}
const x: any = cloneU({ a: {} });
cloneU({ b: {} });
console.log(x.a);
"#,
    ),
    (
        "a1",
        r#"function cloneU(src: any): any {
  const dst: any = {};
  for (const u in src) {
    dst[u] = {};
    for (const p in src[u]) dst[u][p] = src[u][p];
  }
  return dst;
}
let cur: any = { a: { value: 1 }, b: { value: "x" } };
for (let i = 0; i < 3; i++) cur = cloneU(cur);
const m: any = { uniforms: cloneU({ shadow: { value: null } }) };
m.uniforms.shadow.value = 5;
console.log(cur.a.value, cur.b.value, m.uniforms.shadow.value);
"#,
    ),
    (
        "a2",
        r#"function cloneU(src: any): any {
  const dst: any = {};
  for (const u in src) dst[u] = {};
  return dst;
}
let cur: any = { a: 1 };
cur = cloneU(cur);
cur = cloneU(cur);
console.log(cur.a);
"#,
    ),
    (
        "b1",
        r#"function cloneU(src: any): any {
  const dst: any = {};
  for (const u in src) {
    dst[u] = {};
    for (const p in src[u]) dst[u][p] = src[u][p];
  }
  return dst;
}
let cur: any = { a: { value: 1 } };
cur = cloneU(cur);
const m: any = { uniforms: cloneU({ shadow: { value: null } }) };
console.log(cur.a.value, m.uniforms.shadow.value);
"#,
    ),
    (
        "d5",
        r#"function cloneU(src: any): any {
  const dst: any = {};
  for (const u in src) {
    dst[u] = {};
    for (const p in src[u]) dst[u][p] = src[u][p];
  }
  return dst;
}
let cur: any = { a: { value: 1 }, b: { value: "x" } };
cur = cloneU(cur);
const m: any = { uniforms: cloneU({ shadow: { value: null } }) };
m.uniforms.shadow.value = 5;
console.log(cur.a.value, cur.b.value, m.uniforms.shadow.value);
"#,
    ),
    (
        "e2",
        r#"function cloneU(src: any): any {
  const dst: any = {};
  for (const u in src) {
    dst[u] = {};
    for (const p in src[u]) dst[u][p] = src[u][p];
  }
  return dst;
}
let cur: any = { a: { value: 1 } };
cur = cloneU(cur);
const m: any = { uniforms: cloneU({ shadow: 1 }) };
console.log(cur.a.value, m.uniforms.shadow);
"#,
    ),
    (
        "f4",
        r#"function cloneU(src: any): any {
  const dst: any = {};
  for (const u in src) {
    dst[u] = {};
    for (const p in dst[u]) dst[u][p] = 0;
  }
  return dst;
}
const x: any = cloneU({ a: {} });
cloneU({ b: {} });
console.log(x.a);
"#,
    ),
    // DefineKeyed (+ its StoreKeyed): a data define per for-in key.
    (
        "define_keyed",
        r#"function cloneD(src: any): any {
  const dst: any = {};
  for (const u in src) {
    Object.defineProperty(dst, u, { value: {}, enumerable: true, configurable: true, writable: true });
    for (const p in src[u]) {}
  }
  return dst;
}
const x: any = cloneD({ a: {} });
cloneD({ b: {} });
console.log(x.a);
"#,
    ),
    // AccessorKeyed: a getter per for-in key.
    (
        "accessor_keyed",
        r#"function cloneG(src: any): any {
  const dst: any = {};
  for (const u in src) {
    Object.defineProperty(dst, u, { get() { return {}; }, enumerable: true, configurable: true });
    for (const p in src[u]) {}
  }
  return dst;
}
const x: any = cloneG({ a: {} });
cloneG({ b: {} });
console.log(x.a);
"#,
    ),
    // DeleteKeyed: a delete per for-in key (node: `undefined 1`).
    (
        "delete_keyed",
        r#"function drop(src: any): any {
  const dst: any = { a: 1, b: 1 };
  for (const u in src) {
    delete dst[u];
    for (const p in src[u]) {}
  }
  return dst;
}
const x: any = drop({ a: {} });
drop({ b: {} });
console.log(x.a, x.b);
"#,
    ),
    // DefineAnyKey and IdxKeyCall: a parameter key whose constants arrive
    // one call at a time.
    (
        "define_any_key_call",
        r#"function def(o: any, k: string) {
  Object.defineProperty(o, k, { value: {}, enumerable: true, configurable: true, writable: true });
}
const d: any = {};
def(d, "a");
def(d, "b");
function pick(o: any, k: string): any { return o[k](); }
const o: any = { a() { return 1; }, b() { return "s"; } };
console.log(d.a, d.b, pick(o, "a"), pick(o, "b"));
"#,
    ),
    // GreaterThan / IntegerEqual / SameObject / DeclaredArm: natives that
    // compare or narrow a Number whose interval grows in a loop.
    // ORDERFIX2 cause A: `"s" + i` reads the interval of `i` (`Cons::Plus`,
    // `plus_strs`); under LIFO the interval grew after the first run and,
    // without `Plus` in `carries_range`, the key stayed `"s0"`: no shaped
    // store, so the copy never met the setter `s20` (its body inactive).
    (
        "plus_range_setter",
        r#"function hit(v: number) { console.log("set", v); }
const o: any = Object.create({ set s20(v: number) { hit(v); } });
const s: any = {}; for (let i = 0; i < 40; i++) s["s" + i] = i;
Object.assign(o, s);
"#,
    ),
    (
        "plus_range_setter_late_copy",
        r#"function hit(v: number) { console.log("set", v); }
class W { set s20(v: number) { hit(v); } }
const o: any = new W();
const s: any = {};
function copy() { Object.assign(o, s); }
for (let i = 0; i < 40; i++) s["s" + i] = i;
copy();
"#,
    ),
    // ORDERFIX3 cause B1: `globalThis[k] = true` with `k` a Symbol or any
    // String. Under LIFO the key's Symbol and String arrived in one delta
    // and `Cons::StoreIndexed` made one any-key store of their union: an
    // unmodeled write of every global, so the `Map` read was ⊤ (FIFO, one
    // kind per delta: the Symbol store and the any-String store, `Map` =
    // the builtin or `true`, as node shows with `a Map`).
    (
        "sym_or_str_global_key",
        r#"const holder: any = { xv: 0 };
(() => { let k: any = Symbol.for("p");
if (process.argv[2] === "a") k = process.argv[3];
(() => { (globalThis as any)[k] = true; })(); })();
const x: any = Map;
holder.xv = x;
console.log(holder.xv);
"#,
    ),
    // ORDERFIX3 cause B2: the program's own accessor on a program global
    // key. Under LIFO the accessor was noted before the descriptor's data
    // store, which then left the global's field for a native write and
    // made the read ⊤ (FIFO: the field, then the accessor; node: `o`).
    (
        "defglobal_accessor_before_store",
        r#"class H { v: any = 0; }
class O { k: number = 1; }
const h = new H();
const o = new O();
Object.defineProperties(globalThis, { wid: { get: () => o } });
h.v = (globalThis as any).wid;
console.log(h.v);
"#,
    ),
    // NARROWELSE1: the arms of an `if`, `?:` and `switch` start from the
    // state before the first one; the after-state is their join.
    (
        "narrow_else_arms",
        r#"function parse(stop: number, c: boolean, k: number): number {
  let pos = 0;
  let n = 0;
  while (pos < stop) {
    if (c) { pos = pos + 3; } else { n += pos; pos++; }
    n += c ? (pos = pos + 1) : pos;
    switch (k) { case 1: pos = pos + 2; break; case 2: n += pos; }
    pos++;
  }
  return pos + n;
}
console.log(parse(10, process.argv.length > 5, process.argv.length));
"#,
    ),
    (
        "range_natives",
        r#"const arr = [1, 2, 3];
let i = 0;
for (let k = 0; k < 5; k++) i = i + 1;
let s = "a";
for (let k = 0; k < 3; k++) s = s + "b";
console.log(arr.at(i), Number.isInteger(i), Object.is(i, 3), arr.indexOf(i), arr.slice(i), s.padStart(i, s), [s].includes(s));
"#,
    ),
    (
        // R-MAP-GET-KEY (`Cons::MapKeyed` carries the key's Strings): the
        // key of `put` gains its constants one call at a time and turns any
        // String last; each `get` reads the values of its key.
        "map_get_key",
        r#"const m = new Map<any, any>();
const put = (k: any, v: any) => { m.set(k, v); };
put("a", () => "a");
const read = (k: string) => m.get(k);
const r1 = read("a")();
put(["a", "b"][process.argv.length > 99 ? 1 : 0] + "", () => "late");
put(String.fromCharCode(98), () => "any");
put(1, () => "one");
console.log(r1, read("a")(), m.get("b")(), m.get(1)(), m.get("c"));
"#,
    ),
    // The `thisArg` of a builtin's callback (`tests::callback_this_arg`).
    (
        "this_arg_literal",
        r#"const V: any = { m: "wrong", n: 2 };
const more = process.argv.length > 9;
function g(this: any) { this.zq = V; }
[1].forEach(g, Array.prototype);
const a: any = [3];
const o: any = more ? { n: 1 } : (a.zq || { n: 1 });
console.log(o.n);
"#,
    ),
    (
        "this_arg_from_value",
        r#"const V: any = { m: "wrong", n: 2 };
const more = process.argv.length > 9;
function g(this: any) { this.zq = V; return 1; }
const b: any = { f: Array.from }; b.f.call(Array, [1], g, Array.prototype);
const a: any = [3];
const o: any = more ? { n: 1 } : (a.zq || { n: 1 });
console.log(o.n);
"#,
    ),
    (
        "this_arg_typed_from_call",
        r#"const V: any = { m: "wrong", n: 2 };
const more = process.argv.length > 9;
function g(this: any) { this.zq = V; return 1; }
const U: any = { p: 1 };
const show = (h: any) => { const o: any = more ? { n: 1 } : (h.zq || { n: 1 }); console.log(o.n); };
(Uint8Array.from as any).call(Uint8Array, [1], g, Array.prototype); show([3]);
"#,
    ),
    (
        "this_arg_from_async",
        r#"const V: any = { m: "wrong", n: 2 };
const more = process.argv.length > 9;
function g(this: any) { this.zq = V; return 1; }
const U: any = { p: 1 };
const show = (h: any) => { const o: any = more ? { n: 1 } : (h.zq || { n: 1 }); console.log(o.n); };
(async () => { await (Array as any).fromAsync([1], g, Array.prototype); show([3]); })();
"#,
    ),
];

fn solve_in(src: &str, order: WlOrder, sabotage: Option<&str>) -> String {
    let cfg = FactsConfig {
        wl_order: Some(order),
        sabotage: sabotage.map(str::to_string),
        ..FactsConfig::default()
    };
    order_free(&facts_with(src, cfg).dump_text())
}

/// The dump's order-independent form (ORDERDEP1 `norm.py`): the site,
/// template, field, fact and module lines (`S`/`I`/`T`/`F`/`FACT`/`M`; a
/// field line keyed by its template), every `{...}` set sorted, the ids
/// solving creates (`@callN`, `#N`, ...) masked, the lines sorted.
/// `adds_keys` keeps only zero / non-zero: it counts store applications that
/// add a key, which the order may repeat, and every reader asks `!= 0`
/// (`records.rs`, `rest_fields.rs`, `solve/define.rs`).
pub(crate) fn order_free(dump: &str) -> String {
    let mut out = Vec::new();
    let mut tmpl = String::new();
    for line in dump.lines() {
        let kind = line.split(' ').next().unwrap_or("");
        let line = if line.starts_with("T ") {
            tmpl = line.split(' ').nth(1).unwrap_or("").to_string();
            adds_keys_bit(line)
        } else if line.starts_with("  F ") {
            format!("F@{tmpl} {}", line.trim())
        } else if matches!(kind, "S" | "I" | "FACT" | "M") {
            line.to_string()
        } else {
            continue;
        };
        out.push(norm_line(&mask_ids(&line)));
    }
    out.sort();
    out.join("\n")
}

fn adds_keys_bit(line: &str) -> String {
    let Some(i) = line.find(" adds_keys=") else {
        return line.to_string();
    };
    let v = i + " adds_keys=".len();
    let end = line[v..].find(' ').map_or(line.len(), |e| v + e);
    let bit = if &line[v..end] == "0" { "0" } else { "+" };
    format!("{}{bit}{}", &line[..v], &line[end..])
}

fn mask_ids(line: &str) -> String {
    let b = line.as_bytes();
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c == b'@' || c == b'#' {
            let mut j = i + 1;
            if c == b'@' {
                for p in ["call", "new", "n", "tok", "site", "inst", ""] {
                    let k = j + p.len();
                    if line[j..].starts_with(p) && b.get(k).is_some_and(u8::is_ascii_digit) {
                        j = k;
                        break;
                    }
                }
            }
            if b.get(j).is_some_and(u8::is_ascii_digit) {
                out.push_str(&line[i..j]);
                out.push('#');
                while b.get(j).is_some_and(u8::is_ascii_digit) {
                    j += 1;
                }
                i = j;
                continue;
            }
        }
        out.push(c as char);
        i += 1;
    }
    out
}

fn norm_line(line: &str) -> String {
    let mut out = String::new();
    let mut i = 0;
    while let Some(j) = line[i..].find("={").map(|j| i + j) {
        out.push_str(&line[i..j + 2]);
        let mut k = j + 2;
        let mut depth = 1;
        let b = line.as_bytes();
        while k < b.len() && depth > 0 {
            match b[k] {
                b'{' => depth += 1,
                b'}' => depth -= 1,
                _ => {}
            }
            k += 1;
        }
        let body = &line[j + 2..k.saturating_sub(1).max(j + 2)];
        let mut parts: Vec<String> = split_top(body).into_iter().map(|p| norm_line(&p)).collect();
        parts.sort();
        out.push_str(&parts.join(","));
        out.push('}');
        i = k;
    }
    out.push_str(&line[i..]);
    out
}

fn split_top(body: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut cur = String::new();
    for ch in body.chars() {
        match ch {
            '{' | '[' | '(' => depth += 1,
            '}' | ']' | ')' => depth -= 1,
            _ => {}
        }
        if ch == ',' && depth == 0 {
            parts.push(std::mem::take(&mut cur));
        } else {
            cur.push(ch);
        }
    }
    if !cur.is_empty() {
        parts.push(cur);
    }
    parts
}

/// The first line where two dumps differ, for the failure message.
fn first_diff(a: &str, b: &str) -> String {
    let (la, lb): (Vec<&str>, Vec<&str>) = (a.lines().collect(), b.lines().collect());
    let only_a: Vec<&&str> = la.iter().filter(|l| !lb.contains(l)).take(4).collect();
    let only_b: Vec<&&str> = lb.iter().filter(|l| !la.contains(l)).take(4).collect();
    format!("only first: {only_a:#?}\nonly second: {only_b:#?}")
}

#[test]
fn facts_do_not_depend_on_the_worklist_order() {
    for (name, src) in FIXTURES {
        let fifo = solve_in(src, WlOrder::Fifo, None);
        assert!(
            fifo.lines().any(|l| l.starts_with("S ")),
            "{name}: no sites"
        );
        for order in &ORDERS[1..] {
            let other = solve_in(src, *order, None);
            assert!(
                fifo == other,
                "{name}: FIFO and {order:?} differ\n{}",
                first_diff(&fifo, &other)
            );
        }
    }
}

/// The programs with an escaped object beside an unknown value, in more
/// orders: the first five meet the difference by luck.
const ESCAPED: [&str; 5] = [
    "annexb_unknown_key",
    "escaped_beside_top",
    "escaped_copy_late_top",
    "escaped_copy_two_sites",
    "escaped_two_receivers",
];

#[test]
fn an_escaped_layout_does_not_depend_on_the_worklist_order() {
    for name in ESCAPED {
        let src = FIXTURES.iter().find(|(n, _)| *n == name).unwrap().1;
        let fifo = solve_in(src, WlOrder::Fifo, None);
        for order in std::iter::once(WlOrder::Lifo).chain((1..=40).map(WlOrder::Shuffle)) {
            let other = solve_in(src, order, None);
            assert!(
                fifo == other,
                "{name}: FIFO and {order:?} differ\n{}",
                first_diff(&fifo, &other)
            );
        }
    }
}

/// The suite runs in one fixed order (`PERRY_FACTS_TEST_ORDER`), which
/// replaces the orders a control compares.
fn one_order() -> bool {
    std::env::var_os("PERRY_FACTS_TEST_ORDER").is_some()
}

#[test]
fn an_escaped_layout_with_read_rows_depends_on_the_order() {
    // Negative control (`escrows`): with every field listed, some order
    // gives another dump.
    if one_order() {
        return;
    }
    let dump = |o| solve_in(ESCAPED_BESIDE_TOP, o, Some("escrows"));
    let fifo = dump(WlOrder::Fifo);
    assert!((1..=40).any(|s| dump(WlOrder::Shuffle(s)) != fifo));
}

/// `o` escapes. `w` holds it beside an unknown value: whether a store
/// through `w` meets `o` itself depends on which arrives first. The stores
/// through `o` alone always do. (The global `u` reads may be one the unseen
/// module made, so it is unknown.)
const ESCAPED_STORES: &str = r#"import "unseen-host";
const f: any = new Function(process.argv[4]);
const u: any = (globalThis as any)[process.argv[2]];
const o: any = {};
const w: any = process.argv.length > 2 ? u : o;
w.both = 1;
o.own = 2;
Object.defineProperty(w, "def", { value: 1 });
Object.defineProperty(w, "acc", { get() { return 1; } });
Object.defineProperty(o, "getter", { get() { return 1; } });
Object.assign(w, { cp: 1 });
f.call(o);
console.log(o.read);
"#;

/// The keys the layout of `o` in `ESCAPED_STORES` lists.
fn escaped_store_keys(order: WlOrder, sabotage: Option<&str>) -> Vec<String> {
    let pf = facts_with(
        ESCAPED_STORES,
        FactsConfig {
            wl_order: Some(order),
            sabotage: sabotage.map(str::to_string),
            ..FactsConfig::default()
        },
    );
    let t = pf
        .templates
        .iter()
        .find(|t| t.fields.iter().any(|f| f.key == "own"))
        .unwrap_or_else(|| panic!("no layout lists `own`\n{}", pf.dump_text()));
    assert!(t.escape.is_some(), "{}", pf.dump_text());
    let mut keys: Vec<String> = t.fields.iter().map(|f| f.key.clone()).collect();
    keys.sort();
    keys
}

#[test]
fn an_escaped_layout_lists_the_keys_the_program_stores() {
    for order in [WlOrder::Fifo, WlOrder::Lifo]
        .into_iter()
        .chain((1..=40).map(WlOrder::Shuffle))
    {
        assert_eq!(escaped_store_keys(order, None), ["getter", "own"]);
    }
}

#[test]
fn an_escaped_layout_with_rows_stored_beside_top_depends_on_the_order() {
    // Negative control (`escrowtop`): with the stores through `w` listed
    // when they met `o`, some order lists other keys.
    if one_order() {
        return;
    }
    let keys = |o| escaped_store_keys(o, Some("escrowtop"));
    let fifo = keys(WlOrder::Fifo);
    assert!((1..=40).any(|s| keys(WlOrder::Shuffle(s)) != fifo));
}

/// The field `a` of `cloneU`'s `dst` (no birth keys, written by the keyed
/// store): what its F line says. `a` is a late key of `dst`'s literal
/// (R-LATE-SLOTS), so the line names its late slot; it is the `a` that is
/// not definite (the argument literal `{ a: {} }` is born with its `a`).
fn dst_a(dump: &str) -> String {
    dump.lines()
        .find(|l| l.starts_with("F@") && l.contains(" F a slot=") && l.contains(" definite=0 "))
        .unwrap_or("")
        .to_string()
}

#[test]
fn f2_stores_every_key_under_lifo() {
    // Node prints `{}`: `dst.a` holds the object `dst[u] = {}` stores.
    for order in ORDERS {
        let a = dst_a(&solve_in(F2, order, None));
        assert!(
            a.contains("kind=undef|obj{") || a.contains("kind=obj{"),
            "{order:?}: {a}"
        );
        assert!(!a.contains("writers=0/0"), "{order:?}: {a}");
    }
}

#[test]
fn f2_loses_the_store_without_the_rerun() {
    // Negative control: the re-run lists as they were (`rerunlists`) lose
    // the second constant's store under LIFO: `dst.a` is never written.
    let a = dst_a(&solve_in(F2, WlOrder::Lifo, Some("rerunlists")));
    assert!(
        a.contains("writers=0/0") && a.contains("kind=undef "),
        "{a}"
    );
}
