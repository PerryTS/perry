//! CASCADE14 rule CALLSITES: `node:util.getCallSites()` (node:sys is the same
//! module object) returns what perry-runtime `util_call_sites.rs` builds: a
//! fresh array of fresh ordinary records with the six data fields
//! `functionName`, `scriptId`, `scriptName` (strings) and `lineNumber`,
//! `columnNumber`, `column` (numbers). pino/lib/caller.js reads
//! `getCallSites().slice(2).map(callSite => callSite.scriptName)`; the
//! undeclared native's result was ⊤.

use super::*;

/// pino's form: the function value read off the module object (with the
/// old name as the `??` alternative) and called as a value.
#[test]
fn call_site_records_of_a_value_call_are_proven() {
    let pf = facts(
        r#"
        function g(v: any) { return v.length; }
        function callers() {
            const util: any = require("node:util");
            const gcs = util.getCallSites ?? util.getCallSite;
            return gcs().slice(2).map((c: any) => c.scriptName);
        }
        const names = callers();
        console.log(names.length, g(names[0]));
    "#,
    );
    for key in ["scriptName", "length"] {
        assert!(!site(&pf, key).top, "{key}\n{}", pf.dump_text());
    }
}

/// The method form on either spelling of the module: every field read is
/// known.
#[test]
fn call_site_fields_of_a_method_call_are_proven() {
    let pf = facts(
        r#"
        function sum(c: any) { return c.lineNumber + c.columnNumber + c.column; }
        function names(c: any) { return c.functionName + c.scriptId; }
        import * as u from "util";
        import * as s from "sys";
        const a: any = (u as any).getCallSites();
        const b: any = (s as any).getCallSites(3);
        console.log(sum(a[0]), names(b[0]));
    "#,
    );
    for key in [
        "lineNumber",
        "columnNumber",
        "column",
        "functionName",
        "scriptId",
    ] {
        assert!(!site(&pf, key).top, "{key}\n{}", pf.dump_text());
    }
}

/// Named control: an options getter still runs (node [[Get]]s
/// `options.sourceMap`): the store it makes is seen.
#[test]
fn call_sites_options_getter_still_runs() {
    let pf = facts(
        r#"
        class P { x: any; constructor(x: number) { this.x = x; } }
        const p = new P(1);
        const util: any = require("node:util");
        console.log(util.getCallSites({ get sourceMap() { p.x = "s"; return false; } }));
        console.log(p.x);
    "#,
    );
    let x = field(tmpl(&pf, "P"), "x");
    assert!(!x.readonly, "{}", pf.dump_text());
}
