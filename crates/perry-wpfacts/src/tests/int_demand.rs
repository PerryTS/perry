//! Int demand and the representation a binding gets (`demand`,
//! `bindings::Rep`, `internals/representation.md` §3).

use std::collections::HashMap;

use crate::bindings::Rep;

/// `name -> rep` for every `let`/parameter of `t.ts`.
fn reps(src: &str) -> HashMap<String, Rep> {
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let pf = crate::compute(&[("t.ts".to_string(), &hir)], &Default::default());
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
            out.entry(name.clone()).or_insert(b.rep);
        }
    }
    out
}

#[test]
fn an_index_or_bitwise_operand_is_i32_and_double_only_arithmetic_is_f64() {
    let r = reps(
        "const a: number[] = [1, 2, 3, 4];\n\
         let acc = 0.5;\n\
         for (let i = 0; i < 4; i++) { const k = i + 1; acc = acc * 1.5 + a[k & 3]; }\n\
         for (let j = 0; j < 4; j++) { acc = acc + j * 0.25; }\n\
         console.log(acc);",
    );
    assert_eq!(r["i"], Rep::I32, "{r:?}");
    assert_eq!(r["k"], Rep::I32, "{r:?}");
    // `j` feeds only double arithmetic: an i32 slot would only convert.
    assert_eq!(r["j"], Rep::F64, "{r:?}");
    assert_eq!(r["acc"], Rep::F64, "{r:?}");
}

#[test]
fn demand_crosses_a_call_into_the_argument() {
    let r = reps(
        "function on(n: number): boolean { return (n & 0x88) === 0; }\n\
         let hits = 0;\n\
         for (let s = 0; s < 128; s++) { const t = s + 17; if (on(t)) hits++; }\n\
         console.log(hits);",
    );
    assert_eq!(r["n"], Rep::I32, "{r:?}");
    assert_eq!(r["t"], Rep::I32, "{r:?}");
}

#[test]
fn a_binding_that_may_hold_a_non_number_is_boxed() {
    let r = reps(
        "let v: any = 1; if (Math.random() < 0.5) v = 'x';\n\
         const w = 3 & 1;\n\
         console.log(v, w);",
    );
    assert_eq!(r["v"], Rep::Boxed, "{r:?}");
    // An int32 no int consumer reads is a double: demand, not the
    // operator that made it, decides.
    assert_eq!(r["w"], Rep::F64, "{r:?}");
}

#[test]
fn demand_crosses_a_summarized_predicate_call() {
    // `onBoard` is a predicate summary (`bind_summarized`): its call adds no
    // argument-to-parameter copy edge, yet its `&` still demands `source`.
    let r = reps(
        "const KING = [-17, -16, -15, -1, 1, 15, 16, 17];\n\
         function onBoard(square: number): boolean { return square >= 0 && square < 128 && (square & 0x88) === 0; }\n\
         function ray(from: number): number {\n\
           let hits = 0;\n\
           for (const delta of KING) {\n\
             let source = from + delta;\n\
             while (onBoard(source)) { hits++; source += delta; }\n\
           }\n\
           return hits;\n\
         }\n\
         let n = 0;\n\
         for (let s = 0; s < 128; s++) n += ray(s);\n\
         console.log(n);",
    );
    assert_eq!(r["source"], Rep::I32, "{r:?}");
    assert_eq!(r["delta"], Rep::I32, "{r:?}");
    assert_eq!(r["from"], Rep::I32, "{r:?}");
}

/// The method call sites of `t.ts` whose result the facts prove a Number
/// (`ModuleBindings::number_calls`), by the source text after the call's
/// `.` (SWC offsets are 1-based; a site's offset is its property's).
fn number_call_at(src: &str, at: &str) -> bool {
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let pf = crate::compute(&[("t.ts".to_string(), &hir)], &Default::default());
    let mb = pf.bindings_for("t.ts").expect("module bindings");
    let start = src.find(at).expect("call in source") as u32 + 1;
    mb.number_calls
        .iter()
        .any(|o| (start..start + at.len() as u32).contains(o))
}

#[test]
fn a_call_whose_every_callee_returns_a_number_is_a_number_call() {
    let src = "class B {\n\
                 board: number[] = new Array<number>(128).fill(0);\n\
                 at(square: number): number { return this.board[square] ?? 0; }\n\
                 name(k: number): number | string { return k > 3 ? 'x' : k; }\n\
                 sum(): number { let s = 0; for (let i = 0; i < 8; i++) s += this.at(i); return s; }\n\
                 show(): string { return String(this.name(5)); }\n\
               }\n\
               const b = new B(); console.log(b.sum(), b.show());";
    assert!(number_call_at(src, "this.at(i)"));
    assert!(!number_call_at(src, "this.name(5)"));
}

/// A direct call of a function is a Number call on the same proof as a
/// method call: every callee the site reaches returns only Numbers.
#[test]
fn a_direct_call_whose_callee_returns_a_number_is_a_number_call() {
    let src = "function enc(a: number, b: number, c = 0): number { let r = a | (b << 7); for (let k = 0; k < c; k++) r += k; return r; }\n\
               function mix(k: number): number | string { let r = k; for (let i = 0; i < k; i++) r += i; return r > 9 ? 'x' : r; }\n\
               function hole(k: number): number { const a = [1, 2, 3]; let r = 0; for (let i = 0; i < 2; i++) r += i; return a[k + r] as number; }\n\
               const out: number[] = [];\n\
               const f = Math.random() < 2 ? enc : mix;\n\
               for (let i = 0; i < 9; i++) { out.push(enc(i, i + 1)); console.log(mix(i), hole(i), f(i, 1)); }\n\
               console.log(out.length);";
    assert!(number_call_at(src, "enc(i, i + 1)"));
    assert!(!number_call_at(src, "mix(i)"));
    assert!(!number_call_at(src, "hole(i)"));
    assert!(!number_call_at(src, "f(i, 1)"));
}

/// The result of a call includes the argument its callee hands back (rule
/// R-RET-OWN): where the call is returned, and where it is stored back in
/// a for-in (rule R-FORIN-SELF).
#[test]
fn a_call_that_hands_its_argument_back_is_no_number_call() {
    let src = "const pick = (n: any, v: any): any => n ? v : n;\n\
               const one = (): any => 1;\n\
               function tail(v: any): any { const n = one(); return pick(n, v); }\n\
               function all(o: any): any { const n = one(); for (const k in o) o[k] = pick(n, o[k]); return o; }\n\
               console.log(tail({ a: 1 }), all({ a: 's', b: { q: 1 } }));";
    assert!(number_call_at(src, "one()"));
    assert!(!number_call_at(src, "pick(n, v)"));
    assert!(!number_call_at(src, "pick(n, o[k])"));
}

#[test]
fn a_body_that_may_complete_returns_undefined() {
    // `probe` returns `this.#p` or, when the read throws, completes after
    // the catch: its result may be `undefined` (language/class/private-error-texts).
    let src = "class D {\n\
                 #p = 3;\n\
                 probe() { try { return this.#p; } catch (e) { console.log(e); } }\n\
                 both(k: number) { if (k > 1) { return 1; } else { return 2; } }\n\
                 pick(k: number) { switch (k) { case 1: return 1; default: return 2; } }\n\
                 open(k: number) { switch (k) { case 1: return 1; case 2: break; default: return 2; } }\n\
                 run() { return this.probe(); }\n\
                 two(k: number) { return this.both(k) + this.pick(k); }\n\
                 three(k: number) { return this.open(k); }\n\
               }\n\
               const d = new D(); console.log(d.run(), d.two(3), d.three(2));";
    assert!(!number_call_at(src, "this.probe()"));
    assert!(number_call_at(src, "this.both(k)"));
    // Every case of a `switch` with a `default` returns: no completion.
    assert!(number_call_at(src, "this.pick(k)"));
    // A `break` leaves the `switch`, and the body completes after it.
    assert!(!number_call_at(src, "this.open(k)"));
}

#[test]
fn an_equality_test_against_an_int_constant_is_an_int_consumer() {
    // N1 (`demand::compare_demand`): `d === 1` and a `switch` case are
    // integer compares on an I32 operand; `d` and `k` meet no other int
    // consumer. (A `while (d < 6)` counter has a ⊤ interval: no loop clip.)
    let r = reps(
        "let found = 0;\n\
         for (let s = 0; s < 8; s++) {\n\
           for (let d = 1; d < 6; d++) { if (d === 1) found++; }\n\
           const k = s % 3;\n\
           switch (k) { case 0: found += 2; break; case 2: found += 3; break; }\n\
         }\n\
         console.log(found);",
    );
    assert_eq!(r["d"], Rep::I32, "{r:?}");
    assert_eq!(r["k"], Rep::I32, "{r:?}");
}

#[test]
fn a_relational_or_fractional_test_is_no_int_consumer() {
    // Negative controls: a loop bound (`j < 8`), a fractional constant
    // (`x === 0.5`) and `-0` are no int consumers; such counters keep F64.
    let r = reps(
        "let acc = 0.5;\n\
         for (let j = 0; j < 8; j++) { acc = acc + j * 0.25; }\n\
         for (let x = 0; x < 3; x++) { if (x === 0.5) acc += 1; acc = acc * x; }\n\
         for (let z = 0; z < 3; z++) { if (z === -0) acc += 1; acc = acc + z; }\n\
         console.log(acc);",
    );
    assert_eq!(r["j"], Rep::F64, "{r:?}");
    assert_eq!(r["x"], Rep::F64, "{r:?}");
    assert_eq!(r["z"], Rep::F64, "{r:?}");
}

#[test]
fn demand_on_a_read_after_an_assignment_is_demand_on_the_local() {
    // A read of `k` after `const k = ...` sees the assignment's version
    // node (`Gen::narrow_assigned`); it reads the local's slot, so its
    // demand is the local's. Top level and function body alike.
    let src = "const a: number[] = [1, 2, 3, 4];\n\
               let acc = 0.5;\n\
               for (let i = 0; i < 4; i++) { const k = i + 1; acc = acc * 1.5 + a[k & 3]; }\n\
               console.log(acc);";
    for s in [
        src.to_string(),
        format!("function main() {{ {src} }}\nmain();"),
    ] {
        let r = reps(&s);
        assert_eq!(r["k"], Rep::I32, "{s}: {r:?}");
    }
}
