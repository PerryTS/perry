//! Constructor-created Error keys precede later properties on the expando holder.
use crate::error::{js_error_has_builtin_own_property, ErrorHeader};

pub(super) fn collect(addr: usize, expandos: Vec<String>, enumerable_only: bool) -> Vec<String> {
    let builtin =
        |name: &str| unsafe { js_error_has_builtin_own_property(addr as *mut ErrorHeader, name) };
    let mut keys: Vec<String> = ["stack", "message", "cause", "errors"]
        .into_iter()
        .filter(|name| builtin(name))
        .map(str::to_owned)
        .collect();
    for key in expandos {
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    if enumerable_only {
        keys.retain(|key| {
            crate::object::get_property_attrs(addr, key)
                .map_or_else(|| !builtin(key), |attrs| attrs.enumerable())
        });
    }
    crate::object::descriptors::sort_property_names_ecma(&mut keys);
    keys
}
