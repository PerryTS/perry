//! WEAKREF-NEW: `new W(t)` of a value that is the realm's `WeakRef` (an
//! alias, a constructor read back from an array) runs the realm's declared
//! [[Construct]] (perry-runtime global_this_tables.rs `WeakRef`:
//! `returns(fresh(WeakRef.prototype, slots = {target: arg(0)})`, ECMA-262
//! 26.1.1.1): the WeakRef `new WeakRef(t)` makes by name, its target in
//! `[[target]]`, which `deref()` reads. The target does not escape.
//! Sabotage: the declaration dropped from the runtime source.
use super::*;
use crate::model::TmplKind;

const SRC: &str = r#"class H { v: number; constructor(v: number) { this.v = v; } }
class R { o: any; w: any; constructor(o: any, w: any) { this.o = o; this.w = w; } }
const W: any = WeakRef;
const ctors: any[] = [WeakRef];
const refs: any[] = [];
refs.push(new W(new H(1)));
refs.push(new ctors[0](new H(2)));
for (const x of refs) {
  const r = new R(x.deref(), x);
  console.log(r.o, typeof r.w);
}
"#;

#[test]
fn an_aliased_weakref_constructor_keeps_its_target() {
    let pf = facts(SRC);
    assert_eq!(tmpl(&pf, "H").escape, None, "{}", pf.dump_text());
    let o = field(tmpl(&pf, "R"), "o").kind.clone();
    assert!(
        !o.top && o.funcs == 0 && o.prims == crate::model::prim::UNDEF,
        "{o:?}"
    );
    let w = field(tmpl(&pf, "R"), "w").kind.clone();
    assert!(!w.top && w.funcs == 0 && w.prims == 0, "{w:?}");
    let reads: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| s.module == 0 && s.is_call && s.key == "deref")
        .collect();
    assert!(!reads.is_empty());
    for s in reads {
        assert!(!s.receiver_values.is_empty(), "{s:?}");
        for r in &s.receiver_values {
            assert!(
                matches!(
                    r.template_kind,
                    Some(TmplKind::BObj {
                        what: "WeakRef",
                        ..
                    })
                ),
                "{r:?}"
            );
        }
    }
}
