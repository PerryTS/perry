//! RESPGET1: a read of a `Response` data getter on a value the HIR knows is a
//! Response (`res.body`, `res.status`, `res.headers`, ...) folds to
//! `NativeMethodCall { module: "fetch", object: Some(res), method: "<key>",
//! args: [] }` (perry-hir lower/expr_member.rs, `is_fetch_response_getter_name`)
//! and codegen calls the getter's runtime body on the receiver. wpfacts runs
//! the declaration of that getter, `Response.prototype.<key>.<get>`
//! (perry-runtime proto_methods.rs): the receiver reaches no unknown code and
//! the result is what the getter declares. No ⊤ (the nextjs first ⊤ after
//! RESPJSON1: `response.body` in `NextResponse.json`, response.js:92).

use super::*;
use crate::{Access, SiteFacts};

fn reads<'p>(pf: &'p ProgramFacts, key: &str) -> Vec<&'p SiteFacts> {
    pf.sites
        .iter()
        .filter(|s| s.key == key && !s.is_call && matches!(s.access, Access::Read))
        .collect()
}

fn calls(pf: &ProgramFacts, key: &str) -> Vec<String> {
    let mut s: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| s.key == key && s.is_call)
        .collect();
    s.sort_by_key(|s| s.byte_offset);
    let v: Vec<String> = s.iter().map(|s| format!("{:?}", s.verdict)).collect();
    assert!(!v.is_empty(), "no call site of {key}");
    v
}

fn mono(v: &[String]) -> bool {
    v.iter().all(|x| x == "T0Mono" || x.starts_with("T0Mono("))
}

const BOX: &str = "class Box { v = 2; get() { return this.v; } }\nconst box = new Box();\n";

/// Every data getter the HIR folds on a Response.
const GETTERS: [&str; 9] = [
    "status",
    "statusText",
    "ok",
    "type",
    "url",
    "redirected",
    "bodyUsed",
    "headers",
    "body",
];

/// Responses the HIR knows: a constructed one and the result of the folded
/// static `Response.json` (the nextjs shape).
const MAKERS: [&str; 2] = ["new Response(\"x\")", "Response.json({ a: 1 })"];

/// The receiver of a folded getter reaches no unknown code: a program object
/// it holds keeps its method.
#[test]
fn getter_receiver_does_not_escape() {
    for mk in MAKERS {
        for g in GETTERS {
            let pf = facts(&format!(
                "{BOX}const r = {mk};\n(r as any).k = box;\nconst v: any = r.{g};\nconsole.log(v);\nbox.get();\n"
            ));
            let v = calls(&pf, "get");
            assert!(
                mono(&v),
                "{mk}.{g}: box.get() stays Box::get: {v:?}\n{}",
                pf.dump_text()
            );
        }
    }
}

/// The result is what the getter declares: a read of a key on it is no ⊤
/// (`headers` a fresh Headers, `body` a fresh ReadableStream or null, the
/// others primitives).
#[test]
fn getter_result_per_declaration() {
    for mk in MAKERS {
        for g in GETTERS {
            let pf = facts(&format!(
                "const r = {mk};\nconst v: any = r.{g};\nconsole.log(v.q);\n"
            ));
            let rs = reads(&pf, "q");
            assert!(!rs.is_empty(), "{mk}.{g}: no read of q");
            for s in rs {
                assert!(
                    !s.top,
                    "{mk}.{g}: {:?} top={}\n{}",
                    s.receivers,
                    s.top,
                    pf.dump_text()
                );
            }
        }
    }
}

/// The nextjs shape: `new Response(response.body, response)` of a folded
/// `Response.json` result reaches no unknown code.
#[test]
fn rewrap_body_reaches_no_unknown_code() {
    let pf = facts(&format!(
        "{BOX}const response = Response.json({{ b: box }});\nconst n = new Response(response.body, response);\n\
         console.log(n.status);\nbox.get();\n"
    ));
    let v = calls(&pf, "get");
    assert!(
        mono(&v),
        "box.get() stays Box::get: {v:?}\n{}",
        pf.dump_text()
    );
}
