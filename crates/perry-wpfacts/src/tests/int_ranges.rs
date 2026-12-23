//! Integer intervals on Number bindings (`model::range`): each test names the
//! values a binding takes at run time and checks the proven interval covers
//! them (soundness), and where a bound is expected, that it is found.

use std::collections::HashMap;

/// `name -> int_range` for every `let`/parameter of `t.ts` (the first binding
/// of a name wins; test programs use distinct names).
pub(super) fn ranges(src: &str) -> HashMap<String, Option<(i64, i64)>> {
    ranges_with(src, &Default::default())
}

/// [`ranges`] under `cfg`.
fn ranges_with(src: &str, cfg: &crate::FactsConfig) -> HashMap<String, Option<(i64, i64)>> {
    ranges_prepared(src, cfg, |_| {})
}

/// [`ranges_with`] of the module after `prep` (a HIR pass).
fn ranges_prepared(
    src: &str,
    cfg: &crate::FactsConfig,
    prep: impl FnOnce(&mut perry_hir::Module),
) -> HashMap<String, Option<(i64, i64)>> {
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let mut hir =
        super::foreign_code(perry_hir::lower_module(&module, "t", "t.ts").expect("lowers"));
    prep(&mut hir);
    let pf = crate::compute(&[("t.ts".to_string(), &hir)], cfg);
    let mb = pf.bindings_for("t.ts").expect("module bindings");
    let text = format!("{hir:?}");
    let mut names: HashMap<u32, String> = HashMap::new();
    for pat in ["Let { id: ", "Param { id: "] {
        let mut rest = text.as_str();
        while let Some(i) = rest.find(pat) {
            rest = &rest[i + pat.len()..];
            let num: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            if let (Ok(id), Some(j)) = (num.parse::<u32>(), rest.find("name: \"")) {
                let name: String = rest[j + 7..].chars().take_while(|c| *c != '"').collect();
                names.entry(id).or_insert(name);
            }
        }
    }
    let mut out = HashMap::new();
    for (id, b) in &mb.locals {
        if let Some(name) = names.get(id) {
            out.entry(name.clone()).or_insert(b.int_range);
        }
    }
    out
}

/// `name` has no finite bound: no interval, or one reaching
/// `range::BIG`.
fn unbounded(r: &HashMap<String, Option<(i64, i64)>>, name: &str) -> bool {
    use crate::model::range::BIG;
    match r.get(name) {
        Some(Some((lo, hi))) => *lo <= -BIG || *hi >= BIG,
        Some(None) => true,
        None => panic!("no binding {name} in {r:?}"),
    }
}

/// The birth length 4 no longer bounds counter `name` (below the length):
/// no interval, or one past 3. Rule R-LEN still bounds it below 2^32.
fn moved(r: &HashMap<String, Option<(i64, i64)>>, name: &str) -> bool {
    match r.get(name) {
        Some(Some((_, hi))) => *hi > 3,
        Some(None) => true,
        None => panic!("no binding {name} in {r:?}"),
    }
}

/// The proven interval of `name` covers `[lo, hi]` (or there is none).
fn covers(r: &HashMap<String, Option<(i64, i64)>>, name: &str, lo: i64, hi: i64) -> bool {
    match r.get(name) {
        Some(Some((a, b))) => *a <= lo && hi <= *b,
        Some(None) => true,
        None => panic!("no binding {name} in {r:?}"),
    }
}

#[test]
fn literals_and_operators_have_exact_intervals() {
    let r = ranges(
        "const x = 5; const y = x + 2; const z = y & 127; const w = (y * 3) % 4;\n\
         console.log(x, y, z, w);",
    );
    assert_eq!(r["x"], Some((5, 5)));
    assert_eq!(r["y"], Some((7, 7)));
    // Two single values: the mask's exact result (`range::eval_exact`).
    assert_eq!(r["z"], Some((7, 7)));
    assert!(covers(&r, "w", 1, 1));
}

/// A mask of an interval that is not one value keeps the mask's bound.
#[test]
fn a_mask_of_an_interval_is_bounded_by_the_mask() {
    let r = ranges(
        "function f(n: number): number { let s = 0; for (let i = 0; i < 9; i++) { const z = (i + n) & 127; s += z; } return s; }\n\
         console.log(f(1), f(2));",
    );
    assert_eq!(r["z"], Some((0, 127)));
}

#[test]
fn a_loop_test_bounds_its_counter() {
    let r = ranges(
        "function f(n: number): number {\n\
           let s = 0;\n\
           for (let i = 0; i < 100; i++) { if ((i & 8) !== 0) { i += 7; continue; } s += i * n; }\n\
           return s;\n\
         }\n\
         console.log(f(1), f(2));",
    );
    let (lo, hi) = r["i"].expect("the counter is bounded");
    assert!(lo <= 0 && hi >= 107, "i holds 0..=107: {:?}", r["i"]);
    // Widening climbs a threshold ladder; the test bound stops it well below
    // the int32 range. The shared node also observes the copies of both
    // calls (rule R-OBS-SUPERSET), whose climb stops one rung higher.
    assert!(hi <= 65535, "the test bounds the climb: {:?}", r["i"]);
    // The accumulator has no bound.
    assert!(unbounded(&r, "s"), "s: {:?}", r["s"]);
}

#[test]
fn a_filter_follows_its_host_as_the_host_grows() {
    // The element interval grows while the loop counter's does; the `??`
    // result must cover the final one, not the first delivery.
    let r = ranges(
        "const arr: number[] = [];\n\
         for (let i = 0; i < 50; i++) arr.push(i & 15);\n\
         class B {\n\
           board: number[] = new Array<number>(128).fill(0);\n\
           set(i: number, v: number): void { this.board[i] = v; }\n\
           at(i: number): number { return this.board[i] ?? 0; }\n\
         }\n\
         const b = new B();\n\
         for (let k = 0; k < 100; k++) b.set(k & 127, (k & 7) - 3);\n\
         let t = 0;\n\
         for (let j = 0; j < 50; j++) {\n\
           const e = arr[j] ?? 0;\n\
           const p = b.at(j & 127);\n\
           const a = Math.abs(p);\n\
           const m = Math.min(7, p + 4);\n\
           t += e + p + a + m;\n\
         }\n\
         console.log(t);",
    );
    assert!(covers(&r, "e", 0, 15), "e: {:?}", r["e"]);
    assert!(covers(&r, "p", -3, 4), "p: {:?}", r["p"]);
    assert!(covers(&r, "a", 0, 4), "a: {:?}", r["a"]);
    assert!(covers(&r, "m", 1, 7), "m: {:?}", r["m"]);
}

#[test]
fn negative_zero_is_never_proven_an_integer() {
    let r = ranges(
        "function g(x: number): number { const n = -x; const z = x * -1; const q = -0; return n + z + q; }\n\
         console.log(g(0), g(3));",
    );
    assert_eq!(r["n"], None);
    assert_eq!(r["z"], None);
    assert_eq!(r["q"], None);
}

#[test]
fn a_parameter_covers_every_call() {
    let r = ranges(
        "function h(p: number): number { let acc = 0; for (let i = 0; i < p; i++) acc += i; return acc + p; }\n\
         console.log(h(3), h(40), h(-2));",
    );
    assert!(covers(&r, "p", -2, 40), "p: {:?}", r["p"]);
}

#[test]
fn an_array_literal_keeps_its_length_until_something_moves_it() {
    let r = ranges(
        "const K = [-33, -31, -18, -14, 14, 18, 31, 33];\n\
         const G: number[] = [1, 2, 3];\n\
         function f(sq: number): number {\n\
           let s = 0;\n\
           for (let j = 0; j < K.length; j++) { const kd = K[j]; s += kd * sq; }\n\
           for (let h = 0; h < G.length; h++) { const gd = G[h]; s += gd; }\n\
           return s;\n\
         }\n\
         G.push(4);\n\
         K[3] = 7;\n\
         console.log(f(2), f(3));",
    );
    // The in-range store `K[3] = 7` keeps K's length; widening stops the
    // climb at the ladder's next step.
    let (lo, hi) = r["j"].expect("j is bounded by K.length");
    assert!(lo <= 0 && (8..=127).contains(&hi), "j: {:?}", r["j"]);
    // `push` raises G's length to any array length (the length floor,
    // `solve::arr_len`): its counter's bound is the largest index.
    assert!(covers(&r, "h", 0, u32::MAX as i64 - 1), "h: {:?}", r["h"]);
}

#[test]
fn an_index_store_past_the_birth_length_moves_it() {
    let r = ranges(
        "const K = [1, 2, 3, 4];\n\
         function g(i: number): number { let s = 0; for (let j = 0; j < K.length; j++) s += K[j]; return s + i; }\n\
         function put(i: number): void { K[i] = 0; }\n\
         put(2); put(9);\n\
         console.log(g(1));",
    );
    // The length floor (`solve::arr_len`): the length is `[4, 10]`.
    assert!(covers(&r, "j", 0, 9), "j: {:?}", r["j"]);
}

#[test]
fn an_index_string_key_past_the_birth_length_moves_it() {
    // The key holds Number 1 first and the constant "9" only later (through
    // calls): the element store is already there when "9" arrives, so the
    // index string itself must name its index (`Cons::LenIndex`).
    let r = ranges(
        "const K = [1, 2, 3, 4];\n\
         function g(): number { let s = 0; for (let j = 0; j < K.length; j++) s += K[j]; return s; }\n\
         function id(x: any): any { return x; }\n\
         function put(k: any): void { K[k] = 0; }\n\
         put(1); put(id(id(id(\"9\"))));\n\
         console.log(g());",
    );
    assert!(covers(&r, "j", 0, 9), "j: {:?}", r["j"]);
}

#[test]
fn a_length_store_or_an_escape_moves_it() {
    let r = ranges(
        "const K = [1, 2, 3, 4];\n\
         const L = [1, 2, 3, 4];\n\
         function g(): number { let s = 0; for (let j = 0; j < K.length; j++) s += j; for (let q = 0; q < L.length; q++) s += q; return s; }\n\
         K.length = 100;\n\
         Object.defineProperty(L, \"length\", { value: 1 });\n\
         console.log(g());",
    );
    assert!(moved(&r, "j"), "j: {:?}", r["j"]);
    assert!(moved(&r, "q"), "q: {:?}", r["q"]);
}

#[test]
fn an_array_unknown_code_holds_has_no_length() {
    // `external` (undeclared) is the unseen module's code.
    let r = ranges(&super::unseen(
        "const M = [1, 2, 3, 4];\n\
         function g(): number { let s = 0; for (let w = 0; w < M.length; w++) s += w; return s; }\n\
         external(M);\n\
         setTimeout(() => console.log(g()), 0);",
    ));
    assert!(moved(&r, "w"), "w: {:?}", r["w"]);
}

#[test]
fn reflection_and_aliases_move_the_length() {
    let r = ranges(
        "const A = [1, 2, 3, 4];\n\
         const B = [1, 2, 3, 4];\n\
         const C = [1, 2, 3, 4];\n\
         const D = [1, 2, 3, 4];\n\
         const E = [1, 2];\n\
         function lens(): number {\n\
           let s = 0;\n\
           for (let a = 0; a < A.length; a++) s += a;\n\
           for (let b = 0; b < B.length; b++) s += b;\n\
           const alias: number[] = C;\n\
           for (let c = 0; c < C.length; c++) s += c;\n\
           for (let d = 0; d < D.length; d++) s += d;\n\
           const pick = s > 3 ? E : A;\n\
           for (let e = 0; e < pick.length; e++) s += e;\n\
           alias.splice(0, 0, 9, 9);\n\
           return s;\n\
         }\n\
         Reflect.set(A, \"length\", 50);\n\
         Object.assign(B, [0, 0, 0, 0, 0, 0, 0]);\n\
         const k: string = String(Date.now() % 2);\n\
         (D as any)[k + \"0\"] = 1;\n\
         console.log(lens());",
    );
    assert!(moved(&r, "a"), "Reflect.set length: {:?}", r["a"]);
    assert!(moved(&r, "b"), "Object.assign: {:?}", r["b"]);
    assert!(moved(&r, "c"), "splice through an alias: {:?}", r["c"]);
    assert!(moved(&r, "d"), "computed-key store: {:?}", r["d"]);
    assert!(
        moved(&r, "e"),
        "a holder of two arrays, one moved: {:?}",
        r["e"]
    );
}

#[test]
fn a_holder_of_two_fixed_arrays_joins_their_lengths() {
    let r = ranges(
        "const P = [1, 2];\n\
         const Q = [1, 2, 3, 4, 5, 6, 7, 8];\n\
         function f(x: number): number { const pick = x > 0 ? Q : P; let s = 0; for (let e = 0; e < pick.length; e++) s += pick[e]; return s; }\n\
         console.log(f(1), f(-1));",
    );
    let (lo, hi) = r["e"].expect("e is bounded by both lengths");
    assert!(lo <= 0 && hi >= 8, "e covers 0..=8: {:?}", r["e"]);
}

#[test]
fn a_guard_narrows_the_code_it_guards() {
    let r = ranges(
        "function f(x: number, k: number): number {\n\
           const i = x | 0;\n\
           let s = 0;\n\
           if (i >= 0 && i < 128) { const a = i; s += a; }\n\
           if (i < 0 || i > 63) { s += 1; } else { const b = i; s += b; }\n\
           if (i >= 100) return s;\n\
           const c = i;\n\
           let t = k | 0;\n\
           while (t >= 0 && t < 10) { const d = t; s += d; t += 3; }\n\
           const e = i > 5 ? i : 5;\n\
           const g = i < 0 && i > -4 ? i : 0;\n\
           return s + c + e + g;\n\
         }\n\
         console.log(f(3, 1), f(-7, 2), f(200, -1), f(70, 4));",
    );
    assert_eq!(r["a"], Some((0, 127)), "a: {:?}", r["a"]);
    assert_eq!(r["b"], Some((0, 63)), "b: {:?}", r["b"]);
    assert_eq!(r["c"].map(|(_, hi)| hi), Some(99), "c: {:?}", r["c"]);
    assert_eq!(r["d"], Some((0, 9)), "d: {:?}", r["d"]);
    assert!(covers(&r, "e", 5, 99), "e: {:?}", r["e"]);
    assert!(covers(&r, "g", -3, 0), "g: {:?}", r["g"]);
}

#[test]
fn a_guard_never_outlives_a_write_or_a_closure() {
    let r = ranges(
        "function f(x: number): number {\n\
           let i = x | 0;\n\
           let s = 0;\n\
           if (i < 10) { i = i + 1000; const a = i; s += a; }\n\
           let j = x | 0;\n\
           const bump = () => { j = 5000; };\n\
           if (j < 10) { bump(); const b = j; s += b; }\n\
           let m = x | 0;\n\
           if (m < 10) { for (let q = 0; q < 3; q++) { const c = m; s += c; m += 100; } }\n\
           return s;\n\
         }\n\
         console.log(f(3), f(-2));",
    );
    assert!(covers(&r, "a", 1003, 1003), "a: {:?}", r["a"]);
    assert!(covers(&r, "b", 5000, 5000), "b: {:?}", r["b"]);
    assert!(covers(&r, "c", 103, 203), "c: {:?}", r["c"]);
}

#[test]
fn a_predicate_call_narrows_its_local_arguments() {
    let r = ranges(
        "function onBoard(s: number): boolean { return s >= 0 && s < 128 && (s & 0x88) === 0; }\n\
         function sneaky(s: number): boolean { return (s = 5) > 3 && s < 10; }\n\
         function f(x: number): number {\n\
           const i = x | 0;\n\
           let t = 0;\n\
           if (onBoard(i)) { const a = i; t += a; }\n\
           if (sneaky(i)) { const c = i; t += c; }\n\
           if (!onBoard(i)) return t;\n\
           const b = i;\n\
           return t + b;\n\
         }\n\
         console.log(f(3), f(-7), f(500));",
    );
    assert_eq!(r["a"], Some((0, 127)), "a: {:?}", r["a"]);
    // What follows `if (!onBoard(i)) return` runs only where it holds.
    assert_eq!(r["b"], Some((0, 127)), "b: {:?}", r["b"]);
    // A predicate that writes its parameter implies nothing.
    assert!(covers(&r, "c", -7, 500), "c: {:?}", r["c"]);
}

#[test]
fn a_digit_tested_character_converts_to_its_value() {
    let r = ranges(
        "function parse(rank: string): number {\n\
           let file = 0;\n\
           let last = 0;\n\
           for (let i = 0; i < rank.length; i++) {\n\
             const c = rank.charAt(i);\n\
             if (c >= \"1\" && c <= \"8\") { const d = Number(c); file += d; continue; }\n\
             const w = Number(c);\n\
             if (file >= 8) throw new Error(\"bad\");\n\
             const sq = 16 + file;\n\
             last = sq + w * 0;\n\
             file++;\n\
           }\n\
           return last;\n\
         }\n\
         console.log(parse(\"3pppk2\"), parse(\"8\"));",
    );
    assert_eq!(r["d"], Some((1, 8)), "d: {:?}", r["d"]);
    // Outside the test `c` may be any character: `Number` may be NaN.
    assert_eq!(r["w"], None, "w: {:?}", r["w"]);
    // `file >= 8` throws: `sq` is bounded (widening may round its upper
    // bound up to the next threshold).
    let (lo, hi) = r["sq"].expect("sq is bounded");
    assert!(lo == 16 && (23..=143).contains(&hi), "sq: {:?}", r["sq"]);
}

#[test]
fn a_pop_moves_the_length() {
    let r = ranges(
        "const S: number[] = [1, 2, 3, 4, 5];\n\
         function f(): number { let s = 0; for (let p = 0; p < S.length; p++) { s += p; S.pop(); } return s; }\n\
         console.log(f());",
    );
    assert!(
        unbounded(&r, "p") || r["p"].is_some_and(|(_, hi)| hi > 4),
        "p: {:?}",
        r["p"]
    );
}

#[test]
fn a_conjunction_and_an_expression_bound_a_for_counter() {
    let r = ranges(
        "function passed(square: number, up: boolean): number {\n\
           const file = square & 7;\n\
           let hits = 0;\n\
           for (let rr = (square >> 4) + (up ? 1 : -1); rr >= 0 && rr < 8; rr += up ? 1 : -1) {\n\
             for (let ff = Math.max(0, file - 1); ff <= Math.min(7, file + 1); ff++) {\n\
               const idx = rr * 16 + ff;\n\
               hits += idx;\n\
             }\n\
           }\n\
           return hits;\n\
         }\n\
         console.log(passed(0x34, true), passed(0x61, false));",
    );
    assert!(
        r["idx"].is_some_and(|(lo, hi)| lo >= 0 && hi <= 127),
        "idx: {:?}",
        r["idx"]
    );
}

// Soundness controls for the Step rule of member `++` (gen_expr/properties:
// named.rs PropertyUpdate, elements.rs IndexUpdate): the interval is only
// what the field read holds from every writer. `q` (never written but by
// `++`) keeps one, so each program can fail.
#[test]
fn member_step_of_a_field_written_with_a_fraction_has_no_interval() {
    let r = ranges(
        "class O { p: number = 0; q: number = 0; }
const o = new O();
if (process.argv.length > 5) o.p = 0.5;
let r = o.p++;
let r2 = ++o.p;
let s = o.q++;
console.log(r, r2, s);",
    );
    assert_eq!(r.get("r"), Some(&None), "{r:?}");
    assert_eq!(r.get("r2"), Some(&None), "{r:?}");
    assert!(matches!(r.get("s"), Some(Some(_))), "{r:?}");
}

#[test]
fn index_step_under_an_unknown_key_of_a_string_field_has_no_interval() {
    let r = ranges(
        "class O { p: number = 0; s: any = 'abc'; }
const o: any = new O();
const k: any = process.argv[2];
let r = o[k]++;
const o2: any = new O();
let s = o2['p']++;
console.log(r, s);",
    );
    assert_eq!(r.get("r"), Some(&None), "{r:?}");
    assert!(matches!(r.get("s"), Some(Some(_))), "{r:?}");
}

#[test]
fn member_step_through_an_accessor_has_no_interval() {
    let r = ranges(
        "class O { _p: number = 0; q: number = 0; get p(): number { return this._p + 0.5; } set p(v: number) { this._p = v; } }
const o: any = new O();
let r = o.p++;
const o3: any = { p: 1, q: 1 };
Object.defineProperty(o3, 'p', { get() { return 0.5; }, set(v: any) {} });
let r3 = o3.p++;
const base: any = { get p() { return 0.5; } };
const o4: any = Object.create(base);
let r4 = o4.p++;
let s = o.q++;
console.log(r, r3, r4, s);",
    );
    assert_eq!(r.get("r"), Some(&None), "{r:?}");
    assert_eq!(r.get("r3"), Some(&None), "{r:?}");
    assert_eq!(r.get("r4"), Some(&None), "{r:?}");
    assert!(matches!(r.get("s"), Some(Some(_))), "{r:?}");
}

/// A product past 2^60 is no empty interval (`Iv::int`, the bounds of
/// doubles): the binding it is assigned to leaves the int32 range. `h` holds
/// 1406932606, 1.98e18 and 3.9e36; `s` holds 2147483647 and -2147483648.
#[test]
fn a_binding_assigned_a_product_past_2_60_is_unbounded() {
    let r = ranges(
        "let h = 1406932606; h *= h; h *= h;\n\
         let c = 1406932606; c = c * c + 1;\n\
         let n = -3037000500; n = n * 3037000500;\n\
         let s = 2147483647; s <<= 31;\n\
         const k0 = 46340; const k = k0 * k0;\n\
         let j = 46340; j *= j;\n\
         function sq(p: number): number { let q = p; q = q * q; return q; }\n\
         console.log(~h, ~c, ~n, s, k, j, sq(4294967296));",
    );
    for name in ["h", "c", "n", "q"] {
        assert!(unbounded(&r, name), "{name}: {:?}", r[name]);
    }
    assert!(covers(&r, "s", -2147483648, 2147483647), "{:?}", r["s"]);
    // The control: a product inside int32 keeps its exact interval.
    assert_eq!(r["k"], Some((2147395600, 2147395600)));
    // A `let` multiplied by itself is its own operand: the binding holds
    // 46340 and 2147395600, so the rule also covers 2147395600 squared and
    // the interval has no bound (the statement running once is not a fact
    // of a binding).
    assert!(unbounded(&r, "j"), "j: {:?}", r["j"]);
}

/// `name`'s interval lies inside `[lo, hi]` (bounded on both sides).
fn within(r: &HashMap<String, Option<(i64, i64)>>, name: &str, lo: i64, hi: i64) -> bool {
    matches!(r.get(name), Some(Some((a, b))) if lo <= *a && *b <= hi)
}

const U32_MAX: i64 = 4_294_967_295;

#[test]
fn a_length_read_lies_below_2_32() {
    // Rule R-LEN: an Array's, a String's and a typed array's `length`.
    let r = ranges(
        "function f(a: number[], s: string, u: Uint8Array): number {\n\
           const n = a.length;\n\
           const m = s.length;\n\
           const k = u.length;\n\
           a.push(1);\n\
           const n2 = a.length;\n\
           a.length = 0;\n\
           const n3 = a.length;\n\
           let t = 0;\n\
           for (let i = 0; i < a.length; i++) { t += i; a.pop(); }\n\
           return n + m + k + n2 + n3 + t;\n\
         }\n\
         const arr: number[] = [];\n\
         for (let i = 0; i < Date.now() % 7; i++) arr.push(i);\n\
         console.log(f(arr, String(Date.now()), new Uint8Array(Date.now() % 9)));",
    );
    for x in ["n", "m", "k", "n2", "n3"] {
        assert!(within(&r, x, 0, U32_MAX), "{x}: {:?}", r[x]);
    }
}

#[test]
fn a_length_that_is_no_builtin_length_has_no_bound() {
    // An object's own `length` holds what was stored; a typed array with a
    // defined own `length` (E5) reads it.
    let r = ranges(
        "function f(o: { length: number }, u: Uint8Array): number {\n\
           const p = o.length;\n\
           const q = u.length;\n\
           return p + q;\n\
         }\n\
         const big = new Uint8Array(4);\n\
         Object.defineProperty(big, \"length\", { value: 2 ** 40 });\n\
         console.log(f({ length: 2 ** 40 }, big), f([1, 2], new Uint8Array(3)));",
    );
    assert!(covers(&r, "p", 2, 1 << 40), "p: {:?}", r["p"]);
    assert!(covers(&r, "q", 3, 1 << 40), "q: {:?}", r["q"]);
}

#[test]
fn an_offset_comparison_clips_the_local() {
    // Rule R-OFFSET-CLIP: `x + e OP y` is `x OP y - e` while `x + e` is
    // exact.
    let r = ranges(
        "function f(x: number, y: number): number {\n\
           let s = 0;\n\
           const L = x >>> 0;\n\
           const M = y & 255;\n\
           const K = y & 15;\n\
           if (L + 4 <= M) { const a = L; s += a; }\n\
           if (L - 3 < M) { const b = L; s += b; }\n\
           if (M >= L + 10) { const c = L; s += c; }\n\
           if (L + K <= M) { const d = L; s += d; }\n\
           if (L + 4 > M) { s += 1; } else { const e = L; s += e; }\n\
           if (4 + L !== 300) { s += 1; }\n\
           return s;\n\
         }\n\
         console.log(f(3, 200), f(250, 255), f(4294967295, 7));",
    );
    assert!(within(&r, "a", 0, 251), "a: {:?}", r["a"]);
    assert!(within(&r, "b", 0, 257), "b: {:?}", r["b"]);
    assert!(within(&r, "c", 0, 245), "c: {:?}", r["c"]);
    assert!(within(&r, "d", 0, 255), "d: {:?}", r["d"]);
    assert!(within(&r, "e", 0, 251), "e: {:?}", r["e"]);
    assert!(covers(&r, "a", 3, 3) && covers(&r, "b", 3, 250), "{r:?}");
}

#[test]
fn an_offset_comparison_past_2_53_does_not_clip() {
    // `G + e` rounds past 2^53: `G + 2097153 <= 2^53` holds for
    // G = 2^53 - 2^21, which `G <= 2^53 - 2097153` would exclude.
    let r = ranges(
        "function f(x: number): number {\n\
           const G = (x >>> 0) * 2097152;\n\
           const Y = 9007199254740992;\n\
           let s = 0;\n\
           if (G + 2097153 <= Y) { const d = G; s += d; }\n\
           return s;\n\
         }\n\
         console.log(f(4294967295), f(1));",
    );
    assert!(covers(&r, "d", 0, 9_007_199_252_643_840), "d: {:?}", r["d"]);
}

/// R-TRIP-BOUND: a counter reset to a literal and stepped only inside a
/// constant-trip nest is capped by the steps the nest can run; refusals
/// (no reset beside the nest, a closure step, a retry around the nest, a
/// reset in a branch) stay unbounded or cover what they reach.
#[test]
fn a_counter_stepped_in_a_constant_trip_nest_is_capped() {
    let r = ranges(
        "function copy(src: Uint8Array, out: Uint8Array, n: number): number {\n\
           let last = 0;\n\
           for (let b = 0; b < n; b++) {\n\
             let offset = 0;\n\
             for (let j = 0; j < 8; j++) for (let i = 0; i < 8; i++) out[j * 8 + i] = src[offset++];\n\
             last = offset;\n\
           }\n\
           return last;\n\
         }\n\
         function two(src: Uint8Array): number { let o2 = 0, s = 0; for (let i = 0; i < 32; i++) { s += src[o2]; o2 += 2; } return s + o2; }\n\
         function noReset(src: Uint8Array, n: number): number {\n\
           let o3 = 0, s = 0;\n\
           for (let b = 0; b < n; b++) for (let i = 0; i < 8; i++) s += src[o3++] ?? 1;\n\
           return o3 + s;\n\
         }\n\
         function closureStep(): number {\n\
           let o4 = 0; const bump = () => { o4 += 100; };\n\
           for (let j = 0; j < 8; j++) { for (let i = 0; i < 8; i++) o4++; bump(); }\n\
           return o4;\n\
         }\n\
         function retry(): number {\n\
           let o5 = 0, tries = 0;\n\
           while (tries < 3) { try { for (let i = 0; i < 64; i++) { o5++; if (i === 50 && tries < 2) throw 0; } break; } catch (e) { tries++; } }\n\
           return o5;\n\
         }\n\
         function inBranch(c: boolean): number {\n\
           let o6 = 0;\n\
           for (let t = 0; t < 3; t++) { if (c && t === 0) o6 = 0; for (let i = 0; i < 40; i++) o6++; }\n\
           return o6;\n\
         }\n\
         const u = new Uint8Array(64);\n\
         console.log(copy(u, new Uint8Array(64), 3), two(u), noReset(u, 3), closureStep(), retry(), inBranch(true));",
    );
    // The local's node joins the reset and the capped writes ([0,64]) and
    // widens to the next rung, 127: still an int32 slot.
    assert!(
        within(&r, "offset", 0, 127) && covers(&r, "offset", 0, 64),
        "{:?}",
        r["offset"]
    );
    assert!(
        within(&r, "o2", 0, 127) && covers(&r, "o2", 0, 64),
        "{:?}",
        r["o2"]
    );
    assert!(
        covers(&r, "o3", 0, 24) && unbounded(&r, "o3"),
        "o3: {:?}",
        r["o3"]
    );
    assert!(
        covers(&r, "o4", 0, 864) && unbounded(&r, "o4"),
        "o4: {:?}",
        r["o4"]
    );
    assert!(
        covers(&r, "o5", 0, 166) && unbounded(&r, "o5"),
        "o5: {:?}",
        r["o5"]
    );
    assert!(covers(&r, "o6", 0, 120), "o6: {:?}", r["o6"]);
}

/// R-TRIP-BOUND's read-point clip: `o++` reads the old value, at most the
/// cap less the step: an 8x16 nest caps `o` at 128, so `kp` holds at most
/// 127 (its rung), while the prefix `++o2` reaches 128 (rung 255).
#[test]
fn a_postfix_step_in_a_capped_nest_reads_below_the_cap() {
    let r = ranges(
        "function post(u: Uint8Array): number { let s = 0; let o = 0; for (let a = 0; a < 8; a++) for (let b = 0; b < 16; b++) { const kp = o++; s += u[kp] ?? 1; } return s; }\n\
         function pre(u: Uint8Array): number { let s = 0; let o2 = 0; for (let c = 0; c < 8; c++) for (let d = 0; d < 16; d++) { const kq = ++o2; s += u[kq] ?? 1; } return s; }\n\
         const u = new Uint8Array(128);\n\
         console.log(post(u), pre(u));",
    );
    assert!(
        within(&r, "kp", 0, 127) && covers(&r, "kp", 0, 127),
        "kp: {:?}",
        r["kp"]
    );
    assert!(
        covers(&r, "kq", 1, 128) && within(&r, "kq", 0, 255),
        "kq: {:?}",
        r["kq"]
    );
}

#[test]
fn a_position_plus_a_step_stops_at_a_wide_rung() {
    // Rule R-WIDE-RUNGS, the match finder's shape: `pos` below a uint32
    // length plus a step in `[0, 2^31 - 1]` passes u32::MAX. The widening
    // stops at 2^33 - 1 (before, 2^53, and the callee's counter BIG), so
    // every position is an interval of exact integers.
    let r = ranges(
        "function walk(data: Uint8Array, fromPos: number, toPos: number): number {\n\
           let pos = fromPos;\n\
           let sum = 0;\n\
           while (pos < toPos) { sum += data[pos & 7]; pos++; }\n\
           const knownLength = toPos - pos;\n\
           return sum + knownLength;\n\
         }\n\
         function collect(data: Uint8Array, start: number, end: number): number {\n\
           let pos = start;\n\
           let acc = 0;\n\
           while (pos < end) {\n\
             const best = (acc ^ pos) >>> 1;\n\
             const next = best > 2 ? pos + best : pos + 1;\n\
             acc = (acc + walk(data, pos + 1, next)) | 0;\n\
             pos = next;\n\
           }\n\
           return acc;\n\
         }\n\
         const data = new Uint8Array(8 + (Date.now() % 9));\n\
         console.log(collect(data, data.length >>> 1, data.length));",
    );
    const RUNG: i64 = (1 << 33) - 1;
    // `next` and `collect`'s `pos`: [0, 2^33 - 1]; `walk`'s `toPos` is a
    // parameter (its interval is its arguments'), its `pos` one rung up at
    // most; every one covers the run's values.
    assert!(within(&r, "next", 0, RUNG), "next: {:?}", r["next"]);
    assert!(covers(&r, "next", 5, 8), "next: {:?}", r["next"]);
    assert!(
        within(&r, "knownLength", -RUNG, RUNG),
        "knownLength: {:?}",
        r["knownLength"]
    );
    for x in ["pos", "knownLength"] {
        assert!(!unbounded(&r, x), "{x}: {:?}", r[x]);
    }
}

/// The loops of R-END-RELAY's tests over an Array of unknown length (`mk`:
/// its `length` is `[0, 2^32 - 1]`, rule R-LEN).
const END_RELAY_SRC: &str = "\
function mk(n: number): number[] { const a = new Array(n); for (let q = 0; q < n; q += 1) a[q] = q; return a; }\n\
function inc(a: number[]): number { let s = 0; for (let ix = 0; ix < a.length; ix++) s += a[ix]; return s; }\n\
function add(a: number[]): number { let s = 0; for (let iy = 0; iy < a.length; iy += 1) s += a[iy]; return s; }\n\
function typed(u: Uint8Array): number { let s = 0; for (let it = 0; it < u.length; it++) s += u[it]; return s; }\n\
function grow(a: number[]): number { let s = 0; for (let ip = 0; ip < a.length; ip++) { if (ip < 5) a.push(ip); else if (ip === 8) a.pop(); s += 1; } return s; }\n\
function int32(n: number): number { let s = 0; for (let ib = 0; ib < n; ib++) s = (s + ib) | 0; return s; }\n\
function skip(a: number[]): number { let s = 0; for (let iw = 0; iw < a.length; iw++) { for (let j = 0; j < 2; j++) iw++; s += 1; } return s; }\n\
function upto(a: number[]): number { let s = 0; let il = 0; for (il = 0; il <= a.length; il++) s += 1; return s + il; }\n\
function back(a: number[]): number { let s = 0; for (let ir = 0; ir < a.length; ir++) { if (a[ir] === 7 && s < 9) ir = 0; s += 1; } return s; }\n\
const k = 9 + (Date.now() % 3);\n\
console.log(inc(mk(k)), add(mk(k)), typed(new Uint8Array(k)), grow(mk(k)), int32(Date.now() | 0), skip(mk(k)), upto(mk(k)), back(mk(k)));";

#[test]
fn a_counter_below_a_length_stops_at_the_uint32_maximum() {
    // Rule R-END-RELAY: `i < a.length` leaves `[0, 2^32 - 2]`, the update
    // `[0, 2^32 - 1]`. Each counter reaches its length (9..11) at the exit.
    let r = ranges(END_RELAY_SRC);
    for x in ["ix", "iy", "it", "ip"] {
        assert!(within(&r, x, 0, U32_MAX), "{x}: {:?}", r[x]);
        assert!(covers(&r, x, 0, 16), "{x}: {:?}", r[x]);
    }
    // Below an int32 bound the counter is an int32.
    assert!(within(&r, "ib", 0, i32::MAX as i64), "ib: {:?}", r["ib"]);
    // Off: the end node widens to the rung at its bound and the update
    // steps past it.
    let off = ranges_with(
        END_RELAY_SRC,
        &crate::FactsConfig {
            no_end_relay: true,
            ..Default::default()
        },
    );
    for x in ["ix", "iy", "it", "ip", "ib"] {
        let (lo, hi) = r[x].unwrap();
        assert!(covers(&off, x, lo, hi), "{x}: {:?}", off[x]);
    }
    assert!(!within(&off, "ix", 0, U32_MAX), "ix: {:?}", off["ix"]);
    assert!(
        !within(&off, "ib", 0, i32::MAX as i64),
        "ib: {:?}",
        off["ib"]
    );
}

#[test]
fn a_write_in_the_body_ends_the_end_relay() {
    // `iw++` in a loop of the body (its reads and the update see the end
    // node): from index 2^32 - 2 the body gives 2^32 and the update
    // 2^32 + 1. `il <= a.length` leaves at 2^32. `ir = 0` joins the end;
    // the counter still leaves at the length.
    let r = ranges(END_RELAY_SRC);
    assert!(covers(&r, "iw", 0, U32_MAX + 2), "iw: {:?}", r["iw"]);
    assert!(covers(&r, "il", 0, U32_MAX + 1), "il: {:?}", r["il"]);
    assert!(covers(&r, "ir", 0, U32_MAX), "ir: {:?}", r["ir"]);
    // The negative control keeps the body write out of the end: the update
    // steps from the clipped start alone and misses 2^32 + 1.
    let bad = ranges_with(
        END_RELAY_SRC,
        &crate::FactsConfig {
            sabotage: Some("endrelay".to_string()),
            ..Default::default()
        },
    );
    assert!(!covers(&bad, "iw", 0, U32_MAX + 2), "iw: {:?}", bad["iw"]);
}

/// `name` has an interval that reaches `range::BIG`: an integer of any
/// magnitude (what R-KEY-INTEGRAL consumes).
fn integral(r: &HashMap<String, Option<(i64, i64)>>, name: &str) -> bool {
    use crate::model::range::BIG;
    match r.get(name) {
        Some(Some((lo, hi))) => *lo <= -BIG || *hi >= BIG,
        Some(None) => false,
        None => panic!("no binding {name} in {r:?}"),
    }
}

/// R-KEY-INTEGRAL rests on this: an interval with a `BIG` bound still says
/// integer and finite. A binding that can reach an infinity (a doubling
/// product or sum), a fraction or NaN has no interval at all.
#[test]
fn a_big_bound_is_finite_and_integral() {
    let r = ranges(
        "function c(): boolean { return Math.random() < 2; }\n\
         class Cur { len = 0; }\n\
         function f(cur: Cur, t: number): number {\n\
           let cursor = cur.len; for (let i = 0; i < t; i++) cursor++; cur.len = cursor;\n\
           let pm = 1; while (c()) pm *= 2;\n\
           let pa = 1; while (c()) pa += pa;\n\
           let pf = 1; for (let i = 0; i < 2000; i++) pf += pf;\n\
           let ps = 1; for (let i = 0; i < 2000; i++) ps = ps * ps + 1;\n\
           let pc = cur.len; pc = pc + pc;\n\
           let pd = cur.len; pd = pd * 3;\n\
           let pe = cur.len; pe = pe - (0 - pe);\n\
           let half = cur.len; half = half / 2;\n\
           let frac = cur.len; if (c()) frac = 1.5;\n\
           let nan = cur.len; if (c()) nan = NaN;\n\
           let inf = cur.len; if (c()) inf = Infinity;\n\
           let ninf = cur.len; if (c()) ninf = -Infinity;\n\
           let big = cur.len; if (c()) big = 1e300;\n\
           console.log(pm, pa, pf, ps, pc, pd, pe, half, frac, nan, inf, ninf, big);\n\
           return cursor;\n\
         }\n\
         console.log(f(new Cur(), 3), f(new Cur(), 4));",
    );
    assert!(integral(&r, "cursor"), "cursor: {:?}", r["cursor"]);
    for name in [
        "pm", "pa", "pf", "ps", "pc", "pd", "pe", "half", "frac", "nan", "inf", "ninf", "big",
    ] {
        assert_eq!(r[name], None, "{name} can leave the finite integers");
    }
}

/// A `-0` some use can observe never has an interval, also beside a `BIG`
/// bound. (An unobserved one may keep it, `zero_sign`: an index key reads
/// `-0` as index 0.)
#[test]
fn an_observed_negative_zero_has_no_interval() {
    let r = ranges(
        "function c(): boolean { return Math.random() < 2; }\n\
         class Cur { len = 0; }\n\
         function f(cur: Cur, t: number): void {\n\
           const neg = c() ? -3 : -5;\n\
           let za = cur.len; if (c()) za = neg * 0;\n\
           let zb = cur.len; if (c()) zb = Math.round(-0.4);\n\
           let zc = cur.len; if (c()) zc = -0;\n\
           let zd = cur.len; if (c()) zd = 0 * -1;\n\
           let ze = cur.len; if (c()) ze = -(t & 0);\n\
           const zf = neg * 0; const zg = Math.round(-0.4); const zh = -0; const zi = 0 * -1;\n\
           console.log(za, zb, zc, zd, ze, zf, zg, zh, zi, Object.is(za, -0), 1 / zf);\n\
         }\n\
         f(new Cur(), 3); f(new Cur(), 4);",
    );
    for name in ["za", "zb", "zc", "zd", "ze", "zf", "zg", "zh", "zi"] {
        assert_eq!(r[name], None, "{name} can be an observed -0");
    }
}

/// The programs of rule R-DIFF-CLIP's tests: `f` the direct form, `g` the
/// difference named by a `let` before the guard.
const DIFF_DIRECT: &str = "function f(n: number, p: number): number {\n\
       const N = n & 65535;\n\
       const P = (p >>> 0) * 4;\n\
       const Q = p | 0;\n\
       let s = 0;\n\
       if (N - P >= 4) { const a = P; s += a; }\n\
       if (N - P < 4) { s += 1; } else { const b = P; s += b; }\n\
       if (4 <= N - P) { const c = P; s += c; }\n\
       if (100 - Q > 10) { const d = Q; s += d; }\n\
       if (N - Q < 4) { const e = Q; s += e; }\n\
       if (N - P !== 4) { const h = P; s += h; }\n\
       return s;\n\
     }\n\
     console.log(f(70000, 3), f(9, 1), f(5, 4294967295), f(8, -7));";

const DIFF_NAMED: &str = "function g(n: number, p: number): number {\n\
       const N = n & 65535;\n\
       const P = (p >>> 0) * 4;\n\
       const r = N - P;\n\
       const w = P;\n\
       if (N > 60000) return 1;\n\
       if (r < 4) return 0;\n\
       const a = P;\n\
       const b = w;\n\
       return a + b;\n\
     }\n\
     console.log(g(70000, 3), g(9, 1), g(5, 4294967295), g(50000, 12000));";

#[test]
fn a_difference_test_clips_the_subtrahend() {
    // Rule R-DIFF-CLIP: `d - x OP y` is `x OP' d - y`; `x` may be past
    // 2^32 (it is `BIG`-free here, [0, 2^34 - 4]).
    let r = ranges(DIFF_DIRECT);
    for name in ["a", "b", "c"] {
        assert!(within(&r, name, 0, 65531), "{name}: {:?}", r[name]);
    }
    assert_eq!(r["d"].map(|(_, hi)| hi), Some(89), "d: {:?}", r["d"]);
    assert_eq!(r["e"].map(|(lo, _)| lo), Some(-3), "e: {:?}", r["e"]);
    // `!==` is no ordered comparison: no clip.
    assert!(covers(&r, "h", 0, 17_179_869_180), "h: {:?}", r["h"]);
    let r = ranges(DIFF_NAMED);
    // `N <= 60000` behind the first guard, and `N` is a scope local.
    assert!(within(&r, "a", 0, 59996), "a: {:?}", r["a"]);
    assert!(covers(&r, "a", 4, 48000), "a: {:?}", r["a"]);
    assert!(covers(&r, "b", 0, 17_179_869_180), "b: {:?}", r["b"]);
}

#[test]
fn a_difference_alias_ends_at_a_write() {
    // Condition 3 (the run): a write of `x`, of `v`, a second declarator
    // of either. Condition 1: a closure that writes `v`. Condition 2: a
    // closure that writes `d`, with `d` narrowed after it (the control of
    // `Bound::Diff::whole_d`: `q` must cover what the old `D` allowed).
    let src = "function f(n: number, p: number): number {\n\
           const N = n & 65535;\n\
           let P = (p >>> 0) * 4;\n\
           const r = N - P;\n\
           P += 10;\n\
           if (r < 4) return 0;\n\
           const i = P;\n\
           return i;\n\
         }\n\
         function g(n: number, p: number): number {\n\
           const N = n & 65535;\n\
           const P = (p >>> 0) * 4;\n\
           let r = N - P;\n\
           r = 100;\n\
           if (r < 4) return 0;\n\
           const j = P;\n\
           return j;\n\
         }\n\
         function h(n: number, p: number): number {\n\
           const N = n & 65535;\n\
           const P = (p >>> 0) * 4;\n\
           const set = () => { r = 100; return false; };\n\
           let r = N - P;\n\
           if (set()) return 0;\n\
           if (r < 4) return 0;\n\
           const k = P;\n\
           return k;\n\
         }\n\
         function m(n: number, p: number): number {\n\
           let D = n & 65535;\n\
           const P = (p >>> 0) * 4;\n\
           const bump = () => { D = 3; return false; };\n\
           const r = D - P;\n\
           if (bump()) return 0;\n\
           if (D > 5) return 0;\n\
           if (r < 4) return 0;\n\
           const q = P;\n\
           return q;\n\
         }\n\
         function v(n: number, p: number): number {\n\
           const N = n & 65535;\n\
           var P = (p >>> 0) * 4;\n\
           var W = (p >>> 0) * 8;\n\
           var r = N - P;\n\
           var P = W;\n\
           if (r < 4) return 0;\n\
           const t = P;\n\
           return t;\n\
         }\n\
         console.log(f(70000, 3), f(9, 4294967295), g(70000, 3), g(9, 4294967295), h(70000, 3),\n\
           h(9, 4294967295), m(70000, 12000), m(9, 4294967295), v(70000, 3), v(9, 4294967295));";
    let r = ranges(src);
    assert!(covers(&r, "i", 10, 65541), "i: {:?}", r["i"]);
    assert!(covers(&r, "j", 0, 17_179_869_180), "j: {:?}", r["j"]);
    assert!(covers(&r, "k", 0, 17_179_869_180), "k: {:?}", r["k"]);
    assert!(covers(&r, "q", 0, 65531), "q: {:?}", r["q"]);
    assert!(covers(&r, "t", 0, 34_359_738_360), "t: {:?}", r["t"]);
    // Each negative control states the fact its condition refuses.
    let sab = |kind: &str| {
        ranges_with(
            src,
            &crate::FactsConfig {
                sabotage: Some(kind.into()),
                ..Default::default()
            },
        )
    };
    let r = sab("diffclip-run");
    // (`i` reads another def-use web of `P` than the let did: the write
    // between is its own version, with or without the run condition.)
    assert!(covers(&r, "i", 10, 65541), "sabotage run: i {:?}", r["i"]);
    assert!(
        !covers(&r, "j", 0, 17_179_869_180),
        "sabotage run: j {:?}",
        r["j"]
    );
    let r = sab("diffclip-v");
    assert!(
        !covers(&r, "k", 0, 17_179_869_180),
        "sabotage v: k {:?}",
        r["k"]
    );
}

#[test]
fn a_difference_test_is_gated_and_mirrored() {
    // `2097153 - X` rounds to 2^53 for X = 2^21 - 2^53 (the exact
    // difference is 2^53 + 1): `<= 2^53` holds there, which
    // `X >= 2097153 - 2^53` would exclude. With `y` = 2^53 - 1 the test
    // fails there and the clip is exact. A host that may hold a fraction
    // is never clipped.
    let src = "function f(p: number): number {\n\
           const X = 0 - (p >>> 0) * 2097152;\n\
           const Y = 9007199254740992;\n\
           const Z = 9007199254740991;\n\
           const Q = p | 0;\n\
           let s = 0;\n\
           if (2097153 - X <= Y) { const u = X; s += u; }\n\
           if (2097153 - X <= Z) { const w = X; s += w; }\n\
           if (100 - Q > 10) { const d = Q; s += d; }\n\
           return s;\n\
         }\n\
         function t(x: any, n: number): number {\n\
           const N = n & 255;\n\
           if (N - x < 4) return 0;\n\
           const z = x;\n\
           return z;\n\
         }\n\
         console.log(f(4294967295), f(1), f(5), t(3.5, 200), t(7, 200));";
    let r = ranges(src);
    assert!(
        covers(&r, "u", -9_007_199_252_643_840, 0),
        "u: {:?}",
        r["u"]
    );
    assert_eq!(r["w"], Some((-9_007_199_252_643_838, 0)), "w: {:?}", r["w"]);
    assert!(covers(&r, "d", 5, 5), "d: {:?}", r["d"]);
    assert_eq!(r["z"], None, "z: {:?}", r["z"]);
    let sab = |kind: &str| {
        ranges_with(
            src,
            &crate::FactsConfig {
                sabotage: Some(kind.into()),
                ..Default::default()
            },
        )
    };
    let r = sab("diffclip-gate");
    assert!(
        !covers(&r, "u", -9_007_199_252_643_840, 0),
        "sabotage gate: u {:?}",
        r["u"]
    );
    let r = sab("diffclip-mirror");
    assert!(!covers(&r, "d", 5, 5), "sabotage mirror: d {:?}", r["d"]);
}

#[test]
fn a_guarded_parameter_binding_takes_the_clipped_range() {
    // Rules R-GUARD-BIND and R-DIFF-CLIP together: the parameter keeps
    // every value a caller passes (past 2^53 here), the binding behind the
    // guard holds `[0, n - 4]`, through the named difference and directly.
    let src = "const view = new DataView(new ArrayBuffer(64));\n\
         function fm(n: number, pos: number): number {\n\
           const remaining = n - pos;\n\
           if (remaining < 4) return 0;\n\
           return view.getUint32(pos) + pos;\n\
         }\n\
         function fd(n: number, at: number): number {\n\
           if (n - at < 4) return 0;\n\
           return view.getUint32(at) + at;\n\
         }\n\
         let t = 0;\n\
         for (let i = 0; i < 200; i++) t += fm(64, i * 1125899906842624) + fd(64, i * 1125899906842624);\n\
         console.log(t);";
    let r = ranges_prepared(
        src,
        &Default::default(),
        perry_transform::post_inline_cleanups,
    );
    assert!(unbounded(&r, "pos") && unbounded(&r, "at"), "{r:?}");
    for of in ["pos", "at"] {
        let prefix = format!("__perry_guard_{of}_");
        let bound: Vec<_> = r.iter().filter(|(k, _)| k.starts_with(&prefix)).collect();
        assert_eq!(bound.len(), 1, "one binding of {of}: {r:?}");
        assert_eq!(*bound[0].1, Some((0, 60)), "{of}: {bound:?}");
    }
}

/// The programs of `a_bound_is_read_in_its_own_web`: `D` is narrowed by a
/// guard, then written again (inside a call's argument, where the write is no
/// version of its own, `narrow_assigned`); the later test reads the new value.
const BOUND_WEBS: &str = "function use(n: number): number { return n & 1; }\n\
     function pl(c: number, p: number): number {\n\
       const P = p & 65535;\n\
       let D = c & 255;\n\
       if (D > 20) return 1;\n\
       const s = use(D);\n\
       use(D = 1000);\n\
       if (P >= D) return 0;\n\
       const a = P;\n\
       return a + s;\n\
     }\n\
     function lp(c: number): number {\n\
       let D = c & 255;\n\
       if (D > 20) return 1;\n\
       let s = use(D);\n\
       use(D = 1000);\n\
       for (let i = 0; i < D; i++) { const g = i; s += g; }\n\
       return s;\n\
     }\n\
     function ln(q: string, p: number): number {\n\
       const P = p & 65535;\n\
       let S = q;\n\
       if (S.length > 3) return 1;\n\
       const s = use(S.length);\n\
       use((S = 'abcdefghijklmnopqrstuvwxyz').length);\n\
       if (P >= S.length) return 0;\n\
       const h = P;\n\
       return h + s;\n\
     }\n\
     function da(c: number, p: number): number {\n\
       let D = c & 255;\n\
       if (D > 20) return 1;\n\
       const s = use(D);\n\
       use(D = 1000);\n\
       if (p > 3) { D = 5; }\n\
       const j = D;\n\
       return j + s;\n\
     }\n\
     let t = 0;\n\
     for (let i = 0; i < 70000; i++) t += pl(i, i) + lp(i) + ln(String(i), i) + da(i, i);\n\
     console.log(t);";

/// The names of `want` whose proven interval misses a value they take.
fn uncovered(
    r: &HashMap<String, Option<(i64, i64)>>,
    want: &[(&'static str, i64, i64)],
) -> Vec<&'static str> {
    want.iter()
        .filter(|&&(n, lo, hi)| !covers(r, n, lo, hi))
        .map(|&(n, ..)| n)
        .collect()
}

/// [`ranges`] under the negative control of `Gen::web_read`: a read takes
/// the innermost narrowing of any web.
fn ranges_any_web(src: &str) -> HashMap<String, Option<(i64, i64)>> {
    ranges_with(
        src,
        &crate::FactsConfig {
            sabotage: Some("boundweb".into()),
            ..Default::default()
        },
    )
}

#[test]
fn a_bound_is_read_in_its_own_web() {
    // Rule WEB: a guard of an earlier value of a split local says nothing of
    // the value a later write stored. The bound a test reads (of a plain
    // comparison, a loop, a length) and the value the other arm of an `if`
    // keeps (rule DA-G) are of the web of that read.
    let want = [("a", 0, 999), ("g", 0, 999), ("h", 0, 25), ("j", 5, 1000)];
    let r = ranges(BOUND_WEBS);
    assert_eq!(uncovered(&r, &want), Vec::<&str>::new(), "{r:?}");
    let r = ranges_any_web(BOUND_WEBS);
    assert_eq!(uncovered(&r, &want), ["a", "g", "j"], "{r:?}");
}

/// Reads that see the local's node, not a web's, and a test that reads two
/// values of one local. `D` of `pw` has a default, so the web of its entry
/// value (and of the write in the test, which reaches the loop's first read)
/// has no node.
const NO_ONE_WEB: &str = "function use(n: number): number { return n & 1; }\n\
     function obj(o: any): number { return o.zz === 1 ? 1 : 0; }\n\
     function tw(c: number): number {\n\
       let D = c & 255;\n\
       if (D > 20) return 1;\n\
       const s = use(D);\n\
       if (use(D) + use(D = 1000) >= 0 && D > 5) { const a = D; return a + s; }\n\
       return s;\n\
     }\n\
     function pw(c: number, D: number = 700): number {\n\
       let s = 0;\n\
       for (let r = 0; r < 3; r++) {\n\
         s += use(D);\n\
         D = c & 255;\n\
         if (D > 20) return s;\n\
         s += use(D);\n\
         if (use(D) + use(D = 1000) >= 0 && D > 5) { const b = D; s += b; }\n\
       }\n\
       return s;\n\
     }\n\
     function nw(c: number): number {\n\
       let D = c & 255;\n\
       if (use(D) + use(D = c & 127) >= 0 && D > 5) {\n\
         const s = use(D);\n\
         use(D = 3000);\n\
         const g = D;\n\
         return g + s;\n\
       }\n\
       return 0;\n\
     }\n\
     function ky(q: any): number {\n\
       const T: any = { a: 1, b: 500 };\n\
       let o: any = { a: 7 };\n\
       if (o === q) return 0;\n\
       let s = obj(o);\n\
       obj(o = { b: 8 });\n\
       for (const k of Object.keys(o)) { const h = T[k]; s += h; }\n\
       return s;\n\
     }\n\
     let t = 0;\n\
     for (let i = 0; i < 300; i++) t += tw(i) + pw(i) + nw(i) + ky(null);\n\
     console.log(t);";

#[test]
fn a_read_of_no_one_web_takes_no_other_webs_guard() {
    let want = [
        ("a", 1000, 1000),
        ("b", 1000, 1000),
        ("g", 3000, 3000),
        ("h", 500, 500),
    ];
    let r = ranges(NO_ONE_WEB);
    assert_eq!(uncovered(&r, &want), Vec::<&str>::new(), "{r:?}");
    // The keys walk reads `o` in the web of `Object.keys(o)`: one key.
    assert_eq!(r["h"], Some((500, 500)), "{r:?}");
    // `a`, `b` and `g` hold under the control too: a write of no one web
    // reaches every narrowing, and one of any web a narrowing of none.
    let r = ranges_any_web(NO_ONE_WEB);
    assert_eq!(uncovered(&r, &want), ["h"], "{r:?}");
}

/// The programs of `a_minuend_is_read_in_its_own_web`: the minuend is a split
/// local, narrowed or not before it is written again.
const MINUEND_WEBS: &str = "function use(n: number): number { return n & 1; }\n\
     function dd(c: number, p: number): number {\n\
       const P = p & 65535;\n\
       let D = c & 255;\n\
       if (D > 20) return 1;\n\
       const s = use(D);\n\
       use(D = 1000);\n\
       if (D - P < 4) return 0;\n\
       const b = P;\n\
       return b + s;\n\
     }\n\
     function dn(c: number, p: number): number {\n\
       const P = p & 65535;\n\
       let D = c & 255;\n\
       if (D > 20) return 1;\n\
       const s = use(D);\n\
       use(D = 1000);\n\
       const r = D - P;\n\
       if (r < 4) return 0;\n\
       const e = P;\n\
       return e + s;\n\
     }\n\
     function up(p: number): number {\n\
       const P = p & 65535;\n\
       var D = 10;\n\
       const s = use(D);\n\
       use(D = 1000);\n\
       const r = D - P;\n\
       if (r < 4) return 0;\n\
       const k = P;\n\
       return k + s;\n\
     }\n\
     function dw(p: number): number {\n\
       const P = p & 65535;\n\
       var D = 1000;\n\
       const s = use(D);\n\
       use(D = 10);\n\
       const r = D - P;\n\
       if (r < 4) return 0;\n\
       const l = P;\n\
       return l + s;\n\
     }\n\
     let t = 0;\n\
     for (let i = 0; i < 70000; i++) t += dd(i, i) + dn(i, i) + up(i) + dw(i);\n\
     console.log(t);";

#[test]
fn a_minuend_is_read_in_its_own_web() {
    // Rule R-DIFF-CLIP: `d` is read in the web of its read in the `let` (the
    // named form) or in the test (the direct one), never off a guard of a
    // value it held before.
    let want = [("b", 0, 996), ("e", 0, 996), ("k", 0, 996), ("l", 0, 6)];
    let r = ranges(MINUEND_WEBS);
    assert_eq!(uncovered(&r, &want), Vec::<&str>::new(), "{r:?}");
    // The clip is of the later value alone, not of the join of both (which
    // reaches 1000).
    assert!(within(&r, "l", 0, 6), "l: {:?}", r["l"]);
    let r = ranges_any_web(MINUEND_WEBS);
    assert_eq!(uncovered(&r, &want), ["e", "k"], "{r:?}");
}
