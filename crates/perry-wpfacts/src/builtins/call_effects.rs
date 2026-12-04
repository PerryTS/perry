//! What a builtin call does beyond its own summary: unknown methods, call
//! results, objects born at the call site, interpreted code and host events.

pub(super) mod dynamic_code;
pub(super) mod host_events;
pub(super) mod results;
pub(super) mod site_births;
pub(super) mod unknown;
