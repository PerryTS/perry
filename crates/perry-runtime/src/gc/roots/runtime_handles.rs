use super::*;

#[cfg(target_arch = "wasm32")]
mod rooted_args;
#[cfg(not(target_arch = "wasm32"))]
#[path = "runtime_handles/rooted_args_native.rs"]
mod rooted_args;
#[cfg(target_arch = "wasm32")]
#[path = "runtime_handles/scoped_wasm.rs"]
mod scoped;
#[cfg(not(target_arch = "wasm32"))]
#[path = "runtime_handles/scoped_native.rs"]
mod scoped;
#[cfg(not(any(target_os = "android", target_env = "ohos")))]
mod stack;
#[cfg(any(target_os = "android", target_env = "ohos"))]
#[path = "runtime_handles/stack_os_tls.rs"]
mod stack;
#[cfg(test)]
mod tests;
pub(crate) use rooted_args::RootedArgs;
#[cfg(all(test, target_arch = "wasm32"))]
pub(crate) use rooted_args::sabotage::RawArgsSabotage;
pub use scoped::{
    HeldBuffer, NewTargetSave, PinnedValue, PinnedValues, RootedSlice, RuntimeHandle,
    RuntimeHandleScope,
};
use stack::{RuntimeHandleStack, StackRef};

struct RuntimeHandleStackHotGuard;

impl Drop for RuntimeHandleStackHotGuard {
    fn drop(&mut self) {
        crate::tls_hot::unpublish_runtime_handle_stack();
        #[cfg(not(any(target_os = "android", target_env = "ohos")))]
        RUNTIME_HANDLE_STACK.with(RuntimeHandleStack::release);
    }
}

thread_local! {
    /// This stays a raw `thread_local!` as the initialization fallback for its
    /// named `HotTls` slot. Going through `perry_thread_local!` here would call
    /// `hot()` while `HotTls::fill` is still resolving this address (#9183).
    static RUNTIME_HANDLE_STACK: RuntimeHandleStack = const { RuntimeHandleStack::new() };
    /// Unpublishes the cache at teardown. Native TLS registers this owner
    /// before allocation and releases the manual buffer here; OS-backed TLS keeps
    /// the original Vec owner in RUNTIME_HANDLE_STACK instead.
    static RUNTIME_HANDLE_STACK_HOT_GUARD: RuntimeHandleStackHotGuard = const { RuntimeHandleStackHotGuard };
}

/// Resolve this thread's runtime-handle stack without entering `HotTls`.
/// Called once by `tls_hot::fill`, and by handle operations only until the
/// Darwin direct-TSD cache has been published.
#[inline(always)]
pub(crate) fn runtime_handle_stack_hot_addr() -> *mut u8 {
    let addr = RUNTIME_HANDLE_STACK.with(|stack| stack as *const _ as *mut u8);
    RUNTIME_HANDLE_STACK_HOT_GUARD.with(|_| {});
    addr
}

/// Resolve this thread's transient-handle metadata, without initializing HOT.
///
/// On Apple aarch64 the steady-state path reads the address from an already
/// published `HotTls`. During `HotTls::fill` (and on every other target) it
/// uses the ordinary thread-local directly, so opening a handle scope cannot
/// recursively initialize the cache (#9183).
#[inline(always)]
#[cfg(not(any(target_os = "android", target_env = "ohos")))]
fn runtime_handle_stack() -> StackRef {
    if let Some(hot) = crate::tls_hot::hot_if_published() {
        let stack = hot.runtime_handle_stack.get();
        if !stack.is_null() {
            // SAFETY: fill publishes this thread's non-dropping metadata.
            // The buffer owner clears it before freeing the allocation.
            return unsafe { &*(stack as *const RuntimeHandleStack) };
        }
    }
    runtime_handle_stack_cold()
}

/// Fallback arm of [`runtime_handle_stack`]: the raw `thread_local!` lookup,
/// reached before this thread's `HotTls` is published, from inside
/// `HotTls::fill`, and always on targets without the published shortcut.
/// On targets with an expensive TLS resolver it is `#[inline(never)]` on
/// purpose, not just `#[cold]`.
///
/// `RuntimeHandleScope::new()` is called from dozens of arms throughout the
/// runtime, many of them small and gated behind a cheap guard deep inside an
/// otherwise hot function (`js_object_get_field_by_name`'s `.size`-key arm is
/// one: see its own `RuntimeHandleScope::new()` call site, guarded on the key
/// bytes equalling `"size"`, with a comment already defending against making
/// the SCOPE unconditional). `crate::tls_hot`'s #7469 note explains why that
/// defense is not enough on its own: a `thread_local!` address resolution is
/// `readnone` from the optimizer's point of view — it has no observable side
/// effect — so once the fallback arm above is visible to the inliner at such a
/// call site, LLVM can (and does) hoist JUST that address computation out of
/// every surrounding guard and run it unconditionally, regardless of how
/// deeply the Rust-level scope construction is gated. Measured: on an `o[k]`
/// loop over a two-property plain object (never touching a `.size` key or a
/// Proxy), this fallback's `_tlv_get_addr` call sat directly in
/// `js_object_get_field_by_name`'s prologue. Keeping this arm opaque to the
/// inliner is what lets the FAST (published) arm above stay `#[inline(always)]`
/// without dragging the raw TLS call along with it at every call site.
// Linux resolves this const-initialized, non-dropping TLS cell at a fixed
// offset. Inline that address calculation into the scope owner instead of
// calling an outlined fallback on every resume. Darwin keeps the opaque
// fallback so its expensive TLV lookup cannot escape caller guards.
#[cfg_attr(target_os = "linux", inline(always))]
#[cfg_attr(not(target_os = "linux"), inline(never))]
#[cfg_attr(not(target_os = "linux"), cold)]
#[cfg(not(any(target_os = "android", target_env = "ohos")))]
fn runtime_handle_stack_cold() -> StackRef {
    RUNTIME_HANDLE_STACK.with(|stack| {
        // SAFETY: the metadata is const-initialized and has no Drop. Its
        // cells remain valid throughout thread teardown. Cell is !Sync, so
        // scopes and handles carrying this reference cannot leave the thread.
        unsafe { &*(stack as *const RuntimeHandleStack) }
    })
}

// Rust's Android/HarmonyOS OS-TLS backend frees the metadata even when T has no Drop.
// Keep the original scoped lookup there; a token never borrows TLS storage
// across a callback or a later destructor.
#[cfg(any(target_os = "android", target_env = "ohos"))]
#[inline(always)]
fn runtime_handle_stack() -> StackRef {
    StackRef::new()
}

/// The handle stack's height: what a handler scope reads on entry
/// (`js_eh_handle_height`) and its landing pad restores.
#[inline]
pub(crate) fn runtime_handle_stack_len() -> usize {
    runtime_handle_stack().len()
}

/// The value of the NaN-box handle at `index`, if it is one.
pub(crate) fn runtime_handle_nanbox(index: usize) -> Option<f64> {
    match runtime_handle_stack().get(index) {
        Some(RuntimeHandleSlot::Nanbox(bits)) => Some(f64::from_bits(bits)),
        _ => None,
    }
}

/// Landing pad: drop the handles of every frame the throw abandoned (their
/// scopes' drops never run). `height` is what the catching activation read
/// when it entered its handler scope; every handle above it was pushed after
/// that point, by a frame the throw left, because a compiled frame owns no
/// handles across its own code (a compiled `new` keeps a `new.target` save
/// only for the duration of its call). Never grows the stack (`truncate`
/// semantics).
///
/// The abandoned range may hold `new.target` saves; the oldest one holds the
/// value the cell had before the first abandoned call replaced it, and the
/// cell gets it back.
pub(crate) fn runtime_handle_stack_restore_to(height: usize) {
    let stack = runtime_handle_stack();
    let oldest_new_target = (height..stack.len()).find_map(|index| match stack.get(index) {
        Some(RuntimeHandleSlot::NewTargetSave(bits)) => Some(bits),
        _ => None,
    });
    if let Some(bits) = oldest_new_target {
        crate::object::new_target_restore_after_throw(bits);
    }
    if crate::exception::marks::eh_check_enabled() && height > stack.len() {
        eprintln!(
            "perry: FATAL: PERRY_EH_CHECK: a landing pad restores the runtime-handle stack to \
             height {height}, above its top {}: the catching frame's saved height is stale",
            stack.len()
        );
        std::process::abort();
    }
    stack.truncate(height);
    crate::builtins::retire_inspect_runs(height);
    crate::builtins::retire_inspect_settings(height);
}

/// Save the displaced `new.target` value `previous_bits` for the duration of
/// a compiled `new` (`js_new_target_enter`).
#[inline]
pub(crate) fn new_target_save_push(previous_bits: u64) {
    let slot = RuntimeHandleSlot::NewTargetSave(previous_bits);
    runtime_handle_stack().push(slot);
}

/// End the innermost save (a compiled `new` after its call returned): pop it
/// and answer the displaced value as the collector last rewrote it.
#[inline]
pub(crate) fn new_target_save_pop_top() -> Option<u64> {
    let stack = runtime_handle_stack();
    let index = stack.len().checked_sub(1)?;
    let Some(RuntimeHandleSlot::NewTargetSave(bits)) = stack.get(index) else {
        return None;
    };
    stack.truncate(index);
    Some(bits)
}

#[cold]
#[optimize(size)]
#[inline(never)]
fn handle_used_after_scope() -> ! {
    panic!("runtime handle used after its scope was dropped");
}

#[cold]
#[optimize(size)]
#[inline(never)]
fn handle_kind_mismatch(expected: &str) -> ! {
    panic!("runtime handle kind mismatch: expected {expected}");
}

/// Rooted storage on the handle stack itself, for values whose count is known
/// only at run time and that are read back by index (`runtime_handle_nanbox`,
/// `RuntimeHandleScope::ffi_nanbox_handle`). Dropping it removes its entries
/// and everything pushed after them.
pub(crate) struct StackRoots {
    base: usize,
}

impl StackRoots {
    #[inline]
    pub(crate) fn new() -> Self {
        Self {
            base: runtime_handle_stack().len(),
        }
    }

    /// The index of the first entry pushed through this owner.
    #[inline]
    pub(crate) fn base(&self) -> usize {
        self.base
    }

    #[inline]
    pub(crate) fn push_nanbox_u64(&self, bits: u64) -> usize {
        runtime_handle_stack().push(RuntimeHandleSlot::Nanbox(bits))
    }
}

impl Drop for StackRoots {
    #[inline]
    fn drop(&mut self) {
        let stack = runtime_handle_stack();
        if stack.len() > self.base {
            stack.truncate(self.base);
        }
    }
}

fn visit_runtime_handle_slot(stack: StackRef, index: usize, visitor: &mut RuntimeRootVisitor<'_>) {
    let Some(slot) = stack.get(index) else {
        return;
    };
    #[cfg(not(target_arch = "wasm32"))]
    if crate::pheap::scan::handles_dropped()
        && matches!(
            slot,
            RuntimeHandleSlot::HandleVec(_) | RuntimeHandleSlot::HandleCells(..)
        )
    {
        return;
    }
    // A handle is a word a native frame would keep on its stack, so it is read
    // as the stack scan reads one: boxed, or raw in any form.
    #[cfg(target_arch = "wasm32")]
    {
        let word = match slot {
            RuntimeHandleSlot::Nanbox(bits) | RuntimeHandleSlot::NewTargetSave(bits) => bits,
            // SAFETY: the cell outlives the scope that holds the entry.
            RuntimeHandleSlot::NanboxCell(address) => unsafe { (address as *const u64).read() },
            RuntimeHandleSlot::RawPointer(address)
            | RuntimeHandleSlot::RawString(address)
            | RuntimeHandleSlot::RawBigInt(address) => address as u64,
        };
        visitor.visit_held_word(word);
    }
    #[cfg(not(target_arch = "wasm32"))]
    visit_native_handle_slot(stack, index, slot, visitor);
}

#[cfg(not(target_arch = "wasm32"))]
#[inline(always)]
fn visit_native_handle_slot(
    stack: StackRef,
    index: usize,
    mut slot: RuntimeHandleSlot,
    visitor: &mut RuntimeRootVisitor<'_>,
) {
    let rewritten = match &mut slot {
        RuntimeHandleSlot::Nanbox(bits) => visitor.visit_nanbox_u64_slot(bits),
        RuntimeHandleSlot::NewTargetSave(bits) => {
            #[cfg(test)]
            if crate::native_payload::callback_sabotage("new_target_bridge_trace") {
                return;
            }
            visitor.visit_nanbox_u64_slot(bits)
        }
        #[cfg(target_arch = "wasm32")]
        RuntimeHandleSlot::NanboxCell(address) => unsafe {
            visitor.visit_nanbox_u64_slot(&mut *(*address as *mut u64))
        },
        RuntimeHandleSlot::RawPointer(addr) => visitor.visit_tagged_usize_slot(addr, POINTER_TAG),
        #[cfg(target_arch = "wasm32")]
        RuntimeHandleSlot::RawString(addr) => visitor.visit_tagged_usize_slot(addr, STRING_TAG),
        #[cfg(target_arch = "wasm32")]
        RuntimeHandleSlot::RawBigInt(addr) => visitor.visit_tagged_usize_slot(addr, BIGINT_TAG),
        RuntimeHandleSlot::Vacant => false,
        RuntimeHandleSlot::HandleVec(address) => {
            scoped::visit_rooted_cells(*address, visitor);
            false
        }
        RuntimeHandleSlot::HandleCells(address, len) => {
            scoped::visit_held_cells(*address, *len, visitor);
            false
        }
    };
    if rewritten {
        stack.set(index, slot);
    }
}

pub(crate) fn scan_runtime_handle_roots_mut(visitor: &mut RuntimeRootVisitor<'_>) {
    #[cfg(target_arch = "wasm32")]
    if crate::pheap::scan::sabotage() & crate::pheap::scan::NOHANDLES != 0 {
        return;
    }
    let stack = runtime_handle_stack();
    for index in 0..stack.len() {
        visit_runtime_handle_slot(stack, index, visitor);
    }
    #[cfg(any(test, target_arch = "wasm32"))]
    super::held_list::visit(visitor);
    #[cfg(all(any(test, feature = "gc-test-hooks"), not(target_arch = "wasm32")))]
    scoped::live_words::visit(visitor);
}

/// Every word a live handle of this thread holds, for `pheap::audit::held`;
/// the address of the list itself.
#[cfg(feature = "pheap-audit")]
pub(crate) fn audit_visit_live_handles(f: &mut dyn FnMut(u64)) -> usize {
    scoped::live_words::each(f)
}

#[derive(Default)]
pub(crate) struct RuntimeHandleRootScanState {
    cursor: usize,
}

pub(crate) fn new_runtime_handle_root_scan_state() -> Box<dyn Any> {
    Box::<RuntimeHandleRootScanState>::default()
}

pub(crate) fn scan_runtime_handle_roots_mut_step(
    visitor: &mut RuntimeRootVisitor<'_>,
    state: &mut dyn Any,
    remaining: &mut usize,
) -> bool {
    let state = state
        .downcast_mut::<RuntimeHandleRootScanState>()
        .expect("runtime handle root scanner state type");
    #[cfg(target_arch = "wasm32")]
    if crate::pheap::scan::sabotage() & crate::pheap::scan::NOHANDLES != 0 {
        return true;
    }
    let stack = runtime_handle_stack();
    while *remaining > 0 && state.cursor < stack.len() {
        visit_runtime_handle_slot(stack, state.cursor, visitor);
        state.cursor += 1;
        *remaining -= 1;
    }
    let done = state.cursor >= stack.len();
    #[cfg(any(test, target_arch = "wasm32"))]
    if done {
        super::held_list::visit(visitor);
    }
    #[cfg(all(any(test, feature = "gc-test-hooks"), not(target_arch = "wasm32")))]
    if done {
        scoped::live_words::visit(visitor);
    }
    done
}

// ---------------------------------------------------------------------------
// FFI transient roots (#8082).
// ---------------------------------------------------------------------------
//
// Extern surface over the transient-handle stack for ext crates (perry-ffi
// consumers). Their handle-struct side tables are rewritten by registered
// mutable-root scanners, but a SNAPSHOT of those tables held in a Rust local
// across a JS callback is a copy the collector cannot see — the #8082 forced
// gate faulted on exactly that shape in the http server's pending-request
// pump. These entry points let FFI code park such copies in slots the
// existing runtime-handle scanner marks AND rewrites, then re-read the
// post-collection values. Scopes must strictly nest: `enter` snapshots the
// depth, `exit` truncates back to it. A throw that abandons the scope's frame
// is restored by the catching landing pad (`runtime_handle_stack_restore_to`).

#[unsafe(no_mangle)]
pub extern "C" fn js_ffi_root_scope_enter() -> usize {
    runtime_handle_stack().len()
}

/// Root a raw heap ADDRESS (e.g. an `i64` closure pointer from an ext
/// listener table). Returns the slot index for [`js_ffi_root_get_heap_addr`].
#[unsafe(no_mangle)]
pub extern "C" fn js_ffi_root_push_heap_addr(addr: u64) -> usize {
    let slot = RuntimeHandleSlot::RawPointer(addr as usize);
    runtime_handle_stack().push(slot)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_ffi_root_get_heap_addr(index: usize) -> u64 {
    match runtime_handle_stack().get(index) {
        Some(RuntimeHandleSlot::RawPointer(addr)) => addr as u64,
        _ => 0,
    }
}

/// Root a NaN-boxed VALUE (string/buffer/object handed to callbacks).
#[unsafe(no_mangle)]
pub extern "C" fn js_ffi_root_push_nanbox(bits: u64) -> usize {
    let slot = RuntimeHandleSlot::Nanbox(bits);
    runtime_handle_stack().push(slot)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_ffi_root_get_nanbox(index: usize) -> u64 {
    match runtime_handle_stack().get(index) {
        Some(RuntimeHandleSlot::Nanbox(bits)) => bits,
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_ffi_root_scope_exit(base: usize) {
    runtime_handle_stack().truncate(base);
}
