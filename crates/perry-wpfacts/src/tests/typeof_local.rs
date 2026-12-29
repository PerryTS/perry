//! Rule TYPEOF-LOCAL (`gen/typeof_copy.rs`): `let t = typeof v`, then a test
//! of `t`, narrows `v` as the test of `typeof v` does. In each body
//! `v.slice` runs on an object whose prototype is `String.prototype`, and
//! hands it to unknown code, unless the test keeps the object out.
use super::*;

fn witness_escapes(body: &str) -> bool {
    let pf = facts(&format!(
        r#"
        class Cell {{ witness = 1; }}
        const o: any = Object.create(String.prototype);
        o.cell = new Cell();
        function other(): any {{ return process.argv.length > 6 ? o : "x"; }}
        function f(v: any, w: any): number {{
            let n = 0;
            {body}
            return n;
        }}
        console.log(f(process.argv.length > 5 ? "abc" : o, o), (o.cell as Cell).witness);
    "#
    ));
    let sites: Vec<_> = pf.sites.iter().filter(|s| s.key == "witness").collect();
    assert_eq!(sites.len(), 1, "{sites:?}");
    matches!(sites[0].verdict, Verdict::No(_))
}

const SLICE: &str = "n = v.slice(0, 1).length;";

#[test]
fn a_test_of_the_local_narrows() {
    for body in [
        format!("const t = typeof v; if (t === 'string') {{ {SLICE} }}"),
        // The decimal.js constructor: a hoisted `var`, the tests in a row,
        // `v` written in a branch that leaves.
        format!(
            "var t; if (w === 1) return 2; t = typeof v;
             if (t === 'number') {{ if (v < 0) v = -v; return v; }}
             if (t === 'string') {{ {SLICE} v = v.slice(1); return n; }}"
        ),
        format!("let t = typeof v; if (t !== 'string') return 0; {SLICE}"),
        // A join both of whose sides keep `t` and `v`.
        format!("const t = typeof v; if (w) n++; else n--; if ('string' === t && w) {{ {SLICE} }}"),
        format!(
            "const t = typeof v; switch (t) {{ case 'number': n++; break; case 'string': {SLICE} }}"
        ),
        // One pass of the loop: `v`, then its `typeof`, then the test.
        format!(
            "for (let i = 0; i < 3; i++) {{ v = other(); const t = typeof v; if (t === 'string') {{ {SLICE} }} }}"
        ),
    ] {
        assert!(!witness_escapes(&body), "{body}");
    }
}

/// Soundness: the test says nothing of the value `v` holds now.
#[test]
fn a_write_between_narrows_nothing() {
    for body in [
        // `v` written, always and on one path.
        format!("const t = typeof v; v = w; if (t === 'string') {{ {SLICE} }}"),
        format!("const t = typeof v; if (n < w) v = w; if (t === 'string') {{ {SLICE} }}"),
        format!("const t = typeof v; if ((v = w) && t === 'string') {{ {SLICE} }}"),
        format!("const t = typeof v; if (t === 'string') {{ v = w; {SLICE} }}"),
        // `t` written, always and on one path.
        format!("let t = typeof v; t = 'string'; if (t === 'string') {{ {SLICE} }}"),
        format!("let t = typeof v; if (n < w) t = 'string'; if (t === 'string') {{ {SLICE} }}"),
        // The `typeof` of another local.
        format!(
            "const s = 'a'; let t = typeof v; if (n < w) t = typeof s; if (t === 'string') {{ {SLICE} }}"
        ),
        // A later pass of the loop, and a later clause.
        format!(
            "const t = typeof v; for (let i = 0; i < 3; i++) {{ if (t === 'string') {{ {SLICE} }} v = w; }}"
        ),
        format!(
            "let t = ''; for (let i = 0; i < 3; i++) {{ v = other(); if (t === 'string') {{ {SLICE} }} t = typeof v; }}"
        ),
        format!("const t = typeof v; switch (t) {{ case 'object': n++; case 'string': {SLICE} }}"),
        // A write by a closure, and one before a throw.
        format!(
            "const t = typeof v; const g = () => {{ v = w; }}; g(); if (t === 'string') {{ {SLICE} }}"
        ),
        format!(
            "const t = typeof v; try {{ v = w; other(); v = ''; }} catch {{ if (t === 'string') {{ {SLICE} }} }}"
        ),
    ] {
        assert!(witness_escapes(&body), "{body}");
    }
}
