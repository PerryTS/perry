//! The indirect call of an out-of-line std `LocalKey<T>` method, resolved by
//! type.
//!
//! A `std::thread::LocalKey<T>` holds one thing: `inner`, an
//! `unsafe fn(Option<&mut Option<T>>) -> *const T`. std builds a key only in
//! `thread_local!` (`LocalKey::new` is std-internal, behind
//! `thread_local_internals`), always from a closure in the key's const block
//! coerced to that fn pointer: the pointer is the closure's reify shim,
//! `<NAME::{K#0}::{closure#N} as FnOnce<(Option<&mut Option<T>>,)>>::call_once`.
//! The shim's name carries `T` (v0 mangling), printed by the same demangler in
//! the same form as the `T` of `<LocalKey<T>>::with::<F, R>`. So the call a
//! `with` / `try_with` instance makes through `self.inner` lands on one of the
//! shims whose argument type is exactly its `T`: those become its callees, and
//! its class is the join of the accessors (lazy init expression, destructor
//! registration). Any closure of exactly that signature counts, whether or not
//! it is a key's: more callees only make the join weaker.
//!
//! The instance is resolved only when its one indirect call can only be the
//! `inner` call: it has exactly one indirect site, and it names no
//! thread-local key's own code or storage. A method whose key was a constant
//! (the optimizer folded `self.inner` to a direct call or inlined the accessor)
//! names that code, and its one site, if any, is the closure `F`'s. A `T` with
//! no accessor in the analyzed archives (legacy mangling, the key in an archive
//! not analyzed) resolves nothing: the indirect call stays a seed.

use crate::graph::Graph;
use std::collections::{BTreeMap, HashMap};

const KEY: &str = "<std::thread::local::LocalKey<";
const SHIM_ARGS: &str =
    " as core::ops::function::FnOnce<(core::option::Option<&mut core::option::Option<";
const SHIM_END: &str = ">>,)>>::call_once";

/// `T` of a `<std::thread::local::LocalKey<T>>::<method>` spelling.
pub(crate) fn key_type(s: &str) -> Option<&str> {
    let rest = s.strip_prefix(KEY)?;
    let mut depth = 1usize;
    let mut prev = ' ';
    for (k, c) in rest.char_indices() {
        match c {
            '<' => depth += 1,
            // `->` of a fn-pointer type is no bracket.
            '>' if prev != '-' => {
                depth -= 1;
                if depth == 0 {
                    return rest[k..].starts_with(">>::").then(|| &rest[..k]);
                }
            }
            _ => {}
        }
        prev = c;
    }
    None
}

/// `T` of an accessor spelling `<C as FnOnce<(Option<&mut Option<T>>,)>>::call_once`.
pub(crate) fn accessor_type(s: &str) -> Option<&str> {
    if !s.starts_with('<') {
        return None;
    }
    let body = s.strip_suffix(SHIM_END)?;
    let k = body.find(SHIM_ARGS)?;
    Some(&body[k + SHIM_ARGS.len()..])
}

/// A demangled path inside a thread-local key's const block (its accessor
/// closures and their `__RUST_STD_INTERNAL_VAL` storage), in v0 or legacy form.
pub(crate) fn key_code(demangled: &str) -> bool {
    ["::{K#", "::{K:", "::{constant#", "::{{constant}}"]
        .iter()
        .any(|p| demangled.contains(p))
}

/// Per resolved method instance: the accessors its indirect call can land on.
pub(crate) fn resolve(g: &Graph, spell: &[Vec<&str>]) -> BTreeMap<usize, Vec<usize>> {
    let mut accessors: HashMap<&str, Vec<usize>> = HashMap::new();
    for (i, names) in spell.iter().enumerate() {
        let mut types: Vec<&str> = names.iter().filter_map(|s| accessor_type(s)).collect();
        types.sort_unstable();
        types.dedup();
        for t in types {
            accessors.entry(t).or_default().push(i);
        }
    }
    let mut out = BTreeMap::new();
    for (i, n) in g.nodes.iter().enumerate() {
        if n.indirect_calls + n.indirect_jmps != 1 || g.key_code[i] {
            continue;
        }
        let Some(t) = spell[i].iter().find_map(|s| key_type(s)) else {
            continue;
        };
        if let Some(acc) = accessors.get(t) {
            let acc: Vec<usize> = acc.iter().copied().filter(|&a| a != i).collect();
            if !acc.is_empty() {
                out.insert(i, acc);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_and_accessor_types() {
        assert_eq!(
            key_type(
                "<std::thread::local::LocalKey<core::cell::RefCell<a::GcStats>>>::with::<a::f::{closure#0}, ()>"
            ),
            Some("core::cell::RefCell<a::GcStats>")
        );
        assert_eq!(
            key_type(
                "<std::thread::local::LocalKey<core::cell::Cell<core::option::Option<fn() -> u8>>>>::try_with::<F, R>"
            ),
            Some("core::cell::Cell<core::option::Option<fn() -> u8>>")
        );
        assert_eq!(key_type("<std::thread::local::LocalKey<u8>>"), None);
        assert_eq!(
            key_type("perry_runtime::tls_os_pool::LocalKey<u8>::with"),
            None
        );
        assert_eq!(
            accessor_type(
                "<a::GC_STATS::{K#0}::{closure#1} as core::ops::function::FnOnce<(core::option::Option<&mut core::option::Option<core::cell::RefCell<a::GcStats>>>,)>>::call_once"
            ),
            Some("core::cell::RefCell<a::GcStats>")
        );
        assert_eq!(
            accessor_type("<a::f::{closure#0} as core::ops::function::FnOnce<(u8,)>>::call_once"),
            None
        );
        assert!(key_code(
            "a::GC_STATS::{K#0}::{closure#0}::__RUST_STD_INTERNAL_VAL"
        ));
        assert!(!key_code("a::f::{closure#0}"));
    }
}
