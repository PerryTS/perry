//! Charter step 3: a keys array's attributes array hangs off its
//! named-properties reserve word (`object/key_attrs.rs`). The collector already
//! emits that word as a fixed child slot of every flagged array; this pins
//! that canonical attributes stay old and stationary, and an explicitly
//! installed young attributes child still moves and remains readable.
//!
//! Fault injection this catches: a keys-list allocator that forgets
//! `GC_ARRAY_KEY_ATTRS` (the reserve word is then never visited, the
//! attributes array dies in the nursery, and the entries read back as
//! whatever reuses its storage) — `attributes_survive_a_moving_minor`.

use super::super::*;
use super::support::{CopyingNurseryTestGuard, GcTriggerThresholdTestGuard, collect_minor_trace};
use crate::object::canonical_keys::{CanonicalKeys, SharedLayout, extend_key_with_entry};
use crate::object::key_attrs::{self, ENTRY_ACCESSOR, ENTRY_HAS_GET, ENTRY_NON_ENUMERABLE};
