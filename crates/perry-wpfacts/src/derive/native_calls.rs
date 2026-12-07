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

/// The driver's native-member offsets. NativeMember sites seed the set;
/// namespace pairs add exact builtin callees only if no twin is unproven.
/// An explicitly refused namespace twin removes the offset in either case.
/// Dispatch certificates additionally require every named and HIR twin to
/// satisfy their stricter route/operand proof.
pub fn native_member_calls_of(
    pf: &crate::ProgramFacts,
    module: usize,
    namespace_pairs: bool,
) -> BTreeSet<u32> {
    let mut out: BTreeSet<u32> = pf
        .sites
        .iter()
        .filter(|s| {
            s.module as usize == module
                && s.is_call
                && matches!(s.verdict, crate::Verdict::NativeMember)
        })
        .map(|s| s.byte_offset)
        .collect();
    if !namespace_pairs {
        return out;
    }
    let here = |s: &&crate::SiteFacts| s.module as usize == module && s.is_call;
    let exact = |s: &crate::SiteFacts| {
        matches!(&s.intrinsic_callee, Some(IntrinsicCallee::Exact(n))
            if n.rsplit('.').next() == Some(s.key.as_str()))
    };
    let mut unproven = BTreeSet::new();
    let mut refused = BTreeSet::new();
    for s in pf.sites.iter().filter(here) {
        if !exact(s) && !matches!(s.verdict, crate::Verdict::NativeMember) {
            unproven.insert(s.byte_offset);
            if s.intrinsic_callee.is_some() {
                refused.insert(s.byte_offset);
            }
        }
    }
    for s in pf.sites.iter().filter(here) {
        if exact(s) && !unproven.contains(&s.byte_offset) {
            out.insert(s.byte_offset);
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
