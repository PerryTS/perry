//! The concrete prototypes of a typed-array token: the one mapping from the
//! token to `%Uint8Array.prototype%` and its siblings. It knows nothing about
//! the operation (a read, a call, a store); each caller walks the prototypes
//! its own way.

use crate::model::{Model, TmplKind, Tok, TokKind};

/// The constructor names whose `prototype` can be the [[Prototype]] a typed
/// array or a Buffer `t` is born with (`builtins::native_proto` of a name is
/// its token), nearest first. Empty for every other token.
///
/// - a Buffer: `Buffer`, then `Uint8Array` (`Buffer.prototype`'s parent);
/// - a typed array of a known kind (`Model::ta_elem`): that kind;
/// - a typed array of an unknown kind: every kind, and `Buffer`, which may be
///   what another unit's byte array is.
///
/// An instance of a program class (`class X extends Uint8Array`) is a class
/// token, not a typed-array token: it has no entry here, and a walk reaches
/// `%Uint8Array.prototype%` from it through `X.prototype`.
///
/// `%TypedArray%.prototype`, the shared parent, is not listed. Neither is a
/// changed [[Prototype]]: that link is the caller's to follow.
// Its callers land separately (typed-array stores, reads and calls).
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn typed_array_protos(m: &Model, t: Tok) -> Vec<&'static str> {
    if !m.typed_array_elements(t) {
        return Vec::new();
    }
    let TokKind::Obj(tm, _) = m.toks[t as usize] else {
        return Vec::new();
    };
    if matches!(
        m.tmpls[tm as usize].kind,
        TmplKind::BObj { what: "Buffer", .. }
    ) {
        return vec!["Buffer", "Uint8Array"];
    }
    let kinds = crate::builtins::TYPED_ARRAYS;
    match m.ta_elem.get(&tm) {
        Some(&kind) => kinds
            .into_iter()
            .filter(|name| perry_hir::ir::typed_array_kind_for_name(name) == Some(kind))
            .collect(),
        None => std::iter::once("Buffer").chain(kinds).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solved(src: &str) -> Model {
        let ast = Box::leak(Box::new(
            perry_parser::parse_typescript(src, "t.ts").unwrap(),
        ));
        let hir = Box::leak(Box::new(perry_hir::lower_module(ast, "t", "t.ts").unwrap()));
        let mut g = crate::r#gen::Gen::new(vec![("t.ts", &*hir)], false, false);
        g.m.max_work = 5_000_000;
        g.register_all();
        g.link_exports();
        g.walk_all();
        g.feed_parent_values();
        g.m.summarize_and_replay();
        g.m.solve();
        g.m
    }

    /// The mapping of every token it answers for.
    fn protos(m: &Model) -> Vec<Vec<&'static str>> {
        let mut all: Vec<_> = (0..m.toks.len() as Tok)
            .map(|t| typed_array_protos(m, t))
            .filter(|p| !p.is_empty())
            .collect();
        all.sort();
        all.dedup();
        all
    }

    #[test]
    fn a_known_kind_is_its_own_prototype() {
        for name in crate::builtins::TYPED_ARRAYS {
            let m = solved(&format!("const a: any = new {name}(2); console.log(a[0]);"));
            assert_eq!(protos(&m), [vec![name]], "{name}");
        }
    }

    #[test]
    fn a_buffer_has_its_own_prototype_before_uint8array() {
        let m = solved(
            "import * as fs from \"node:fs\";\nconst b: any = fs.readFileSync(\"x\"); console.log(b[0]);",
        );
        assert_eq!(protos(&m), [vec!["Buffer", "Uint8Array"]]);
    }

    #[test]
    fn an_unknown_kind_may_be_any_and_a_buffer() {
        let mut m = solved("const a: any = new Int8Array(2); console.log(a[0]);");
        m.ta_elem.clear();
        let all = protos(&m);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].len(), crate::builtins::TYPED_ARRAYS.len() + 1);
        assert!(all[0].contains(&"Buffer") && all[0].contains(&"Uint8Array"));
    }

    #[test]
    fn other_objects_have_none() {
        let m = solved(
            "const o: any = { a: [1], d: new DataView(new ArrayBuffer(8)), m: new Map() }; console.log(o.a, o.d, o.m);",
        );
        assert_eq!(protos(&m), Vec::<Vec<&str>>::new());
    }
}
