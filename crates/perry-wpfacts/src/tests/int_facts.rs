//! INTFACTS1: an element-store key is an int consumer (S1, R-STORE-KEY) and
//! an equality guard keeps a recursion parameter's interval (S2,
//! R-EQ-CLIP). `internals/representation.md` §3.

use std::collections::HashMap;

use crate::bindings::Rep;

/// `name -> (rep, int_range)` for every `let`/parameter of `t.ts` (the first
/// binding of a name wins; test programs use distinct names).
fn facts(src: &str) -> HashMap<String, (Rep, Option<(i64, i64)>)> {
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = super::foreign_code(perry_hir::lower_module(&module, "t", "t.ts").expect("lowers"));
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
            out.entry(name.clone()).or_insert((b.rep, b.int_range));
        }
    }
    out
}

#[test]
fn a_counter_used_only_as_a_store_key_is_i32() {
    let r = facts(
        "function sieve(flags: boolean[], size: number): number {\n\
           let c = 0;\n\
           for (let i = 2; i <= size; i += 1) {\n\
             if (flags[i - 1]) { c += 1; let k = i + i; while (k <= size) { flags[k - 1] = false; k += i; } }\n\
           }\n\
           return c;\n\
         }\n\
         class Q { rows: boolean[] = [true, true, true, true, true, true, true, true];\n\
           set(r: number, v: boolean) { this.rows[r] = v; } }\n\
         const q = new Q(); for (let s = 0; s < 8; s += 2) q.set(s, false);\n\
         console.log(sieve(new Array(5000).fill(true), 5000), q.rows.join());",
    );
    assert_eq!(r["k"].0, Rep::I32, "{r:?}");
    assert_eq!(r["r"].0, Rep::I32, "{r:?}");
}

#[test]
fn a_store_key_that_is_no_int32_integer_stays_a_double() {
    let r = facts(
        "const o: any = {}; const a: number[] = [0, 0, 0, 0];\n\
         let q = 0; while (q < 3) { o[q] = 1; q += 0.5; }\n\
         let h = 2147483646; for (let n = 0; n < 4; n++) { o[h] = n; h += 1; }\n\
         let g = 1; for (let n2 = 0; n2 < 5; n2++) { o[g] = n2; g += 1073741824; }\n\
         let w = 0; for (let n3 = 0; n3 < 4; n3++) { a[w] = n3; w = n3 === 2 ? 1.25 : w + 1; }\n\
         let z = 0; for (let n4 = 0; n4 < 2; n4++) { a[z] = n4; z = -0; }\n\
         for (let ng = -3; ng < 3; ng++) { o[ng] = ng; }\n\
         console.log(JSON.stringify(o), a.join(), Object.is(z, -0));",
    );
    for name in ["q", "h", "g", "w"] {
        assert_ne!(r[name].0, Rep::I32, "{name}: {r:?}");
    }
    // A store key does not observe the sign of a zero: `a[-0]` is `a[0]`.
    // A negative int32 key is the property "-3": exact as an integer.
    assert_eq!(r["ng"].0, Rep::I32, "{r:?}");
}
