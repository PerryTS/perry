use super::{entry, lookup, revoked_return_with_message};

/// Return the proxy target for internal-operation callers that must throw on a
/// revoked Proxy instead of treating the small proxy handle like an object
/// pointer.
pub(crate) fn js_proxy_checked_target(proxy_boxed: f64) -> Option<f64> {
    js_proxy_checked_target_with_revoked_message(
        proxy_boxed,
        "Cannot perform operation on a proxy that has been revoked",
    )
}

pub(crate) fn js_proxy_checked_target_for_is_array(proxy_boxed: f64) -> Option<f64> {
    js_proxy_checked_target_with_revoked_message(
        proxy_boxed,
        "Cannot perform 'IsArray' on a proxy that has been revoked",
    )
}

fn js_proxy_checked_target_with_revoked_message(
    proxy_boxed: f64,
    revoked_message: &str,
) -> Option<f64> {
    let id = lookup(proxy_boxed)?;
    {
        let entry = entry(id)?;
        if entry.revoked {
            revoked_return_with_message(revoked_message);
        }
        Some(entry.target)
    }
}
