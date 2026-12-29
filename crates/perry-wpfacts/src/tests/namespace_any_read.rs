//! MALL: a read of a builtin namespace object (a node module object,
//! `process`, `Math`) under a computed key is one set for every site: one
//! node of the namespace per key, so a read costs an edge and what its
//! destination then holds, not a named read of every declared member.
use super::*;

/// Solve work of `n` reads under an unknown String `k` of the namespace
/// `form` gives: `ns[k]` itself, or (`copy`) a copy of one such read.
fn work(form: &str, copy: bool, n: usize) -> u64 {
    let mut src = format!(
        "const k: string = String(Date.now());\nconst ns: any = {form};\nconst u: any = ns[k];\nconsole.log(u);\n"
    );
    for i in 0..n {
        let r = if copy {
            "u".to_string()
        } else {
            "ns[k]".to_string()
        };
        src += &format!("const r{i}: any = {r};\nconsole.log(r{i});\n");
    }
    let pf = facts(&src);
    assert!(!pf.stats.aborted && !pf.stats.widened, "{:?}", pf.stats);
    pf.stats.work
}

/// The work one more such read adds.
fn per_read(form: &str, copy: bool) -> u64 {
    (work(form, copy, 40) - work(form, copy, 20)) / 20
}

/// A computed read of a namespace with many declared members (`node:fs`,
/// `process`, `Math`) costs what a copy of its value costs, plus the load:
/// with a named read per member per site, each read of `fs` costs one per
/// declared member on top. In the production order only: in another one the
/// work of 40 reads may be less than the work of 20, and the cost of one read
/// is no difference of two.
#[test]
fn namespace_any_key_read_is_one_node() {
    if super::key_replay::one_at_a_time() {
        return;
    }
    let mut over = Vec::new();
    for form in ["require(\"fs\")", "process", "Math"] {
        let (read, copy) = (per_read(form, false), per_read(form, true));
        eprintln!("MALL per-read work: {form} read {read}, copy {copy}");
        if read >= copy + 200 {
            over.push(format!(
                "a read of {form} costs {read}, a copy of its value {copy}"
            ));
        }
    }
    assert!(over.is_empty(), "{over:?}");
}
