//! `Atomics` read-modify-write operations from real threads over one shared
//! store, for every element width, at a non-zero byte offset.

use super::*;
use crate::typedarray_hook_slots::{KIND_BIGINT64 as BI, KIND_BIGUINT64 as BU};

type Rmw = extern "C" fn(*const ClosureHeader, crate::closure::JsThis, f64, f64, f64) -> f64;

const KINDS: [u8; 8] = [
    KIND_INT8,
    KIND_UINT8,
    KIND_INT16,
    KIND_UINT16,
    KIND_INT32,
    KIND_UINT32,
    BI,
    BU,
];
const THREADS: usize = 4;
const BYTE_OFFSET: usize = 8;
const SLOT: f64 = 1.0;

fn this() -> crate::closure::JsThis {
    crate::closure::JsThis::from_f64(f64::from_bits(crate::value::TAG_UNDEFINED))
}

fn mask(kind: u8) -> u64 {
    match elem_size_for_kind(kind) {
        8 => u64::MAX,
        n => (1u64 << (n * 8)) - 1,
    }
}

fn num(kind: u8, n: i64) -> f64 {
    if bigint_integer_kind(kind) {
        f64::from_bits(JSValue::bigint_ptr(crate::bigint_hooks::js_bigint_from_i64(n)).bits())
    } else {
        n as f64
    }
}

fn bits(kind: u8, value: f64) -> u64 {
    if bigint_integer_kind(kind) {
        bigint_limb0(value)
    } else {
        (value as i64 as u64) & mask(kind)
    }
}

fn rmw(f: Rmw, view: f64, kind: u8, n: i64) -> u64 {
    bits(kind, f(std::ptr::null(), this(), view, SLOT, num(kind, n)))
}

fn cas(view: f64, kind: u8, expected: i64, replacement: i64) -> u64 {
    bits(
        kind,
        js_atomics_compare_exchange(
            std::ptr::null(),
            this(),
            view,
            SLOT,
            num(kind, expected),
            num(kind, replacement),
        ),
    )
}

fn load(view: f64, kind: u8) -> u64 {
    bits(kind, js_atomics_load(std::ptr::null(), this(), view, SLOT))
}

/// A view over the shared store on the calling agent.
fn view_on(block: usize, kind: u8) -> f64 {
    crate::gc::gc_init();
    let owner = crate::shared_sab::wrap_shared_sab(block);
    let count = 3.0;
    let ta = crate::typedarray_view::js_typed_array_view(
        kind as i32,
        crate::value::js_nanbox_pointer(owner as i64),
        BYTE_OFFSET as f64,
        count,
    );
    crate::value::js_nanbox_pointer(ta as i64)
}

fn new_block() -> usize {
    crate::gc::gc_init();
    let sab = crate::shared_sab::alloc_shared_sab(64) as usize;
    crate::shared_sab::shared_store_owner(sab).expect("shared store")
}

/// Run `body(thread index, view)` on `THREADS` agents sharing one store, then
/// return the main agent's view of it.
fn run_threads(kind: u8, body: impl Fn(usize, f64) + Send + Sync + 'static) -> f64 {
    let block = new_block();
    let body = std::sync::Arc::new(body);
    let handles: Vec<_> = (0..THREADS)
        .map(|t| {
            let body = body.clone();
            std::thread::spawn(move || body(t, view_on(block, kind)))
        })
        .collect();
    for handle in handles {
        handle.join().expect("worker panicked");
    }
    view_on(block, kind)
}

#[test]
fn add_and_sub_lose_no_update() {
    const N: i64 = 3000;
    for kind in KINDS {
        let add = run_threads(kind, move |_, view| {
            for _ in 0..N {
                rmw(js_atomics_add, view, kind, 1);
            }
        });
        assert_eq!(
            load(add, kind),
            (THREADS as u64 * N as u64) & mask(kind),
            "add {kind}"
        );
        let sub = run_threads(kind, move |_, view| {
            for _ in 0..N {
                rmw(js_atomics_sub, view, kind, 1);
            }
        });
        let expected = (THREADS as u64 * N as u64).wrapping_neg() & mask(kind);
        assert_eq!(load(sub, kind), expected, "sub {kind}");
    }
}

/// Each thread owns one bit; the value an operation returns shows whether any
/// other thread's write-back erased or resurrected that bit.
#[test]
fn and_or_xor_lose_no_update() {
    const N: usize = 3000;
    for kind in KINDS {
        let all = |t: usize| 1u64 << t;
        let violations = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let v = violations.clone();
        run_threads(kind, move |t, view| {
            let bit = all(t);
            for _ in 0..N {
                let before = rmw(js_atomics_or, view, kind, bit as i64);
                let cleared = rmw(js_atomics_and, view, kind, (mask(kind) ^ bit) as i64);
                let flipped = rmw(js_atomics_xor, view, kind, bit as i64);
                let flipped_back = rmw(js_atomics_xor, view, kind, bit as i64);
                let wrong = (before & bit != 0) as usize
                    + (cleared & bit == 0) as usize
                    + (flipped & bit != 0) as usize
                    + (flipped_back & bit == 0) as usize;
                v.fetch_add(wrong, std::sync::atomic::Ordering::Relaxed);
            }
        });
        assert_eq!(
            violations.load(std::sync::atomic::Ordering::Relaxed),
            0,
            "{kind}"
        );
    }
}

#[test]
fn compare_exchange_loop_loses_no_update() {
    const N: i64 = 2000;
    for kind in KINDS {
        let view = run_threads(kind, move |_, view| {
            for _ in 0..N {
                loop {
                    let seen = load(view, kind);
                    let next = (seen + 1) & mask(kind);
                    if cas(view, kind, seen as i64, next as i64) == seen {
                        break;
                    }
                }
            }
        });
        assert_eq!(
            load(view, kind),
            (THREADS as u64 * N as u64) & mask(kind),
            "{kind}"
        );
    }
}

/// A lock built on `acquire` guards a plain, non-atomic counter.
fn guarded_counter(kind: u8, acquire: fn(f64, u8)) {
    const N: usize = 2000;
    let counter = std::sync::Arc::new(std::cell::UnsafeCell::new(0u64));
    struct Shared(std::sync::Arc<std::cell::UnsafeCell<u64>>);
    unsafe impl Send for Shared {}
    unsafe impl Sync for Shared {}
    let shared = std::sync::Arc::new(Shared(counter.clone()));
    run_threads(kind, move |_, view| {
        for _ in 0..N {
            acquire(view, kind);
            unsafe {
                let p = shared.0.get();
                p.write_volatile(p.read_volatile() + 1);
            }
            js_atomics_store(std::ptr::null(), this(), view, SLOT, num(kind, 0));
        }
    });
    assert_eq!(unsafe { *counter.get() }, (THREADS * N) as u64, "{kind}");
}

#[test]
fn exchange_spin_lock_excludes() {
    for kind in KINDS {
        guarded_counter(kind, |view, kind| {
            while rmw(js_atomics_exchange, view, kind, 1) != 0 {
                std::hint::spin_loop();
            }
        });
    }
}

#[test]
fn compare_exchange_spin_lock_excludes() {
    for kind in KINDS {
        guarded_counter(kind, |view, kind| {
            while cas(view, kind, 0, 1) != 0 {
                std::hint::spin_loop();
            }
        });
    }
}

#[test]
fn single_thread_results_match_node() {
    let _lock = crate::gc::global_side_table_test_lock();
    crate::gc::gc_init();
    let call = |f: Rmw, view: f64, i: f64, v: f64| f(std::ptr::null(), this(), view, i, v);
    let alloc = |kind: u8| {
        crate::value::js_nanbox_pointer(crate::typedarray::typed_array_alloc(kind, 4) as i64)
    };
    let slot = |view: f64, i: i32| {
        crate::typedarray::js_typed_array_get(
            JSValue::from_bits(view.to_bits()).as_pointer::<TypedArrayHeader>(),
            i,
        )
    };

    let i32a = alloc(KIND_INT32);
    assert_eq!(
        call(js_atomics_store, i32a, 0.0, f64::INFINITY),
        f64::INFINITY
    );
    assert_eq!(slot(i32a, 0), 0.0);
    assert_eq!(call(js_atomics_store, i32a, 0.0, 1e20), 1e20);
    assert_eq!(slot(i32a, 0), 1_661_992_960.0);
    let i8a = alloc(KIND_INT8);
    assert_eq!(call(js_atomics_store, i8a, 0.0, 300.0), 300.0);
    assert_eq!(slot(i8a, 0), 44.0);
    assert_eq!(call(js_atomics_add, i8a, 1.0, 200.0), 0.0);
    assert_eq!(call(js_atomics_add, i8a, 1.0, 200.0), -56.0);
    assert_eq!(slot(i8a, 1), -112.0);
    let u8a = alloc(KIND_UINT8);
    assert_eq!(call(js_atomics_store, u8a, 0.0, -1.9), -1.0);
    assert_eq!(slot(u8a, 0), 255.0);
    let u32a = alloc(KIND_UINT32);
    assert_eq!(
        call(js_atomics_store, u32a, 0.0, 4_294_967_301.5),
        4_294_967_301.0
    );
    assert_eq!(slot(u32a, 0), 5.0);
    assert_eq!(call(js_atomics_add, u32a, 1.0, -1.0), 0.0);
    assert_eq!(slot(u32a, 1), 4_294_967_295.0);

    // An expected value outside the element's range is compared modulo 2^bits.
    let cmp = |view: f64, i: f64, e: f64, r: f64| {
        js_atomics_compare_exchange(std::ptr::null(), this(), view, i, e, r)
    };
    assert_eq!(cmp(u8a, 3.0, 256.0, 5.0), 0.0);
    assert_eq!(slot(u8a, 3), 5.0);
    assert_eq!(cmp(u8a, 3.0, 5.9, 9.0), 5.0);
    assert_eq!(slot(u8a, 3), 9.0);
    assert_eq!(call(js_atomics_store, i8a, 3.0, -1.0), -1.0);
    assert_eq!(cmp(i8a, 3.0, 255.0, 7.0), -1.0);
    assert_eq!(slot(i8a, 3), 7.0);

    // A narrow view's bitwise results are the element's sign.
    let i16a = alloc(KIND_INT16);
    assert_eq!(call(js_atomics_or, i16a, 0.0, 0x18000 as f64), 0.0);
    assert_eq!(slot(i16a, 0), -32768.0);
    assert_eq!(call(js_atomics_xor, i16a, 0.0, 65535.0), -32768.0);
    assert_eq!(slot(i16a, 0), 32767.0);

    let bu = alloc(BU);
    let big = |n: i64| num(BU, n);
    assert_eq!(
        bigint_limb0(call(js_atomics_store, bu, 0.0, big(-1))),
        u64::MAX
    );
    assert_eq!(
        bigint_limb0(call(js_atomics_add, bu, 0.0, big(2))),
        u64::MAX
    );
    assert_eq!(
        bigint_limb0(crate::typedarray::js_typed_array_get(
            JSValue::from_bits(bu.to_bits()).as_pointer::<TypedArrayHeader>(),
            0
        )),
        1
    );
}
