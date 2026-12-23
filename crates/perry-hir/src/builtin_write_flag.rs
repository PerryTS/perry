//! The switch of the built-in-member write guard (owner 2026-12-22, lane
//! STATICWRITE; `perry-runtime` `builtin_write_guard.rs`).

use crate::ir::Expr;

/// The environment form of `--allow-computed-builtin-writes` (a build-cache
/// input: `compile_env`).
pub const ENV: &str = "PERRY_ALLOW_COMPUTED_BUILTIN_WRITES";

/// The user turned the guard off: a store under a key the compiler cannot read
/// replaces a built-in static or global function as in Node, so the scan
/// (`patched_builtins`) takes such a store to name every member.
pub fn allowed() -> bool {
    matches!(
        std::env::var(ENV).as_deref(),
        Ok("1") | Ok("on") | Ok("true")
    )
}

static DIRECT_MEMBERS: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

/// The members the finished program calls directly
/// ([`crate::patched_builtins::direct_members`]), set once every module is
/// lowered. `main` hands them to the runtime guard; an object-cache input of
/// the entry module.
pub fn set_direct_members(members: String) {
    *DIRECT_MEMBERS.lock().unwrap() = members;
}

/// Members (`holder.member`, one a line) of the namespace pairs that took their
/// intrinsic without a verdict (`namespace_pairs::take_intrinsic_arms`), after
/// [`set_direct_members`].
pub fn add_direct_members(bound: std::collections::BTreeSet<String>) {
    let mut members = DIRECT_MEMBERS.lock().unwrap();
    let mut all: std::collections::BTreeSet<String> =
        members.split_inclusive('\n').map(String::from).collect();
    all.extend(bound);
    *members = all.into_iter().collect();
}

/// The members `main` arms the guard with; none when the guard is off.
pub fn direct_members() -> String {
    if allowed() {
        return String::new();
    }
    DIRECT_MEMBERS.lock().unwrap().clone()
}

/// `key` as the key of a store the builtin-write scan read: its value is one
/// of several constant strings (`X[c ? "from" : "of"] = f`), each a name the
/// scan recorded. Codegen emits such a store without the run-time check
/// ([`is_named_key`]). Made by `perry_transform::static_write_keys` only.
pub fn named_key(key: Expr) -> Expr {
    Expr::Sequence(vec![Expr::Undefined, key])
}

/// Is `key` a [`named_key`]?
pub fn is_named_key(key: &Expr) -> bool {
    matches!(key, Expr::Sequence(parts) if matches!(parts.as_slice(), [Expr::Undefined, _]))
}
