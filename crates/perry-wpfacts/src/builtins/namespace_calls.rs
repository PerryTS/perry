//! Namespace calls: what a call of a builtin namespace's function, a host
//! object's method or a module object's member does.

pub(super) mod dispatch;
pub(super) mod host_calls;
pub(super) mod modules;
pub(super) mod statics;
