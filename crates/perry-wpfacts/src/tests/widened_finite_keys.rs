//! WIDEN9 (owner yes 11-26): past the work bound (widened) a call keeps
//! its run key when that key's count is fixed by the program text before
//! the solve: a program call or a summary template (`< n_prog`) times a
//! function token, kinds 0 at a program site, 7 and 9. Only a key built
//! from the solve's own products (a nested-site chain copy, a receiver or
//! trap context) still merges into the function's shared run. Before,
//! every new kind-0/1/7/8/9 key merged, so a past-the-bound solve lost the
//! kind-9 runs of SHARED-SITE-RUN (perry-web css/layout.ts layoutFlex
//! 850..867 on c09: work 1.112e9 for the bound 1e9).

/// The SHARED-SITE-RUN fixture (`shared_run_site.rs`): `store` and
/// `measure` run from a map callback inside `run`'s instance, so their
/// `edges()` calls are kind-9 runs of two templates.
const KIND9: &str = r#"import "unseen-host";
declare const ext: any;
type E = { t: number; l: number };
function edges(n: number): E { return { t: n, l: n + 1 }; }
class Box { m: E | null = null; }
function store(b: Box, n: number): number { b.m = edges(1); ext(b); return n > 0 ? measure(b, n - 1) : 0; }
function measure(b: Box, n: number): number { const e = edges(n); return n > 0 ? store(b, n - 1) + e.l : e.l; }
function run(xs: number[]): number[] {
  return xs.map((x) => store(new Box(), x));
}
const out = run(JSON.parse(process.argv[2] ?? "[1]"));
console.log(out.length);
"#;

/// Control: the same pair called from a program site, and both reach
/// `edges()` through one call in `edgesOf`. What tells the two `edgesOf`
/// runs apart is the nested-site chain (kind 0 keyed by a copy the solve
/// made, no pre-solve bound): past the bound those merge into the shared
/// run, whose one `edges()` template run (kind 9) both callers then share.

/// The KIND9 fixture's solved model, unbounded.
fn solved(src: &str) -> crate::model::Model {
    let ast = Box::leak(Box::new(
        perry_parser::parse_typescript(src, "t.ts").unwrap(),
    ));
    let hir = Box::leak(Box::new(super::foreign_code(
        perry_hir::lower_module(ast, "t", "t.ts").unwrap(),
    )));
    let mut g = crate::r#gen::Gen::new(vec![("t.ts", &*hir)], false, false);
    g.m.max_work = 50_000_000;
    g.register_all();
    g.link_exports();
    g.walk_all();
    g.feed_parent_values();
    g.m.summarize_and_replay();
    g.m.solve();
    g.m
}

/// A closure token of `g` in a context of lexical context `lay` and value
/// chain `vc`, as `closure_tok` makes one.
fn ctx_tok(
    m: &mut crate::model::Model,
    g: crate::model::FnIdx,
    lay: u32,
    vc: u32,
) -> crate::model::Tok {
    let c = m.sum.ctx_nodes.len() as crate::model::CallId;
    m.sum.ctx_nodes.push(Vec::new());
    m.sum.ctx_lay.push(lay);
    m.sum.ctx_vc.push(vc);
    m.tok(crate::model::TokKind::Func(g, c))
}

/// NXMEM2 (nextjs app-page-turbo `U`: 444 kind-9 runs at one template,
/// one per closure token the solve made a context for): a per-site key is
/// kept past the bound only when every part of it is bounded by program
/// text, and a receiver-layout key never is. A
/// kind-9 key at a template with a closure token made in a context of a
/// call the solve made (a nested-site chain copy), or under a value chain
/// holding a string the solve made, merges into the function's shared
/// run; the same key with a token made in a program site's context stays.
#[test]
fn widened_key_merges_a_token_the_solve_made_a_context_for() {
    use crate::summary::{LAY_NONE, LAY_SITE, NO_VC};
    let mut m = solved(KIND9);
    let n_prog = m.sum.n_prog as u32;
    let (site, ft) = m
        .sum
        .inst_key
        .keys()
        .find(|k| k.0 == 9)
        .map(|k| (k.1, k.2))
        .expect("a kind-9 run");
    // The kind-9 context: its template site and the handed-down value.
    let (site, by) = m.sum.shared_ctx[site as usize];
    assert!(site < n_prog, "a kind-9 run is keyed by a template");
    let sx = m.shared_ctx(site, by);
    // Every key the unbounded solve made is text-bounded.
    let keys: Vec<_> = m.sum.inst_key.keys().copied().collect();
    let at_prog = |k: &(u8, u32, crate::model::Tok, crate::summary::RunVal)| match k.0 {
        0 | 7 => k.1 < n_prog,
        9 => m.sum.shared_ctx[k.1 as usize].0 < n_prog,
        _ => false,
    };
    let keys: Vec<_> = keys.into_iter().filter(at_prog).collect();
    for k in keys.iter() {
        assert!(m.text_key((k.0, k.1, k.2)), "text key {k:?}");
    }
    let g = m.tok_fn(ft);
    // A program site's context: kept.
    let text = ctx_tok(&mut m, g, LAY_SITE | site, NO_VC);
    assert_eq!(m.widened_key((9, sx, text)), (9, sx, text));
    // A context of a call the solve made: merged.
    let made = ctx_tok(&mut m, g, LAY_SITE | (n_prog + 1), NO_VC);
    assert_eq!(m.widened_key((9, sx, made)), (1, LAY_NONE, made));
    // A context under a chain keyed by a string the solve made: merged.
    let atom = m.sum.n_prog_atoms as u32 + 7;
    let vc = m.sum.vctx.len() as u32;
    m.sum
        .vctx
        .push((NO_VC, g, crate::summary::RunVal::Atom(atom)));
    let made_val = ctx_tok(&mut m, g, LAY_SITE | site, vc);
    assert_eq!(m.widened_key((9, sx, made_val)), (1, LAY_NONE, made_val));
    // The part decides, not the kind: the same token keeps a rule-C key
    // apart no more than a kind-9 one, nor does a chain-copy site.
    assert!(!m.text_key((7, site, made)));
    assert!(!m.text_key((0, n_prog + 1, text)));
    // A receiver layout is a set the solve computes: kind 1 merges.
    let lay = m.layout_of(ft);
    assert_eq!(m.widened_key((1, lay, text)), (1, LAY_NONE, text));
}
