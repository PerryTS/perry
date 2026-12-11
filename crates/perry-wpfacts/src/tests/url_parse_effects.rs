//! Legacy `url.parse(s, parseQueryString, slashesDenoteHost)` declares its
//! effects at the runtime body its dispatch arm calls (`realm_decl!` above
//! `js_url_legacy_parse` in perry-runtime url/node_compat.rs; node
//! lib/url.js `urlParse`): a non-String argument is a TypeError; the result
//! is a fresh ordinary object of Strings / null, whose `query` (with
//! `parseQueryString`) is querystring.parse's object: null prototype, each
//! unknown key holding a String or an Array of Strings. Every way a program
//! names the function runs that declaration.
use super::*;
use crate::model::prim;

/// The import line and the callee expression of each form: the direct
/// named import, a namespace import's member, a member of the module object
/// `require` returns, a destructured require, the function value stored
/// in a variable first.
const FORMS: [(&str, &str); 5] = [
    ("import { parse } from \"url\";", "parse"),
    ("import * as u from \"node:url\";", "u.parse"),
    ("const u = require(\"url\");", "u.parse"),
    ("const { parse } = require(\"node:url\");", "parse"),
    ("const f: any = require(\"url\").parse;", "f"),
];

/// A field of the result holds a String or null, in every form.
#[test]
fn url_parse_result_fields_are_strings() {
    for (import, call) in FORMS {
        let pf = facts(&format!(
            r#"
            {import}
            function probe(v: any) {{ return v.q; }}
            console.log(probe({call}(process.env.U as string).hostname));
        "#
        ));
        let q = site(&pf, "q");
        assert!(
            !q.top
                && q.receiver_values.is_empty()
                && q.receiver_prims & !(prim::STR | prim::NULL | prim::UNDEF) == 0,
            "{import}: {q:?}\n{}",
            pf.dump_text()
        );
    }
}

/// The parsed query has a null prototype (`{ __proto__: null }`): a read
/// under an unknown key gives a String or an Array of Strings, never a
/// member of Object.prototype (a String's or an Array's own chain holders
/// may receive the read; no Object.prototype member, no host record).
#[test]
fn url_parse_query_values_are_strings_or_string_arrays() {
    for (import, call) in FORMS {
        let pf = facts(&format!(
            r#"
            {import}
            const q: any = {call}(process.env.U as string, true).query;
            const r: any = {{}};
            Object.keys(q).forEach((k) => {{ r[k] = q[k]; }});
            function probe(v: any) {{ return v.q; }}
            console.log(probe(q[process.env.K as string]));
            function each(v: any) {{ return v.w; }}
            console.log(each(r[process.env.K as string]));
        "#
        ));
        for key in ["q", "w"] {
            let s = site(&pf, key);
            assert!(
                !s.top
                    && !s
                        .receivers
                        .iter()
                        .any(|r| r == "Object.prototype" || r.contains("hostrecord")),
                "{import} .{key}: {s:?}\n{}",
                pf.dump_text()
            );
        }
    }
}
