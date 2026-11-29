//! Builtin prototype chains: the intrinsic prototypes a token is born
//! with, the links above it, what its own and inherited members enumerate,
//! and what an unknown key reads on them.

pub(super) mod enumeration;
pub(super) mod family_any;
pub(super) mod links;
pub(super) mod own_props;
pub(super) mod seeds;
