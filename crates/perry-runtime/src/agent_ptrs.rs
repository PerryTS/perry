//! Per-agent runtime pointers that generated code reads WITHOUT a call.
//!
//! Some runtime state is per agent (per thread) and read on hot emitted paths.
//! This block is the one place such pointers live, at fixed slots, so emitted
//! code can load one directly: the shape directory (slot 0), the realm global
//! as the global binding object (slot 1 after phase A, the last slot once the
//! realm is complete), the stack limit (2), the class value directory (3) and
//! the intrinsic prototypes and namespaces (4..).
//!
//! * ELF executables (Linux, Android; x86-64 and aarch64): an `initialexec`
//!   thread-local access to [`PERRY_AGENT_PTRS`] — `mov %fs:off` (or
//!   `mrs tpidr_el0` + a GOT offset) and one load, no call;
//! * Apple aarch64: the pthread TSD fast path generated code already uses
//!   (`HotTls`, `perry-codegen/src/expr/hot_tls.rs`), whose appended
//!   `agent_ptrs` field holds this block's address — Mach-O has no
//!   initial-exec model, so a direct thread-local access would be a TLV thunk
//!   call;
//! * Windows x86-64: the native TLS sequence spelled out — `gs:[0x58]`
//!   indexed by the image's `_tls_index`, plus [`PERRY_AGENT_PTRS`]'s offset
//!   in the image's TLS block, published below as `PERRY_AGENT_PTRS_SECREL`;
//! * every other target, and any ELF image that can be `dlopen`ed (a dylib or
//!   staticlib output, where initial-exec TLS may not fit the static TLS
//!   block): the runtime accessor call.
//!
//! A slot holding null means "not published yet" and emitted code takes the
//! accessor call, which publishes it. A slot is only ever written by its own
//! agent, and cleared before the state it points into is freed.

use std::cell::Cell;

/// Slot 0: the address of this agent's ordinary shape-directory mirror.
pub use crate::codegen_abi::AGENT_PTR_SHAPE_DIR;
/// Slots in the block. **Must equal `AGENT_PTR_SLOTS` in
/// `perry-codegen/src/expr/agent_ptr.rs`** (the emitted global's type).
pub use crate::codegen_abi::AGENT_PTR_SLOTS;
/// Slot 2: this agent's stack limit (`stack_guard`, #10812).
pub use crate::codegen_abi::AGENT_PTR_STACK_LIMIT;
/// Slot 1 and the last slot: the realm global as the global binding object.
pub use crate::codegen_abi::{AGENT_PTR_GLOBAL_CORE, AGENT_PTR_GLOBAL_WHOLE};

#[repr(C)]
pub struct AgentPtrs([Cell<*const u8>; AGENT_PTR_SLOTS]);

crate::cteval!(pure);
/// The per-agent block. Exported under a stable name for generated code;
/// `#[thread_local]` (not `thread_local!`) because generated code must be able
/// to name the TLS symbol itself. Const-initialised and without drop glue, so
/// no destructor is registered and a late read during teardown sees null.
///
/// Not exported on Windows: MSVC targets cannot export TLS across images, so
/// rustc emits a thread-local shim for the static under the same symbol name
/// and a `#[unsafe(no_mangle)]` static fails to build ("symbol `PERRY_AGENT_PTRS` is
/// already defined"). Only ELF executables name it
/// (`perry-codegen/src/expr/agent_ptr.rs`); Windows x86-64 reaches it through
/// `PERRY_AGENT_PTRS_SECREL` instead (below).
#[cfg_attr(not(windows), unsafe(no_mangle))]
#[thread_local]
pub static PERRY_AGENT_PTRS: AgentPtrs = AgentPtrs({
    let mut slots = [const { Cell::new(std::ptr::null()) }; AGENT_PTR_SLOTS];
    // The shape-directory slot is never null: until this agent publishes its
    // own mirror it names the shared empty directory, so the generic-read
    // miss front reads it without a null test.
    slots[AGENT_PTR_SHAPE_DIR] =
        Cell::new(std::ptr::addr_of!(crate::object::shapes::PERRY_EMPTY_SHAPE_DIR) as *const u8);
    // The intrinsic slots (prototypes and namespaces) are never null either:
    // until the realm is sealed they name the pristine stand-in, whose layout
    // word is 0.
    let mut family = 0;
    while family < crate::codegen_abi::INTRINSIC_FAMILIES {
        slots[AGENT_PTR_INTRINSIC_PROTO + family] =
            Cell::new(std::ptr::addr_of!(PERRY_PRISTINE_PROTO) as *const u8);
        family += 1;
    }
    slots
});

/// Slots `AGENT_PTR_INTRINSIC_PROTO + k`: this agent's intrinsic prototype of
/// builtin family `k` (object model step 3, §3.6). Emitted code reads the
/// layout word at `+4` of the object a slot names; the shadow bit there is
/// `Pristine(k)` (`object::builtin_proto`).
pub use crate::codegen_abi::AGENT_PTR_INTRINSIC_PROTO;

/// The stand-in a family slot names before the realm is sealed: a header
/// whose layout word is 0 (unshadowed). Nothing can have written an
/// intrinsic before it exists. Exported for emitted code that reads the
/// block through a path that may be unavailable (Apple's TSD fast path).
#[unsafe(no_mangle)]
pub static PERRY_PRISTINE_PROTO: [u64; 3] = [0; 3];

/// The stand-in a namespace slot names once its namespace can no longer carry
/// the fact in its own word (a holder whose layout word cannot take the
/// shadow bit): a header whose layout word is shadowed, so every guarded
/// site takes its generic arm for the rest of the agent's life.
#[unsafe(no_mangle)]
pub static PERRY_PATCHED_INTRINSIC: [u64; 3] = [
    (crate::object::layout_desc::LAYOUT_SHADOW_BIT as u64 | 0x8000_0000) << 32,
    0,
    0,
];

/// Point intrinsic slot `family` at [`PERRY_PATCHED_INTRINSIC`] (never undone).
pub(crate) fn publish_patched_intrinsic(family: usize) {
    block().0[AGENT_PTR_INTRINSIC_PROTO + family]
        .set(std::ptr::addr_of!(PERRY_PATCHED_INTRINSIC) as *const u8);
}

/// The host realm the slots named has ended: every intrinsic slot names the
/// pristine stand-in again (as before the realm was sealed) and the global
/// binding slots are cleared. The next realm publishes its own.
#[cfg(feature = "native-host-objects")]
pub(crate) fn forget_realm_slots() {
    for family in 0..crate::codegen_abi::INTRINSIC_FAMILIES {
        block().0[AGENT_PTR_INTRINSIC_PROTO + family]
            .set(std::ptr::addr_of!(PERRY_PRISTINE_PROTO) as *const u8);
    }
    block().0[AGENT_PTR_GLOBAL_CORE].set(std::ptr::null());
    block().0[AGENT_PTR_GLOBAL_WHOLE].set(std::ptr::null());
}

/// This agent's intrinsic prototype of `family` (the stand-in until sealed).
#[inline(always)]
pub(crate) fn intrinsic_proto(family: usize) -> *const crate::object::ObjectHeader {
    block().0[AGENT_PTR_INTRINSIC_PROTO + family].get() as *const crate::object::ObjectHeader
}

/// Publish this agent's intrinsic prototype of `family` (`seal_realm`).
pub(crate) fn publish_intrinsic_proto(family: usize, obj: *const crate::object::ObjectHeader) {
    block().0[AGENT_PTR_INTRINSIC_PROTO + family].set(obj as *const u8);
}

/// The accessor for targets whose emitted code cannot read the block inline:
/// the object family `family`'s slot names. A leaf: one TLS read.
#[unsafe(no_mangle)]
pub extern "C" fn perry_intrinsic_proto(family: u32) -> *const u8 {
    let family = (family as usize).min(crate::codegen_abi::INTRINSIC_FAMILIES - 1);
    block().0[AGENT_PTR_INTRINSIC_PROTO + family].get()
}

/// Publish this agent's realm global as its global binding object: in
/// [`AGENT_PTR_GLOBAL_CORE`] once phase A has bound the core names, in
/// [`AGENT_PTR_GLOBAL_WHOLE`] once every declared slot is bound
/// (`object::global_this::fetch_globals`). A compiled read of a declared data
/// global loads the name's declared slot from the object the slot names
/// (DYNP2 step 5 rule 1).
pub(crate) fn publish_global_binding(whole: bool, global: *const crate::object::ObjectHeader) {
    let slot = if whole {
        AGENT_PTR_GLOBAL_WHOLE
    } else {
        AGENT_PTR_GLOBAL_CORE
    };
    block().0[slot].set(global as *const u8);
}

/// Rewrite the global binding slots when a collection moves the realm global
/// (it is promoted at the first minor collection): a slot that kept the old
/// address would read the from-space copy's slots.
fn scan_global_binding_roots_mut(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    for slot in [AGENT_PTR_GLOBAL_CORE, AGENT_PTR_GLOBAL_WHOLE] {
        let cell = &block().0[slot];
        let mut addr = cell.get() as usize;
        if addr == 0 {
            continue;
        }
        if visitor.visit_usize_slot(&mut addr) {
            // GC_STORE_AUDIT(ROOT): the collector's own root rewrite of a
            // registered slot, inside a root scan with the mutator stopped.
            cell.set(addr as *const u8);
        }
    }
}

/// The registered root scanner of the intrinsic slots: a moving collection
/// rewrites each slot that names a relocated prototype or namespace holder
/// (the stand-ins are not heap objects and are skipped), and the global
/// binding slots.
pub fn scan_intrinsic_proto_roots_mut(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    scan_global_binding_roots_mut(visitor);
    let standin = std::ptr::addr_of!(PERRY_PRISTINE_PROTO) as usize;
    let patched = std::ptr::addr_of!(PERRY_PATCHED_INTRINSIC) as usize;
    for family in 0..crate::codegen_abi::INTRINSIC_FAMILIES {
        let cell = &block().0[AGENT_PTR_INTRINSIC_PROTO + family];
        let mut addr = cell.get() as usize;
        if addr == 0 || addr == standin || addr == patched {
            continue;
        }
        if visitor.visit_usize_slot(&mut addr) {
            // GC_STORE_AUDIT(ROOT): the collector's own root rewrite of a
            // registered slot, inside a root scan with the mutator stopped.
            cell.set(addr as *const u8);
        }
    }
}

// Windows x86-64: `PERRY_AGENT_PTRS`'s section-relative offset in this image's
// TLS block (`.tls$`), as a 4-byte constant under a stable name. The static
// itself cannot be exported there (above), but `sym` names it under whatever
// symbol rustc gave it, and `.secrel32` is exactly the relocation rustc's own
// access to it uses (`mov _tls_index; mov gs:[0x58]; mov [..+idx*8];
// sym@SECREL32`). Generated code performs that same sequence with this
// constant, so it reads the block without a call
// (`perry-codegen/src/expr/agent_ptr.rs`, `AgentPtrAccess::WindowsTeb`).
#[cfg(all(windows, target_arch = "x86_64"))]
core::arch::global_asm!(
    ".section .rdata,\"dr\"",
    ".globl PERRY_AGENT_PTRS_SECREL",
    ".p2align 2",
    "PERRY_AGENT_PTRS_SECREL:",
    ".secrel32 {agent_ptrs}",
    ".text",
    agent_ptrs = sym PERRY_AGENT_PTRS,
);

/// Publish (or clear, with null) one of this agent's pointers.
#[inline]
pub(crate) fn publish(slot: usize, ptr: *const u8) {
    block().0[slot].set(ptr);
}

/// Read one of this agent's pointers.
#[inline]
pub(crate) fn read(slot: usize) -> *const u8 {
    block().0[slot].get()
}

/// THIS thread's block, for the runtime's own reads and writes: on Darwin
/// through the published `HotTls::agent_ptrs` address instead of a
/// `_tlv_get_addr` call ([`crate::native_tls_addr`]).
#[inline(always)]
fn block() -> &'static AgentPtrs {
    let addr = crate::native_tls_addr!(PERRY_AGENT_PTRS, AgentPtrs, |hot| hot.agent_ptrs.get());
    // SAFETY: this thread's const-initialised, non-dropping block (or the
    // cache's copy of its address), valid for the thread's life.
    unsafe { &*addr }
}

/// This thread's block address, for `HotTls::agent_ptrs`.
#[inline]
pub(crate) fn hot_addr() -> *mut u8 {
    &PERRY_AGENT_PTRS as *const AgentPtrs as *mut u8
}

/// The address of this agent's ordinary shape-directory mirror
/// (`ShapeSlab::ordinary_dir_addr`), published into slot
/// [`AGENT_PTR_SHAPE_DIR`]. A generic read site passes it to its GC-leaf miss
/// front (`read_confirm::js_object_get_field_ic_front`) so the front reads no
/// thread-local; this is the accessor for targets where emitted code cannot
/// read the block inline. The slab also publishes the slot whenever it
/// publishes its directory, so the inline reads see it once any shape exists
/// on this agent. The address is stable for the thread's life, so the slot is
/// never cleared; the mirror it names is. A leaf: one TLS read and one store.
#[unsafe(no_mangle)]
pub extern "C" fn perry_shape_dir_cell() -> *const u8 {
    let dir = crate::object::shapes::ordinary_dir_addr();
    publish(AGENT_PTR_SHAPE_DIR, dir);
    dir
}

/// The accessor of slot [`AGENT_PTR_SPREADS`](crate::codegen_abi::AGENT_PTR_SPREADS)
/// for targets where emitted code cannot read the block inline.
#[unsafe(no_mangle)]
pub extern "C" fn perry_spreads_cell() -> *const u8 {
    read(crate::codegen_abi::AGENT_PTR_SPREADS)
}

/// This agent's spread table lives at `table` from now on.
pub(crate) fn publish_spreads(table: *const u8) {
    publish(crate::codegen_abi::AGENT_PTR_SPREADS, table);
}
