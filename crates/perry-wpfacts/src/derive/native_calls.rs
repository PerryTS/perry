//! Shared native-member publication used by lowering and dispatch certificates.
use std::collections::BTreeSet;

/// MATHB1: the verdict of a call of a builtin namespace member `N.m`
/// ([`super::namespace_callee`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IntrinsicCallee {
    /// The callee is exactly the realm's original `N.m` (named `N.m`).
    Exact(String),
    /// Refused, with the reason.
    No(String),
}

/// The offsets of `module`'s method calls proven to read the realm's own
/// member: every member call standing at the offset has the `NativeMember`
/// verdict, or (with `namespace_pairs`) names exactly the original builtin
/// of a namespace.
///
/// The consumers ask by the offset alone, and one offset can hold several
/// calls (a body inlined twice, a compiler-built call at the offset of its
/// construct). One unproven call therefore removes the offset for all of them.
/// A call no value reaches (`Verdict::Dead`) never runs and a call through a
/// value (`()`) reads no member: neither has a say.
///
/// Dispatch certificates additionally require every named and HIR twin to
/// satisfy their stricter route/operand proof.
pub fn native_member_calls_of(
    pf: &crate::ProgramFacts,
    module: usize,
    namespace_pairs: bool,
) -> BTreeSet<u32> {
    let mut out = BTreeSet::new();
    let mut refused = BTreeSet::new();
    for s in pf.sites.iter().filter(|s| {
        s.module as usize == module
            && s.is_call
            && s.key != "()"
            && !matches!(s.verdict, crate::Verdict::Dead)
    }) {
        let exact = matches!(&s.intrinsic_callee, Some(IntrinsicCallee::Exact(n))
            if n.rsplit('.').next() == Some(s.key.as_str()));
        if matches!(s.verdict, crate::Verdict::NativeMember) || (namespace_pairs && exact) {
            out.insert(s.byte_offset);
        } else {
            refused.insert(s.byte_offset);
        }
    }
    out.retain(|o| !refused.contains(o));
    out
}

/// The `call` / `apply` member calls of `module` (the callee read's source
/// offset) proven to read `Function.prototype`'s own `call` / `apply`. An
/// offset of [`native_member_calls_of`] only says the member read is SOME
/// intrinsic of the realm; `Reflect.apply` is one too, another function with
/// other parameters. Here every copy of the site additionally names only
/// receivers whose lookup ends at %Function.prototype% (10.1.8.1): builtin
/// constructors whose statics, and those of the constructors on their chain,
/// lack the key (`builtins::ns_ctor_lacks`: `Array.apply`; never a namespace
/// object such as `Reflect`). A copy that also names one exact builtin
/// (`IntrinsicCallee::Exact`, `<namespace>.<key>`) must name such a
/// constructor's: `Array.apply`, not `Reflect.apply`.
///
/// No receiver, a primitive or any other kind refuses the site: it reads the
/// member at run time. Any copy that fails removes the offset.
///
/// A `closed_marker` is no receiver. `Model::closed_marker`
/// (model/operations/second_half.rs) is true only of a parameter marker
/// (`param_marker_tok`): a token the solver invents to record what a function
/// does with a parameter, which no expression evaluates to. It is closed only
/// when what the callers pass is in the solve (`closed_params`, `this_args`,
/// a described parameter), and those values sit in the same receiver set,
/// where each is tested here. A set of closed markers alone names nobody and
/// is refused; an open marker stands for unknown values and is refused.
pub fn function_member_calls_of(
    pf: &crate::ProgramFacts,
    module: usize,
    namespace_pairs: bool,
) -> BTreeSet<u32> {
    let mut out = native_member_calls_of(pf, module, namespace_pairs);
    for s in pf.sites.iter().filter(|s| {
        s.module as usize == module
            && s.is_call
            && s.key != "()"
            && !matches!(s.verdict, crate::Verdict::Dead)
    }) {
        let mut named = s.receiver_values.iter().filter(|v| !v.closed_marker);
        let function_proto = matches!(s.key.as_str(), "call" | "apply")
            && !s.top
            && s.receiver_prims == 0
            && named.clone().next().is_some()
            && named.all(|v| {
                !v.marker && reads_function_proto(&v.kind, &s.key, s.intrinsic_callee.as_ref())
            });
        if !function_proto {
            out.remove(&s.byte_offset);
        }
    }
    out
}

/// Does a receiver of `kind` at a site proven to read a realm intrinsic find
/// `key` (`call` / `apply`) on %Function.prototype%? `exact`: the one builtin
/// the site names, when it names one; it must be this constructor's.
///
/// A function value (`Func`, `Bound`, `BuiltinFn`) is refused. `judge`
/// (derive/site/judge.rs, FNPROTO1 / R9READ11) counts its inherited `call` as
/// a native arm, `Verdict::PerKind`, never `NativeMember`, so no such site
/// gets here, and nothing here could tell `f` from a function that was
/// relinked (`Object.setPrototypeOf(f, Reflect)`) or owns another intrinsic
/// under the key (`f.apply = Reflect.apply`).
fn reads_function_proto(
    kind: &crate::model::TokKind,
    key: &str,
    exact: Option<&IntrinsicCallee>,
) -> bool {
    let crate::model::TokKind::Builtin(ns) = kind else {
        return false;
    };
    crate::builtins::ns_ctor_lacks(*ns, key)
        && match exact {
            Some(IntrinsicCallee::Exact(n)) => *n == format!("{ns:?}.{key}"),
            _ => true,
        }
}

/// OHOP: the `hasOwnProperty` member calls of `module` (the callee read's
/// source offset) proven to run the realm's
/// `Object.prototype.hasOwnProperty` with the receiver as `this`. At every
/// copy of the site the member read is the intrinsic (`Verdict::NativeMember`:
/// a builtin family's chain or a program object's chain ending at
/// `%Object.prototype%`, no receiver holding the key, no write onto a
/// builtin prototype under it), a read, no ⊤, and every receiver an object
/// or nullish (`receiver_prims` within `NULL | UNDEF`: GetValue's
/// RequireObjectCoercible throws for a nullish one before the arguments,
/// 13.3.2.1 / 7.1.18; codegen keeps that test). Such a call is
/// HasOwnProperty(ToObject(o), ToPropertyKey(k)) after the arguments. Any
/// copy that fails removes the offset.
pub fn has_own_methods_of(pf: &crate::ProgramFacts, module: usize) -> BTreeSet<u32> {
    use crate::model::prim::{NULL, UNDEF};
    let mut out = BTreeSet::new();
    let mut refused = BTreeSet::new();
    for s in pf
        .sites
        .iter()
        .filter(|s| s.module as usize == module && s.is_call && s.key == "hasOwnProperty")
    {
        let proven = s.access == super::Access::Read
            && !s.top
            && matches!(s.verdict, crate::Verdict::NativeMember)
            && s.receiver_prims & !(NULL | UNDEF) == 0;
        if proven {
            out.insert(s.byte_offset);
        } else {
            refused.insert(s.byte_offset);
        }
    }
    out.retain(|o| !refused.contains(o));
    out
}

/// HASOWN6: the `call` member calls of `module` (the callee read's source
/// offset) proven to run the realm's `Object.prototype.hasOwnProperty`
/// through the original `Function.prototype.call`. At every copy of the
/// site:
/// - the receiver is exactly the `hasOwnProperty` function
///   (`IntrinsicCallee::Exact`, [`super::namespace_callee`]: the one token,
///   no ⊤, no primitive, no source left a value out, no write reaches the
///   function's own `call` or every key, nor ⊤'s; the whole program is
///   solved);
/// - the member read is the intrinsic `Function.prototype.call`
///   (`Verdict::NativeMember`: no receiver holds `call` as its own and no
///   write reaches the key on any builtin prototype), a read, no ⊤.
///
/// Such a call is HasOwnProperty(ToObject(a0), ToPropertyKey(a1)). Any copy
/// that fails removes the offset.
pub fn has_own_calls_of(pf: &crate::ProgramFacts, module: usize) -> BTreeSet<u32> {
    let name = format!(
        "{:?}.call",
        crate::model::BuiltinNs::ObjectProtoOwn(crate::model::ProtoOwn::HasOwnProperty)
    );
    let mut out = BTreeSet::new();
    let mut refused = BTreeSet::new();
    for s in pf
        .sites
        .iter()
        .filter(|s| s.module as usize == module && s.is_call && s.key == "call")
    {
        let proven = s.access == super::Access::Read
            && !s.top
            && matches!(s.verdict, crate::Verdict::NativeMember)
            && matches!(&s.intrinsic_callee, Some(IntrinsicCallee::Exact(n)) if *n == name);
        if proven {
            out.insert(s.byte_offset);
        } else {
            refused.insert(s.byte_offset);
        }
    }
    out.retain(|o| !refused.contains(o));
    out
}

/// HASOWN7: the pure named reads of `module`, by (source offset, key):
/// every record at the site is a read ([`crate::SiteFacts::pure_read`])
/// whose evaluation runs no code and completes normally. Codegen may leave
/// out a read whose value it does not use.
pub fn pure_reads_of(pf: &crate::ProgramFacts, module: usize) -> BTreeSet<(u32, String)> {
    let mut out = BTreeSet::new();
    let mut refused = BTreeSet::new();
    for s in pf.sites.iter().filter(|s| s.module as usize == module) {
        let site = (s.byte_offset, s.key.clone());
        if s.pure_read {
            out.insert(site);
        } else {
            refused.insert(site);
        }
    }
    out.retain(|site| !refused.contains(site));
    out
}

/// The driver's proven URL attribute reads of `module`, by (source offset,
/// key): named reads (not a call, not a compound's GetValue) whose verdict is
/// `Verdict::NativeMember` over the declared family `URL.prototype`: every
/// receiver value a `new URL` birth, the key a `URL.prototype` attribute
/// getter (`builtins::url_attribute`), no program store onto the member or
/// the receivers (interpreted code writes none: INTERP PREMISE, owner
/// 2026-11-29). Codegen calls the getter's body on the receiver.
pub fn url_getter_reads_of(pf: &crate::ProgramFacts, module: usize) -> BTreeSet<(u32, String)> {
    let mut out = BTreeSet::new();
    let mut refused = BTreeSet::new();
    for s in pf
        .sites
        .iter()
        .filter(|s| s.module as usize == module && !s.is_call)
    {
        let site = (s.byte_offset, s.key.clone());
        let url = matches!(s.access, super::Access::Read)
            && matches!(s.verdict, crate::Verdict::NativeMember)
            && s.receiver_prims == 0
            && crate::builtins::url_attribute(&s.key)
            && s.receiver_values.iter().any(|v| !v.closed_marker)
            && s.receiver_values.iter().all(|v| {
                v.closed_marker
                    || matches!(
                        v.template_kind,
                        Some(crate::model::TmplKind::BObj { what: "URL", .. })
                    )
            });
        if url {
            out.insert(site);
        } else {
            refused.insert(site);
        }
    }
    // Every record at an offset must agree (a site's function copies).
    out.retain(|site| !refused.contains(site));
    out
}
