use super::{entry, lookup, revoked_return};

/// Return the proxy target for internal-operation callers that must throw on a
/// revoked Proxy instead of treating the small proxy handle like an object
/// pointer.
pub(crate) fn js_proxy_checked_target(proxy_boxed: f64) -> Option<f64> {
    checked_target(proxy_boxed, "getPrototypeOf")
}

pub(crate) fn js_proxy_checked_target_for_is_array(proxy_boxed: f64) -> Option<f64> {
    checked_target(proxy_boxed, "IsArray")
}

fn checked_target(proxy_boxed: f64, operation: &str) -> Option<f64> {
    let id = lookup(proxy_boxed)?;
    {
        let entry = entry(id)?;
        if entry.revoked {
            revoked_return(operation);
        }
        Some(entry.target)
    }
}
