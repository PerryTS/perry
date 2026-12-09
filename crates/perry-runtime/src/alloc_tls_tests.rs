//! A Perry runtime copy keeps its allocator's thread state to itself (Apple).
//!
//! Every Perry image that carries a runtime (an executable, an agent dylib or framework, a
//! staticlib in a native host) links its own mimalloc. mimalloc v3 kept each thread's default
//! and cached theap in the fixed Darwin TSD slots 108 and 109, which every image of the
//! process shares: the copy that initialized second overwrote slot 108 of the thread that
//! loaded it, and the first copy then allocated from a heap its own page map does not own
//! (Feather: "ShapeId space exhausted" in the host after an agent framework was dlopen'ed).
//! The vendored mimalloc (`third_party/libmimalloc-sys/VENDORED.md`) keeps them in TSD keys
//! the copy creates itself. This test pins that no fixed slot is written: on a fresh thread,
//! after the global allocator served it, slots 108 and 109 are still empty.

/// The TSD slots mimalloc v3 used as process-fixed thread-heap slots on Apple.
const FIXED_SLOTS: [libc::pthread_key_t; 2] = [108, 109];

#[test]
fn allocator_thread_heap_is_not_in_a_process_fixed_tsd_slot() {
    let seen = std::thread::spawn(|| {
        // Allocation, growth and release through the `#[global_allocator]` (mimalloc).
        let mut grown: Vec<u64> = Vec::with_capacity(4);
        for i in 0..10_000u64 {
            grown.push(i);
        }
        let boxed = Box::new([7u8; 512]);
        std::hint::black_box((&grown, &boxed));
        drop(boxed);
        assert_eq!(grown.iter().sum::<u64>(), 10_000 * 9_999 / 2);
        FIXED_SLOTS.map(|slot| unsafe { libc::pthread_getspecific(slot) } as usize)
    })
    .join()
    .expect("allocating thread");
    for (slot, value) in FIXED_SLOTS.iter().zip(seen) {
        assert_eq!(
            value, 0,
            "TSD slot {slot} holds {value:#x}: this runtime's allocator keeps its thread heap in a \
             slot every image of the process shares, so a second Perry runtime in the process \
             takes it over"
        );
    }
}
