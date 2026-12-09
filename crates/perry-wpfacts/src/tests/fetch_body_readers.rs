//! A call of a Response body method on a value the HIR knows is a Response
//! (`res.arrayBuffer()`, `res.text()`, `res.json()`, `res.blob()`,
//! `res.bytes()`, `res.formData()`, `res.clone()`, `res.textStream()`) folds
//! to `NativeMethodCall { module: "fetch", object: Some(res), method: "<k>" }`
//! (`perry_hir::folded_call::native_method_fold`) and codegen calls the
//! method's runtime body on the receiver. wpfacts runs the declaration of
//! `Response.prototype.<k>` (perry-runtime install_static.rs) with the
//! receiver as `this`: a Promise of a fresh ArrayBuffer / string / JSON
//! value / Blob / Uint8Array / FormData, rejected with a TypeError (body
//! used or locked, no Response), a DOMException or the body stream's error;
//! `clone` a fresh Response, `textStream` a fresh ReadableStream. No ⊤ (the
//! skelpo first ⊤: `Buffer.from(await r.arrayBuffer())`, src/main.ts:232).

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

/// Every body method the HIR folds on a Response.
const METHODS: [&str; 8] = [
    "arrayBuffer",
    "text",
    "json",
    "blob",
    "bytes",
    "formData",
    "clone",
    "textStream",
];

/// Responses the HIR knows: a constructed one and the result of the folded
/// static `Response.json`.
const MAKERS: [&str; 2] = ["new Response(\"x\")", "Response.json({ a: 1 })"];

/// The receiver of a folded body method reaches no unknown code: a program
/// object it holds keeps its method.
#[test]
fn body_method_receiver_does_not_escape() {
    for mk in MAKERS {
        for m in METHODS {
            let pf = facts(&format!(
                "{BOX}const r = {mk};\n(r as any).k = box;\nconst v: any = r.{m}();\nconsole.log(v);\nbox.get();\n"
            ));
            let v = calls(&pf, "get");
            assert!(
                mono(&v),
                "{mk}.{m}(): box.get() stays Box::get: {v:?}\n{}",
                pf.dump_text()
            );
        }
    }
}

/// The (awaited) result is what the method declares: a read of a key on it
/// is no ⊤.
#[test]
fn body_method_result_per_declaration() {
    for mk in MAKERS {
        for m in METHODS {
            let pf = facts(&format!(
                "async function f() {{\n  const r = {mk};\n  const v: any = await r.{m}();\n  console.log(v.q);\n}}\nf();\n"
            ));
            let rs = reads(&pf, "q");
            assert!(!rs.is_empty(), "{mk}.{m}(): no read of q");
            for s in rs {
                assert!(
                    !s.top,
                    "{mk}.{m}(): {:?} top={}\n{}",
                    s.receivers,
                    s.top,
                    pf.dump_text()
                );
            }
        }
    }
}

/// The skelpo shape: the bytes of a fetched Response's ArrayBuffer through
/// `Buffer.from`; a read on the Buffer and the rejection's `message` are no ⊤.
#[test]
fn fetched_array_buffer_into_buffer() {
    let pf = facts(
        "async function f(u: string) {\n  try {\n    const r = await fetch(u);\n    const bytes: any = Buffer.from(await r.arrayBuffer());\n    console.log(bytes.q);\n  } catch (e: any) {\n    console.log(e.m);\n  }\n}\nf(process.argv[1]);\n",
    );
    for key in ["q", "m"] {
        let rs = reads(&pf, key);
        assert!(!rs.is_empty(), "no read of {key}");
        for s in rs {
            assert!(
                !s.top,
                "{key}: {:?} top={}\n{}",
                s.receivers,
                s.top,
                pf.dump_text()
            );
        }
    }
}
