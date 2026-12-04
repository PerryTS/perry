//! Rule HOST-MEMBER-STORE (`host::member_store`) on the test provider
//! (`host_surface/t-dom.json`): a program store of a declared writable
//! method of a host prototype is the program's member, not an E20 sink. A
//! call through an instance runs the stored function on the program's
//! arguments; the saved original called through `apply` keeps its declared
//! effects (`appendChild` returns its argument). A non-writable member and
//! a locked intrinsic prototype keep the E20 sink: their stored function
//! escapes and its parameter reads are unproven.
use super::*;

const T_DOM: &str = include_str!("host_surface/t-dom.json");

fn host_facts(src: &str) -> ProgramFacts {
    let host =
        crate::host::load(&[("t-dom.json", T_DOM)], "macos").expect("the test provider loads");
    let mut cfg = FactsConfig {
        host: Some(host),
        ..FactsConfig::default()
    };
    cfg.max_work.get_or_insert(50_000_000);
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    compute(&[("t.ts".to_string(), &hir)], &cfg)
}

/// The verdicts of the non-call sites reading `key`, in source order.
fn reads(pf: &ProgramFacts, key: &str) -> Vec<Verdict> {
    let mut s: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| s.key == key && !s.is_call)
        .collect();
    s.sort_by_key(|s| s.byte_offset);
    s.iter().map(|s| s.verdict.clone()).collect()
}

fn unproven(v: &Verdict) -> bool {
    matches!(v, Verdict::No(_))
}

/// `appendChild` is declared on `Node.prototype` (attributes 7). The store
/// on `Node.prototype` replaces it; the store on `HTMLElement.prototype`
/// finds it inherited and writes an own data property there (ECMA-262
/// 10.1.9.2 step 2.c-e). Either way the paragraph's call runs the program
/// function on `obj` (`n.mark` proven), and `original.apply` returns its
/// argument as the declaration says (`back.mark` proven).
#[test]
fn a_patched_host_method_runs_on_program_arguments() {
    for holder in ["Node", "HTMLElement"] {
        let src = format!(
            r#"
const doc = globalThis.document;
const proto: any = (globalThis as any).{holder}.prototype;
const original = proto.appendChild;
let seen = 0;
proto.appendChild = function (this: any, n: any) {{ seen += n.mark; return original.apply(this, [n]); }};
const row: any = doc.createElement('p');
const obj = {{ mark: 1 }};
const back: any = row.appendChild(obj);
console.log(back.mark, seen);
"#
        );
        let pf = host_facts(&src);
        let v = reads(&pf, "mark");
        assert_eq!(v.len(), 2, "{holder}: {v:?}\n{}", pf.dump_text());
        assert!(
            v.iter().all(|v| !unproven(v)),
            "{holder}: {v:?}\n{}",
            pf.dump_text()
        );
    }
}

/// `Node.prototype.ELEMENT_NODE` is a constant (attributes 2: not
/// writable): the [[Set]] writes nothing, the rule does not apply, and the
/// stored function keeps today's E20 sink (it escapes: `n.mark` unproven).
#[test]
fn a_non_writable_host_member_store_keeps_the_sink() {
    let pf = host_facts(
        r#"
const proto: any = (globalThis as any).Node.prototype;
proto.ELEMENT_NODE = function (n: any) { return n.mark; };
console.log(typeof proto.ELEMENT_NODE);
"#,
    );
    let v = reads(&pf, "mark");
    assert_eq!(v.len(), 1, "{v:?}\n{}", pf.dump_text());
    assert!(unproven(&v[0]), "{v:?}\n{}", pf.dump_text());
}

/// `Array.prototype.push` is a member of a locked intrinsic image (DEC
/// 250): the rule is the host surface's only, so the store keeps its E20
/// sink with a manifest loaded.
#[test]
fn a_locked_intrinsic_member_store_keeps_the_sink() {
    let pf = host_facts(
        r#"
(Array.prototype as any).push = function (n: any) { return n.mark; };
const a: any[] = [];
console.log(a.length);
"#,
    );
    let v = reads(&pf, "mark");
    assert_eq!(v.len(), 1, "{v:?}\n{}", pf.dump_text());
    assert!(unproven(&v[0]), "{v:?}\n{}", pf.dump_text());
}
