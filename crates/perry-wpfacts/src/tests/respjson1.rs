//! RESPJSON1: the `Response` static factories the HIR folds to
//! `NativeMethodCall { module: "fetch", method: "static_<name>" }`
//! (`Response.json(data, init)`, `Response.redirect(url, status)`,
//! `Response.error()`, also through `const { json } = Response`) run the
//! declaration of the realm static `Response.<name>` (perry-runtime
//! install_static.rs), as `URL.createObjectURL` does: `json` walks `data`
//! with the JSON.stringify protocol (toJSON, getters), reads `status`,
//! `statusText` and `headers` of `init` as `new Response(body, init)` does,
//! and returns a fresh Response. No unknown code, no ⊤ (the nextjs first ⊤
//! after NEXTTICK1: "result of native module fetch.static_json").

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

/// (declaration, callee) of `Response.json`: the static itself and the
/// destructured alias, both folded by the HIR.
const JSON_CALLS: [(&str, &str); 2] = [
    ("", "Response.json"),
    ("const { json } = Response;", "json"),
];

/// The result is a fresh Response: a read of a key on it is no ⊤.
#[test]
fn json_returns_a_response() {
    for (decl, call) in JSON_CALLS {
        let pf = facts(&format!(
            "{decl}\nconst r: any = {call}({{ a: 1 }}, {{ status: 201 }});\nconsole.log(r.q);\n"
        ));
        for s in reads(&pf, "q") {
            assert!(
                !s.top,
                "{call}: {:?} top={}\n{}",
                s.receivers,
                s.top,
                pf.dump_text()
            );
        }
    }
}

/// `redirect` and `error` return a fresh Response too.
#[test]
fn redirect_and_error_return_a_response() {
    for call in ["Response.redirect(\"http://x/\", 302)", "Response.error()"] {
        let pf = facts(&format!("const r: any = {call};\nconsole.log(r.q);\n"));
        for s in reads(&pf, "q") {
            assert!(
                !s.top,
                "{call}: {:?} top={}\n{}",
                s.receivers,
                s.top,
                pf.dump_text()
            );
        }
    }
}

/// A data object that holds a program object reaches no unknown code: a
/// method called after the call stays monomorphic.
#[test]
fn json_data_reaches_no_unknown_code() {
    for (decl, call) in JSON_CALLS {
        let pf = facts(&format!(
            "{BOX}{decl}\n{call}({{ b: box, n: [box] }});\nbox.get();\n"
        ));
        let v = calls(&pf, "get");
        assert!(mono(&v), "{call}: box.get() stays Box::get: {v:?}");
    }
}

/// KEEP: the data's `toJSON` runs (the JSON.stringify walk), so what it
/// does is seen: it replaces `box.get`.
#[test]
fn json_data_to_json_runs() {
    for (decl, call) in JSON_CALLS {
        let pf = facts(&format!(
            "{BOX}{decl}\nconst d = {{ toJSON() {{ (box as any).get = function () {{ return 5; }}; return 1; }} }};\n\
             {call}(d);\nbox.get();\n"
        ));
        let v = calls(&pf, "get");
        assert!(!mono(&v), "{call}: the toJSON replaced box.get: {v:?}");
    }
}

/// KEEP: a getter of the data runs during the walk.
#[test]
fn json_data_getter_runs() {
    let pf = facts(&format!(
        "{BOX}const d = {{ get x() {{ (box as any).get = function () {{ return 6; }}; return 1; }} }};\n\
         Response.json(d);\nbox.get();\n"
    ));
    let v = calls(&pf, "get");
    assert!(!mono(&v), "the getter replaced box.get: {v:?}");
}

/// KEEP: the init's `status` getter runs, as `new Response(body, init)`'s does.
#[test]
fn json_init_status_getter_runs() {
    let pf = facts(&format!(
        "{BOX}const init = {{ get status() {{ (box as any).get = function () {{ return 7; }}; return 200; }} }};\n\
         Response.json(1, init);\nbox.get();\n"
    ));
    let v = calls(&pf, "get");
    assert!(!mono(&v), "the status getter replaced box.get: {v:?}");
}

/// KEEP: the URL of `redirect` is converted to a string: its `toString` runs.
#[test]
fn redirect_url_tostring_runs() {
    let pf = facts(&format!(
        "{BOX}const u = {{ toString() {{ (box as any).get = function () {{ return 8; }}; return \"http://x/\"; }} }};\n\
         Response.redirect(u as any);\nbox.get();\n"
    ));
    let v = calls(&pf, "get");
    assert!(!mono(&v), "the toString replaced box.get: {v:?}");
}
