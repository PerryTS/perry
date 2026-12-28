//! The addresses of this agent's typed-array prototypes, where a method call
//! reads them in one load: each kind's `%Kind.prototype%` and
//! `%TypedArray%.prototype`, 0 while unborn. They are the realm's own entries
//! (`array::intrinsic_prototype_addr_if_bound`,
//! `TYPED_ARRAY_INTRINSIC_PROTO_PTR`), noted where those are set and rewritten
//! by the same root scan; whether a prototype was written is asked of the
//! object ([`super::on_declared_layout`]).

use std::cell::Cell;

/// The cell of `%TypedArray%.prototype`, after one per element kind.
const SHARED: usize = 12;

pub(crate) type Cells = [Cell<usize>; SHARED + 1];

/// Named only by [`cells`] and [`hot_addr`].
#[thread_local]
static PROTOTYPES: Cells = [const { Cell::new(0) }; SHARED + 1];

/// This thread's cells, without a TLV call on Darwin
/// ([`crate::native_tls_addr`]).
#[inline(always)]
pub(crate) fn cells() -> &'static Cells {
    let addr = crate::native_tls_addr!(PROTOTYPES, Cells, |hot| hot.typed_array_prototypes);
    // SAFETY: this thread's const-initialised, non-dropping static (or the
    // cache's copy of its address), valid for the thread's life.
    unsafe { &*addr }
}

/// [`PROTOTYPES`]'s address on this thread, for `HotTls::fill`.
pub(crate) fn hot_addr() -> *mut u8 {
    std::ptr::addr_of!(PROTOTYPES) as *mut u8
}

/// `(kind prototype, %TypedArray%.prototype)`, each 0 while unborn.
#[inline(always)]
pub(super) fn chain(kind: u8) -> (usize, usize) {
    let cells = cells();
    let chain = (cells[kind as usize].get(), cells[SHARED].get());
    debug_assert_eq!(
        chain,
        (
            super::kind_prototype(kind).unwrap_or(0),
            super::typed_array_prototype().unwrap_or(0)
        )
    );
    chain
}

/// The realm has published `prototype` for `identity`.
pub(crate) fn note_kind_prototype(
    identity: crate::object::BuiltinConstructorIdentity,
    prototype: usize,
) {
    if let Some(kind) = (0..SHARED).find(|&kind| super::kind_identity(kind as u8) == Some(identity))
    {
        cells()[kind].set(prototype);
    }
}

/// The realm has published `%TypedArray%.prototype`.
pub(crate) fn note_shared_prototype(prototype: usize) {
    cells()[SHARED].set(prototype);
}
