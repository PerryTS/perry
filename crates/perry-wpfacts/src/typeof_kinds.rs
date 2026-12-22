//! Rule R-TYPEOF-SET: the kinds a binding's `typeof` can see
//! (`BindingFacts::typeof_kinds`).
//!
//! `typeof v` (ECMA-262 13.5.3) answers from the kind of the value alone:
//! "object" for `null` and an object without [[Call]], "function" for one
//! with it, "number" for a Number, and so on. The generic lowering
//! (`perry-codegen` `expr::compare_typeof_literal`) cannot know which
//! words can reach it, so it tests every tag band, reads the heap kind
//! byte and the [[Call]] bit of a pointer, and keeps a runtime call for the
//! raw-pointer window where an untagged typed-array pointer may sit.
//!
//! The fact is read off the value lattice after the solve: the binding's
//! nodes hold primitives (`model::prim`, exported as they are) and object
//! tokens of which every one is a program object whose word is a
//! `POINTER_TAG` pointer to a heap object without [[Call]]:
//!
//! - an Array birth (`TmplKind::Arr`, plain or not: an Array exotic
//!   object is never callable), an `arguments` object (`Args`), an object
//!   literal (`Lit`, or a `Class` with `literal_shape`), an
//!   `Object.create` result (`ObjCreate`).
//!
//! Anything else refuses the binding: ⊤, a bare marker (another unit's
//! value, any value), a function or bound function, a Proxy, a class
//! object or prototype, a builtin namespace or function, a builtin object
//! (`BObj`: a typed array may be a raw word, a host object a handle), an
//! instance of a user class (it may extend a builtin, or `Function`) and an
//! instance of `new f()` (`FnInst`: `f` may return a function). A marker
//! beside values stands for no value of its own (DECISIONS 76) and is
//! skipped, as `bindings::facts_of` does. The primitive `DECLINED` refuses.
//!
//! Codegen (`expr::compare_typeof_literal`, `typeof_set`) then decides
//! `typeof x === "number"` / `"object"` / `"function"` of a `LocalGet` of
//! such a binding with a tag test: "number" is "no pointer, no immediate
//! (`undefined`, `null`, booleans), no hole" plus the string and BigInt
//! tags when those primitives are in the set; "object" is "pointer or
//! `null`" when no Symbol is in the set (a Symbol is a pointer too);
//! "function" is `false`.
//!
//! `PERRY_FACTS_TYPEOF_KINDS=0` exports none. The negative control
//! `PERRY_FACTS_SABOTAGE=typeof` claims plain objects for every local
//! that holds anything (`perry` `program_facts`); the check-mode witness
//! (`PERRY_VERIFY_FACTS=1`) compares the tag test with the classifier at
//! each consuming site.

use crate::model::{prim, Model, NodeId, TmplKind, TokKind, TOP};

/// `PERRY_FACTS_TYPEOF_KINDS=0` turns the fact off.
pub fn enabled() -> bool {
    !matches!(
        std::env::var("PERRY_FACTS_TYPEOF_KINDS").as_deref(),
        Ok("0") | Ok("off") | Ok("false")
    )
}

/// The primitive kinds of what `nodes` hold together, when every object
/// among them is a plain program object (module docs); `None` otherwise,
/// and for a binding that holds nothing.
pub(crate) fn of(m: &Model, nodes: &[NodeId]) -> Option<u16> {
    if !enabled() {
        return None;
    }
    let mut prims = 0u16;
    let mut any = false;
    for &n in nodes {
        let node = &m.nodes[n as usize];
        prims |= node.prim;
        for t in node.pts.to_sorted() {
            if t == TOP || m.bare_marker(t) {
                return None;
            }
            if m.beside_values(t) {
                continue;
            }
            let TokKind::Obj(tm, _) = m.toks[t as usize] else {
                return None;
            };
            match &m.tmpls[tm as usize].kind {
                TmplKind::Arr { .. }
                | TmplKind::Args { .. }
                | TmplKind::Lit { .. }
                | TmplKind::ObjCreate { .. }
                | TmplKind::Class {
                    literal_shape: true,
                    ..
                } => any = true,
                _ => return None,
            }
        }
    }
    if prims & !prim::ALL != 0 || (prims == 0 && !any) {
        return None;
    }
    Some(prims)
}
