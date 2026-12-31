//! Rule NP-3 for the objects of `gc_malloc`: compiled code may keep a receiver only as its
//! pointer less `perry_abi::RECEIVER_HANDLE_FLOOR`. Promises under async hooks, native
//! handles, large strings and large closures are receivers too.

use super::super::*;
use crate::pheap::scan::{self, NOBIAS};

const FLOOR: usize = perry_abi::RECEIVER_HANDLE_FLOOR;
const MASK: usize = 0xA5A5_0000_0000_0000;

/// `gc()` while the only word `disguised ^ mask` is in r12 (`in_register`) or in this frame.
#[unsafe(naked)]
extern "C" fn collect_holding(disguised: usize, mask: usize, in_register: usize) {
    core::arch::naked_asm!(
        "push r12",
        "sub rsp, 16",
        "xor rdi, rsi",
        "xor r12d, r12d",
        "mov qword ptr [rsp], r12",
        "test rdx, rdx",
        "je 2f",
        "mov r12, rdi",
        "jmp 3f",
        "2:",
        "mov qword ptr [rsp], rdi",
        "3:",
        "xor edi, edi",
        "call {collect}",
        "mov qword ptr [rsp], 0",
        "add rsp, 16",
        "pop r12",
        "ret",
        collect = sym js_gc_collect,
    )
}

/// The biased pointer of a new malloc object, disguised.
#[inline(never)]
fn malloc_object() -> usize {
    let user = gc_malloc(64, GC_TYPE_STRING);
    unsafe { std::ptr::write_bytes(user, 0, 64) };
    assert!(gc_malloc_header_is_tracked(unsafe {
        header_from_user_ptr(user)
    }));
    (user as usize - FLOOR) ^ MASK
}
/// Overwrite the dead stack below the caller.
#[inline(never)]
fn wipe() {
    let mut pad = [0usize; 4096];
    for word in pad.iter_mut() {
        unsafe { core::ptr::write_volatile(word, 0) };
    }
    std::hint::black_box(&pad);
}
fn on_a_thread<R: Send + 'static>(run: impl FnOnce() -> R + Send + 'static) -> R {
    let run = move || {
        gc_init();
        scan::test_force_scan();
        run()
    };
    let thread = std::thread::Builder::new().stack_size(16 << 20);
    thread.spawn(run).unwrap().join().unwrap()
}

/// Does a malloc object outlive a `gc()` that finds only its biased pointer, or nothing?
fn outlives(held: bool, in_register: bool, sabotage: u16) -> bool {
    on_a_thread(move || {
        scan::set_sabotage(scan::sabotage() | sabotage);
        let d = malloc_object();
        wipe();
        let before = scan::stats().collections;
        collect_holding(if held { d } else { MASK }, MASK, in_register as usize);
        assert!(scan::stats().collections > before, "premise: a scan");
        gc_malloc_header_is_local(((d ^ MASK) + FLOOR - GC_HEADER_SIZE) as *const GcHeader)
    })
}

#[test]
fn a_biased_receiver_keeps_a_malloc_object() {
    for in_register in [true, false] {
        assert!(outlives(true, in_register, 0), "register: {in_register}");
        assert!(!outlives(false, in_register, 0), "nothing names it");
        assert!(!outlives(true, in_register, NOBIAS), "nobias");
    }
}

/// The two addresses of a raw word may lie in two heaps: the cell one of them names hides no
/// malloc object the other names. The registry gets a header inside a large cell, which
/// nothing reads.
#[test]
fn a_cell_does_not_hide_the_malloc_object_a_word_names_too() {
    let named = |biased_malloc: bool, sabotage: u16| {
        on_a_thread(move || {
            let cell = crate::arena::arena_alloc_gc(4 * FLOOR, 8, GC_TYPE_STRING) as usize;
            let (word, malloc) = if biased_malloc {
                (cell + 4096, cell + 4096 + FLOOR)
            } else {
                (cell - FLOOR, cell - FLOOR)
            };
            MALLOC_STATE.with(|s| {
                let mut s = s.borrow_mut();
                super::super::malloc::ensure_set_built(&mut s);
                assert!(s.set.insert(malloc - GC_HEADER_SIZE));
            });
            scan::set_sabotage(scan::sabotage() | sabotage);
            let mut starts = Vec::new();
            noroots::held_word_starts(word as u64, &mut |start| starts.push(start));
            MALLOC_STATE.with(|s| s.borrow_mut().set.remove(&(malloc - GC_HEADER_SIZE)));
            (starts.contains(&cell), starts.contains(&malloc))
        })
    };
    assert_eq!(named(true, 0), (true, true), "a cell raw, an object biased");
    assert_eq!(
        named(false, 0),
        (true, true),
        "an object raw, a cell biased"
    );
    assert_eq!(named(true, NOBIAS), (true, false), "nobias");
    assert_eq!(named(false, NOBIAS), (false, true), "nobias");
}
