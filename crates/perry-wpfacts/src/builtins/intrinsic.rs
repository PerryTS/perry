//! Intrinsic members: what the realm's builtin prototypes and their native
//! methods hold, which stores can reach them, and how a native method treats
//! its receiver.

pub(super) mod brand_this;
pub(super) mod collection_this;
pub(super) mod family;
pub(super) mod locked_chain;
pub(super) mod member_native;
pub(super) mod prototype_calls;
pub(super) mod receivers;
pub(super) mod typed_chain;
pub(super) mod writes;
