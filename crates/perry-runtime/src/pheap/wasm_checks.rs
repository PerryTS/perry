//! The page heap and its stack scan on wasm32, run inside a linked module.
//!
//! This crate's own test target does not build for wasm32, and what is checked
//! here depends on the link: the linear memory other code grows too, and the
//! linker's stack bounds. `examples/pheap_wasm.rs` runs the checks alone; an
//! archive built with `wasm-image-selftest` runs them at program start. Under
//! `PHEAP_SABOTAGE=nostack` and `=remembered` one of them must fail (the
//! example's caller asserts it).

use super::scan::{self, Form};
use super::{REGION_BYTES as REGION, heap, is_cell_start};
use crate::arena::{map_paged, paged_span, unmap_paged};
use core::arch::wasm32::{memory_grow, memory_size};
use core::hint::black_box;

const WASM_PAGE: usize = 1 << 16;

fn zero(a: usize, len: usize) -> bool {
    (a..a + len)
        .step_by(8)
        .all(|p| unsafe { *(p as *const u64) } == 0)
}

fn fill(a: usize, len: usize, byte: u8) {
    unsafe { core::ptr::write_bytes(a as *mut u8, byte, len) };
}

/// Regions are aligned and zeroed whatever else grew the memory in between,
/// and freed ones are used again before the memory grows.
fn regions_beside_another_user() {
    let first = map_paged(1);
    let other = memory_grow(0, 1) * WASM_PAGE;
    fill(other, WASM_PAGE, 0xAB);
    let run = map_paged(3);
    for (base, n) in [(first, 1), (run, 3)] {
        assert!(base != 0 && base % REGION == 0);
        assert!(zero(base, n * REGION));
        assert_eq!(paged_span(base + n * REGION - 1), Some((base, n)));
    }
    assert!(run > other);
    assert_eq!(paged_span(other), None);
    fill(run, 3 * REGION, 0xCD);
    unmap_paged(run, 3);
    assert_eq!(paged_span(run), None);
    let pages = memory_size(0);
    let (one, two) = (map_paged(1), map_paged(2));
    assert_eq!((one, two), (run, run + REGION));
    assert!(zero(run, 3 * REGION));
    assert_eq!(memory_size(0), pages);
    assert!((other..other + WASM_PAGE).all(|p| unsafe { *(p as *const u8) } == 0xAB));
    // More than the address space holds is refused, not wrapped.
    assert_eq!(map_paged(2047), 0);
    for (base, n) in [(first, 1), (one, 1), (two, 2)] {
        unmap_paged(base, n);
    }
}

fn string(tag: usize) -> usize {
    let text = format!("a string of the wasm page heap checks, {tag:08}");
    crate::string::js_string_from_bytes(text.as_ptr(), text.len() as u32) as usize
}

/// Is the object at `address` (behind its header) allocated?
fn allocated(address: usize) -> bool {
    is_cell_start(address - crate::gc::GC_HEADER_SIZE)
}

fn forms(word: u64, cell: usize) -> Vec<Form> {
    let mut seen = Vec::new();
    scan::named(word, &mut |c, form| {
        if c.header as usize + crate::gc::GC_HEADER_SIZE == cell {
            seen.push(form);
        }
    });
    seen
}

/// Two raw words as a Rust struct on the stack holds them, 4 bytes each.
#[repr(C, align(8))]
struct Pair(*const u8, *const u8);

/// Every form a word of the linear stack can have, and the scan reads them
/// where they lie.
fn words_of_the_linear_stack() {
    let cell = string(1);
    let raw = cell as u64;
    assert_eq!(forms(crate::value::STRING_TAG | raw, cell), [Form::Boxed]);
    assert_eq!(forms(raw, cell), [Form::Start]);
    assert_eq!(forms(raw << 32, cell), [Form::Start]);
    assert_eq!(forms(raw << 32 | 7, cell), [Form::Start]);
    assert_eq!(forms(raw + 8, cell), [Form::Interior]);
    // The address of a field, computed on the value with its tag in place.
    let field = crate::value::STRING_TAG | raw + 8;
    assert_eq!(forms(field, cell), [Form::Interior]);
    let biased = raw - perry_abi::RECEIVER_HANDLE_FLOOR as u64;
    assert_eq!(forms(biased, cell), [Form::Bias]);
    let pair = Pair(8 as *const u8, cell as *const u8);
    let at = black_box(&raw const pair) as usize;
    let (low, top) = super::os::stack_bounds();
    assert!(low <= at && at < top, "{low:#x} <= {at:#x} < {top:#x}");
    let mut read = false;
    scan::from_entry(|| {
        scan::for_each_word(&mut |word, place| {
            read |= place == at && forms(word, cell) == [Form::Start];
        })
    });
    assert!(read || scan::sabotage() & scan::NOSTACK != 0);
    black_box(&pair);
}

/// Hold a new cell in one word of the linear stack only (its address plus
/// `offset`, under `tag`), collect, and say whether the cell is still there.
#[inline(never)]
fn lives_through(collect: fn(), tag: u64, offset: usize) -> bool {
    let held = [tag | (string(2) + offset) as u64];
    black_box(&held);
    collect();
    allocated(black_box(&held)[0] as u32 as usize - offset)
}

/// Run `f` with a scan that reads no stack word.
fn without_stack<R>(f: impl FnOnce() -> R) -> R {
    let before = scan::set_sabotage(scan::sabotage() | scan::NOSTACK);
    let result = f();
    scan::set_sabotage(before);
    result
}

fn full() {
    crate::gc::js_gc_collect();
}

fn young() {
    crate::gc::gc_collect_minor();
}

/// Red under `PHEAP_SABOTAGE=nostack`.
fn a_cell_only_the_stack_names_is_kept() {
    for collect in [full, young] {
        for (tag, offset) in [
            (0, 0),
            (crate::value::STRING_TAG, 0),
            (crate::value::STRING_TAG, 8),
        ] {
            assert!(
                !without_stack(|| lives_through(collect, tag, offset)),
                "nothing was freed"
            );
            assert!(
                lives_through(collect, tag, offset),
                "the scan missed a stack word"
            );
        }
    }
}

/// A runtime frame's locals are out of the scan's sight: whatever this function
/// allocates, no collection starts (R-COMPILED-POINT); the first one starts at
/// a point of compiled code, here its refill.
fn an_allocation_only_owes_a_collection() {
    assert!(!scan::any_point());
    without_stack(|| {
        let cell = string(3);
        let before = heap().youngs + heap().fulls;
        // Far past every trigger, in one runtime function.
        let text = vec![b'x'; 4000];
        for _ in 0..50_000 {
            black_box(crate::string::js_string_from_bytes(text.as_ptr(), 4000));
        }
        assert_eq!(heap().youngs + heap().fulls, before);
        assert!(allocated(cell));
        crate::gc::compiled_allocation_point();
        assert!(heap().youngs + heap().fulls > before);
        assert!(!allocated(cell));
    });
}

/// A handle scope keeps its cell, and a store into an old cell its young one
/// (red under `PHEAP_SABOTAGE=remembered`).
fn handles_and_remembered_stores() {
    without_stack(|| {
        let scope = crate::gc::RuntimeHandleScope::new();
        let array = scope.root_raw_mut_ptr(crate::array::js_array_alloc(8));
        full();
        young();
        young();
        let header = |a: usize| (a - crate::gc::GC_HEADER_SIZE) as *mut u8;
        array.with_mut_ptr::<crate::array::ArrayHeader, _>(|parent| {
            assert!(super::is_old(header(parent as usize)));
        });
        let child = string(4);
        let value = f64::from_bits(crate::value::STRING_TAG | child as u64);
        array.with_mut_ptr(|parent| crate::array::js_array_push_f64(parent, value));
        young();
        assert!(allocated(child), "an old cell's young child was freed");
    });
}

/// Every kind of handle keeps its cell through a full, also after its stack grew, and
/// a scope that ends gives its cells up. (The handle
/// stack exists only here: on other targets the stack scan finds these words.)
fn handles_live_as_long_as_their_scope() {
    use crate::gc::RuntimeHandleScope as Scope;
    use crate::value::STRING_TAG;
    let gone = without_stack(|| {
        let outer = Scope::new();
        let cells: Vec<usize> = (10..15).map(string).collect();
        let word = |i: usize| STRING_TAG | cells[i] as u64;
        let float = outer.root_nanbox_f64(f64::from_bits(word(0)));
        let bits = outer.root_nanbox_u64(word(1));
        let raw = outer.root_raw_mut_ptr(cells[2] as *mut u8);
        let text = outer.root_string_ptr(cells[3] as *const crate::StringHeader);
        let slice = outer.root_nanbox_u64_slice_iter(&[word(4)]);
        let dropped = string(15);
        {
            let inner = Scope::new();
            inner.root_nanbox_u64(STRING_TAG | dropped as u64);
            // Past the stack's first allocation.
            for i in 0..100_000 {
                inner.root_nanbox_f64(i as f64);
            }
            full();
            assert!(allocated(dropped), "a handle of the inner scope");
            assert!(cells.iter().all(|&cell| allocated(cell)), "outer handles");
        }
        full();
        assert!(cells.iter().all(|&cell| allocated(cell)), "outer handles");
        assert_eq!(float.get_nanbox_f64().to_bits(), word(0));
        assert_eq!(bits.get_nanbox_u64(), word(1));
        raw.with_mut_ptr(|p: *mut u8| assert_eq!(p as usize, cells[2]));
        text.with_const_ptr(|p: *const crate::StringHeader| assert_eq!(p as usize, cells[3]));
        assert_eq!(slice.collect::<Vec<_>>(), [word(4)]);
        assert!(!allocated(dropped), "the scope was dropped");
        cells
    });
    without_stack(full);
    assert!(
        gone.iter().all(|&cell| !allocated(cell)),
        "no scope is left"
    );
}

/// The memory stops growing when the live set does.
/// Under `PHEAP_POISON` too, once the quarantine is full.
fn garbage_is_reused() {
    super::set_quarantine_limit(256);
    let round = || {
        for i in 0..20_000 {
            black_box(string(i));
        }
        full();
    };
    for _ in 0..4 {
        round();
    }
    let pages = memory_size(0);
    for _ in 0..40 {
        round();
    }
    assert_eq!(memory_size(0), pages);
}

extern "C" fn both_live(
    callee: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    text: f64,
) -> f64 {
    let live = allocated(callee as usize) && allocated(text.to_bits() as u32 as usize);
    f64::from(u8::from(live))
}

/// A call of a native function value collects before it enters the body: that
/// has no poll of its own, and a runtime loop over it no other point. The
/// callee and the operands live in wasm locals of the dispatcher, which keeps
/// them in handles meanwhile (red under `PHEAP_SABOTAGE=nohandles`). Needs the
/// object part of the runtime, so it runs after the program's installers, and not
/// in a program that links no objects.
pub fn a_native_callee_is_called_after_what_is_owed() {
    if crate::object_value_doors::IS_CALLABLE.get().is_none() {
        return;
    }
    without_stack(|| {
        let callee = crate::closure::js_closure_alloc(crate::fn_info!(both_live, 1), 0);
        let dead = string(5);
        let text = f64::from_bits(crate::value::STRING_TAG | string(6) as u64);
        crate::gc::test_owe_full_to_safepoint();
        let kept =
            crate::closure::js_closure_call1(callee, crate::closure::JsThis::UNDEFINED, text);
        assert!(!allocated(dead), "the call did not collect");
        assert_eq!(kept, 1.0, "the callee or its operand was freed");
    });
    eprintln!("perry wasm page heap: ok a_native_callee_is_called_after_what_is_owed");
}

/// Run every check on this thread; a failed assertion aborts the program.
pub fn run_all() {
    crate::gc::ensure_gc_initialized();
    let checks: [(&str, fn()); 7] = [
        ("regions_beside_another_user", regions_beside_another_user),
        ("words_of_the_linear_stack", words_of_the_linear_stack),
        (
            "a_cell_only_the_stack_names_is_kept",
            a_cell_only_the_stack_names_is_kept,
        ),
        (
            "an_allocation_only_owes_a_collection",
            an_allocation_only_owes_a_collection,
        ),
        (
            "handles_and_remembered_stores",
            handles_and_remembered_stores,
        ),
        (
            "handles_live_as_long_as_their_scope",
            handles_live_as_long_as_their_scope,
        ),
        ("garbage_is_reused", garbage_is_reused),
    ];
    for (name, check) in checks {
        check();
        eprintln!("perry wasm page heap: ok {name}");
    }
    eprintln!(
        "perry wasm page heap: {} checks passed, {} young and {} full collections, memory {} KiB, regions {} KiB",
        checks.len(),
        heap().youngs,
        heap().fulls,
        memory_size(0) * 64,
        super::committed_bytes() >> 10
    );
}
