//! The form of a direct built-in namespace call (`Math.max(a, b)`): the one
//! decision of the lowering and of the namespace pairs that get no verdict.

use super::{global_any_key_store, namespace_handed_on, with_set, PatchedBuiltins, ANY_MEMBER};

/// How a direct call `ns.member(..)` of a builtin namespace `ns` is made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NamespaceCallForm {
    /// The program may have replaced the member: read it and call the value.
    Generic,
    /// The pair `NamespacePatched(ns) ? <generic> : <intrinsic>`.
    Guarded,
    /// The intrinsic.
    Direct,
}

/// The form of a direct call `ns.member(..)` under the writes of `s`. Asked by
/// the lowering, and again for each pair made for the facts when no facts came
/// (`namespace_pairs::settle_without_facts`, with `s.namespace_pairs` off): the
/// facts lowering leaves a handed-on namespace to the call site's verdict, and
/// without one the scan answers.
pub fn namespace_call_form(s: &PatchedBuiltins, ns: &str, member: &str) -> NamespaceCallForm {
    if s.contains(&(ns.to_string(), member.to_string()))
        || s.contains(&(ns.to_string(), ANY_MEMBER.to_string()))
        || (!s.namespace_pairs && namespace_handed_on(s, ns, member))
    {
        NamespaceCallForm::Generic
    } else if s.namespace_pairs || global_any_key_store(s) {
        // A store into the global object under a non-static key names no
        // member, and dynamic code writes no namespace member (owner rule
        // 2026-11-29). The guard is `Pristine(ns)`, the shadow bit of the
        // namespace's member holder; the runtime sets it from the global
        // object's store funnel, whoever writes.
        NamespaceCallForm::Guarded
    } else {
        NamespaceCallForm::Direct
    }
}

/// [`namespace_call_form`] under the set installed for the module's lowering.
pub(crate) fn lowered_namespace_call_form(ns: &str, member: &str) -> NamespaceCallForm {
    with_set(|s| namespace_call_form(s, ns, member)).unwrap_or(NamespaceCallForm::Direct)
}
