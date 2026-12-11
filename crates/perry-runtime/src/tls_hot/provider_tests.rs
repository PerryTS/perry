//! Provider declaration identity and shared-storage regressions (#9791).

/// Model two separately compiled provider copies of one declaration.
/// Merely allocating noncolliding indices is insufficient: both handles
/// must use the same storage and only one initializer/destructor may run.
#[test]
fn provider_copies_share_storage_without_initializing_a_second_value() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static INITIALIZED: AtomicUsize = AtomicUsize::new(0);
    static DROPPED: AtomicUsize = AtomicUsize::new(0);
    struct Probe(std::cell::Cell<u64>);
    impl Probe {
        fn new() -> Self {
            INITIALIZED.fetch_add(1, Ordering::SeqCst);
            Self(std::cell::Cell::new(0))
        }
    }
    impl Drop for Probe {
        fn drop(&mut self) {
            DROPPED.fetch_add(1, Ordering::SeqCst);
        }
    }
    type Storage = super::HotCell<Probe, 1>;
    #[cfg(not(target_os = "android"))]
    thread_local! {
        static FIRST_STORAGE: Storage = Storage::new(Probe::new());
        static SECOND_STORAGE: Storage = Storage::new(Probe::new());
    }
    #[cfg(target_os = "android")]
    static FIRST_STORAGE: crate::tls_os_pool::LocalKey<Storage> =
        crate::tls_os_pool::LocalKey::new(|| Storage::new(Probe::new()));
    #[cfg(target_os = "android")]
    static SECOND_STORAGE: crate::tls_os_pool::LocalKey<Storage> =
        crate::tls_os_pool::LocalKey::new(|| Storage::new(Probe::new()));
    const FIRST_SLOT: super::SlotId = super::SlotId::named("provider-test::shared");
    const SECOND_SLOT: super::SlotId = super::SlotId::named("provider-test::shared");
    enum First {}
    impl super::HotResolve for First {
        fn resolve(idx: u32) -> Result<*mut u8, super::AccessError> {
            FIRST_STORAGE.try_with(|c| {
                c.arm_guard(idx);
                c.value_addr()
            })
        }
    }
    enum Second {}
    impl super::HotResolve for Second {
        fn resolve(idx: u32) -> Result<*mut u8, super::AccessError> {
            SECOND_STORAGE.try_with(|c| {
                c.arm_guard(idx);
                c.value_addr()
            })
        }
    }
    static FIRST: super::HotKey<Probe, First> = super::HotKey::new(FIRST_SLOT);
    static SECOND: super::HotKey<Probe, Second> = super::HotKey::new(SECOND_SLOT);
    // Reverse which provider is touched first, and overlap the threads to
    // exercise independent claim atomics and isolate each thread's value.
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(8));
    let workers: Vec<_> = (0..8)
        .map(|i| {
            let barrier = barrier.clone();
            std::thread::spawn(move || {
                let (first, second) = if i % 2 == 0 {
                    (FIRST.erase(), SECOND.erase())
                } else {
                    (SECOND.erase(), FIRST.erase())
                };
                first.with(|p| p.0.set(i + 100));
                barrier.wait();
                assert_eq!(second.with(|p| p.0.get()), i + 100);
                assert_eq!(
                    first.with(|p| p as *const Probe),
                    second.with(|p| p as *const Probe)
                );
            })
        })
        .collect();
    for worker in workers {
        worker.join().expect("provider probe thread panicked");
    }
    assert_eq!(FIRST.slot_index(), SECOND.slot_index());
    assert!((FIRST.slot_index() as usize) < super::HOT_SLOT_CAPACITY);
    assert_eq!(INITIALIZED.load(Ordering::SeqCst), 8);
    assert_eq!(DROPPED.load(Ordering::SeqCst), 8);
}

/// Function-local declarations can have the same module and identifier;
/// the macro's source coordinates must keep their storage independent.
#[test]
fn same_named_local_declarations_remain_distinct() {
    fn first() -> u32 {
        crate::perry_thread_local! { static LOCAL: std::cell::Cell<u64> = const { std::cell::Cell::new(11) }; }
        assert_eq!(LOCAL.with(|p| p.get()), 11);
        LOCAL.slot_index()
    }
    fn second() -> u32 {
        crate::perry_thread_local! { static LOCAL: std::cell::Cell<u64> = const { std::cell::Cell::new(22) }; }
        assert_eq!(LOCAL.with(|p| p.get()), 22);
        LOCAL.slot_index()
    }
    assert_ne!(first(), second());
}

/// The expression form runs its initialiser in Perry code over `const` std
/// storage ([`super::LazySlot`]): once per thread, dropped once at teardown,
/// and an initialiser that touches its own declaration is overwritten by the
/// outer value at the same address, as std's lazy storage does.
#[test]
fn expression_form_initialises_once_per_thread_and_drops_every_value() {
    use std::cell::Cell;
    use std::sync::atomic::{AtomicUsize, Ordering};
    static MADE: AtomicUsize = AtomicUsize::new(0);
    static DROPPED: AtomicUsize = AtomicUsize::new(0);
    struct Probe(Cell<u64>);
    impl Drop for Probe {
        fn drop(&mut self) {
            DROPPED.fetch_add(1, Ordering::SeqCst);
        }
    }
    fn make(value: u64) -> Probe {
        MADE.fetch_add(1, Ordering::SeqCst);
        Probe(Cell::new(value))
    }
    crate::perry_thread_local! {
        static PLAIN: Probe = make(7);
    }
    for round in 1..=2 {
        std::thread::spawn(|| {
            PLAIN.with(|p| p.0.set(p.0.get() + 1));
            PLAIN.with(|p| assert_eq!(p.0.get(), 8));
        })
        .join()
        .unwrap();
        assert_eq!(MADE.load(Ordering::SeqCst), round);
        assert_eq!(DROPPED.load(Ordering::SeqCst), round);
    }

    thread_local! {
        static DEPTH: Cell<u64> = const { Cell::new(0) };
        static INNER: Cell<usize> = const { Cell::new(0) };
    }
    fn nested() -> Probe {
        let depth = DEPTH.replace(DEPTH.get() + 1);
        if depth == 0 {
            NESTED.with(|p| INNER.set(p as *const Probe as usize));
        }
        make(depth)
    }
    crate::perry_thread_local! {
        static NESTED: Probe = nested();
    }
    std::thread::spawn(|| {
        NESTED.with(|p| {
            assert_eq!(p.0.get(), 0, "the outer value wins");
            assert_eq!(p as *const Probe as usize, INNER.get());
        });
    })
    .join()
    .unwrap();
    assert_eq!(MADE.load(Ordering::SeqCst), 4);
    assert_eq!(DROPPED.load(Ordering::SeqCst), 4);
}
