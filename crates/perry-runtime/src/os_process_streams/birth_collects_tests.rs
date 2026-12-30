//! The birth of `process.stdin`, `process.stdout` and `process.stderr` allocates, so it can
//! collect, and the root scanner of the three streams borrows their slots. A birth that ran while
//! its slot was borrowed ended the program with "RefCell already borrowed".

use super::{js_process_stderr, js_process_stdin, js_process_stdout};
use crate::pheap::scan::test_every_birth_collects;

/// On a thread of its own: the slots are per thread, and here every stream is unborn.
fn birth_with_collections(stream: extern "C" fn() -> f64) {
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(move || {
            crate::gc::gc_init();
            // Only a thread that scans its stack collects inside an allocation.
            crate::pheap::scan::test_force_scan();
            let before = test_every_birth_collects(true);
            let born = stream();
            let after = test_every_birth_collects(false);
            assert!(after > before, "premise: the birth collected");
            crate::gc::js_gc_collect();
            assert_eq!(born.to_bits(), stream().to_bits(), "one stream per slot");
            let cell = (born.to_bits() & crate::value::POINTER_MASK) as usize;
            assert!(
                crate::gc::cell_generation(cell).is_some(),
                "the slot keeps the stream alive"
            );
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn stdin_is_born_while_every_allocation_collects() {
    birth_with_collections(js_process_stdin);
}

#[test]
fn stdout_is_born_while_every_allocation_collects() {
    birth_with_collections(js_process_stdout);
}

#[test]
fn stderr_is_born_while_every_allocation_collects() {
    birth_with_collections(js_process_stderr);
}
