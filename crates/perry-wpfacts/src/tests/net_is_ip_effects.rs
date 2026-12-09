//! `net.isIP(x)` / `isIPv4` / `isIPv6` declare their effects at the runtime
//! body their dispatch arm calls (`realm_decl!` above `js_net_is_ip` in
//! perry-runtime net_validate.rs; node lib/internal/net.js): ToString of the
//! argument, which may call its `@@toPrimitive` / `toString` / `valueOf`
//! and nothing else; the result is a Number (0, 4 or 6), or a Boolean for
//! `isIPv4` / `isIPv6`. The argument is kept by no one. Every way a program
//! names the function runs that declaration.
use super::*;
use crate::model::prim;

/// The import line and the callee expression of each form: the direct
/// named import, a namespace import's member, a member of the module object
/// `require` returns, a destructured require, the function value stored
/// in a variable first.
const FORMS: [(&str, &str); 5] = [
    ("import { isIP } from \"net\";", "isIP"),
    ("import * as n from \"node:net\";", "n.isIP"),
    ("const n = require(\"net\");", "n.isIP"),
    ("const { isIP } = require(\"node:net\");", "isIP"),
    ("const f: any = require(\"net\").isIP;", "f"),
];

/// The argument does not escape: `o`'s method is not called back by
/// unknown code, so its parameter holds only what the program passes.
#[test]
fn is_ip_keeps_its_argument() {
    for (import, call) in FORMS {
        let pf = facts(&format!(
            r#"
            {import}
            class Q {{ y = 1; }}
            const o: any = {{ m(a: any) {{ return a.y; }} }};
            console.log({call}(o));
            console.log(o.m(new Q()));
        "#
        ));
        let y = site(&pf, "y");
        assert!(
            !y.top && y.receivers.iter().all(|r| r.ends_with(":Q")),
            "{import}\n{}",
            pf.dump_text()
        );
    }
}

/// The ToString of the argument calls its `toString`: what that stores is
/// seen (P's `x` is written after construction).
#[test]
fn is_ip_calls_the_argument_to_string() {
    for (import, call) in FORMS {
        let pf = facts(&format!(
            r#"
            {import}
            class P {{ x: any; constructor(x: number) {{ this.x = x; }} }}
            const p = new P(1);
            const o: any = {{ toString() {{ p.x = "s"; return "1.2.3.4"; }} }};
            console.log({call}(o));
            console.log(p.x);
        "#
        ));
        let x = field(tmpl(&pf, "P"), "x");
        assert!(!x.readonly, "{import}\n{}", pf.dump_text());
    }
}

/// The result is a Number in every form; `isIPv4` / `isIPv6` give a Boolean.
#[test]
fn is_ip_result_is_a_number() {
    for (import, call) in FORMS {
        let pf = facts(&format!(
            r#"
            {import}
            function probe(v: any) {{ return v.q; }}
            console.log(probe({call}(process.env.HOST)));
        "#
        ));
        let q = site(&pf, "q");
        assert!(
            !q.top && q.receiver_values.is_empty() && q.receiver_prims == prim::NUM,
            "{import}: {q:?}\n{}",
            pf.dump_text()
        );
    }
    for m in ["isIPv4", "isIPv6"] {
        let pf = facts(&format!(
            r#"
            import * as n from "net";
            function probe(v: any) {{ return v.q; }}
            console.log(probe(n.{m}(process.env.HOST)));
        "#
        ));
        let q = site(&pf, "q");
        assert!(
            !q.top && q.receiver_values.is_empty() && q.receiver_prims == prim::BOOL,
            "{m}: {q:?}\n{}",
            pf.dump_text()
        );
    }
}
