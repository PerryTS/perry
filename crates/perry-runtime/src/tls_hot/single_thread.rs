//! Thread-local declarations on single-threaded WebAssembly.
//!
//! A module built without `atomics` runs exactly one thread, so "this thread's
//! value" is one static at a link-time address: [`HotKey`] reads it directly and
//! the per-thread address cache has nothing to save. The cached form costs a slot
//! lookup at every access and, for every declaration, a resolver, a std accessor
//! and a destructor registration.
//!
//! No value is ever dropped. std's WASI port drops thread-locals from a pthread
//! key's destructor, which runs when a thread exits; a program that ends through
//! `exit` or by returning from `main` runs none, so no destructor ran here with
//! `std::thread_local!` either.

use super::{AccessError, HotKey, HotResolve, SLOT_UNASSIGNED, value_of};
use std::cell::{Cell, UnsafeCell};

/// The storage of a `const`-initialized declaration.
#[doc(hidden)]
#[repr(transparent)]
pub struct StaticCell<T>(T);

// SAFETY: a module without `atomics` cannot run a second thread.
unsafe impl<T> Sync for StaticCell<T> {}

impl<T> StaticCell<T> {
    pub const fn new(value: T) -> Self {
        Self(value)
    }

    #[inline(always)]
    pub fn address(&'static self) -> *mut u8 {
        &self.0 as *const T as *mut u8
    }
}

/// The storage of an expression-form declaration: `None` until the first touch.
#[doc(hidden)]
pub struct LazyStatic<T>(UnsafeCell<Option<T>>);

// SAFETY: as for [`StaticCell`].
unsafe impl<T> Sync for LazyStatic<T> {}

impl<T> LazyStatic<T> {
    pub const EMPTY: Self = Self(UnsafeCell::new(None));

    /// The address of the value, made by `init` on the first touch.
    #[inline(always)]
    pub fn address(&'static self, init: fn() -> T) -> *mut u8 {
        // SAFETY: the only thread there is; the reference ends before `fill`.
        match unsafe { &*self.0.get() } {
            Some(value) => value as *const T as *mut u8,
            None => self.fill(init),
        }
    }

    #[cold]
    #[inline(never)]
    fn fill(&'static self, init: fn() -> T) -> *mut u8 {
        let value = init();
        let slot = self.0.get();
        // SAFETY: no reference into the slot is held across `init`. An `init`
        // that touched its own declaration has filled the slot already; the
        // outer value replaces that one, as in std, and leaks it.
        unsafe {
            // GC_STORE_AUDIT(INIT): a native thread-local value, not a heap slot.
            slot.write(Some(value));
            match &*slot {
                Some(value) => value as *const T as *mut u8,
                None => std::hint::unreachable_unchecked(),
            }
        }
    }
}

/// What `thread_local!` declares in this crate on single-threaded wasm
/// (`single_thread_local.rs`): the part of `std::thread::LocalKey`'s API the
/// runtime uses, over a static.
pub struct LocalKey<T: 'static> {
    address: fn() -> *mut u8,
    _value: std::marker::PhantomData<fn() -> T>,
}

impl<T: 'static> LocalKey<T> {
    /// # Safety
    /// `address` must return the address of an initialized `T` that is never
    /// dropped or moved.
    #[doc(hidden)]
    pub const unsafe fn new(address: fn() -> *mut u8) -> Self {
        Self {
            address,
            _value: std::marker::PhantomData,
        }
    }

    #[inline(always)]
    pub fn with<F, U>(&'static self, f: F) -> U
    where
        F: FnOnce(&T) -> U,
    {
        // SAFETY: `new`'s contract.
        f(unsafe { value_of((self.address)()) })
    }

    /// As [`LocalKey::with`]; it never fails, because no value is destroyed.
    #[inline(always)]
    pub fn try_with<F, U>(&'static self, f: F) -> Result<U, AccessError>
    where
        F: FnOnce(&T) -> U,
    {
        Ok(self.with(f))
    }
}

impl<T: 'static> LocalKey<Cell<T>> {
    #[inline(always)]
    pub fn set(&'static self, value: T) {
        self.with(|cell| cell.set(value))
    }

    #[inline(always)]
    pub fn get(&'static self) -> T
    where
        T: Copy,
    {
        self.with(Cell::get)
    }

    #[inline(always)]
    pub fn replace(&'static self, value: T) -> T {
        self.with(|cell| cell.replace(value))
    }

    #[inline(always)]
    pub fn take(&'static self) -> T
    where
        T: Default,
    {
        self.with(Cell::take)
    }
}

impl<T: 'static, R: HotResolve> HotKey<T, R> {
    /// Borrow the value.
    #[inline(always)]
    pub fn with<F, U>(&'static self, f: F) -> U
    where
        F: FnOnce(&T) -> U,
    {
        f(resolved(R::resolve(SLOT_UNASSIGNED)))
    }

    /// As [`HotKey::with`], but reports a value its resolver cannot reach.
    #[inline(always)]
    pub fn try_with<F, U>(&'static self, f: F) -> Result<U, AccessError>
    where
        F: FnOnce(&T) -> U,
    {
        // SAFETY: `R` is this declaration's resolver (see `value_of`).
        Ok(f(unsafe { value_of(R::resolve(SLOT_UNASSIGNED)?) }))
    }

    /// A handle to this key that does not name its resolver type.
    pub const fn erase(&'static self) -> HotRef<T> {
        HotRef {
            resolve: R::resolve,
            _not_send: std::marker::PhantomData,
        }
    }
}

/// The value behind a declaration's own resolver. A macro-declared one is
/// infallible, so the failure arm exists for hand-written resolvers only.
#[inline(always)]
fn resolved<T: 'static>(cell: Result<*mut u8, AccessError>) -> &'static T {
    match cell {
        // SAFETY: the caller passes the key's own resolver (see `value_of`).
        Ok(value) => unsafe { value_of(value) },
        Err(_) => unreachable_value(),
    }
}

#[cold]
#[inline(never)]
fn unreachable_value() -> ! {
    panic!("cannot access a Perry thread-local")
}

/// A [`HotKey`] with its resolver type erased: every access calls the key's
/// resolver through a function pointer.
pub struct HotRef<T: 'static> {
    resolve: fn(u32) -> Result<*mut u8, AccessError>,
    _not_send: std::marker::PhantomData<*const T>,
}

impl<T: 'static> Clone for HotRef<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T: 'static> Copy for HotRef<T> {}

// SAFETY: as for `HotKey`.
unsafe impl<T: 'static> Sync for HotRef<T> {}

impl<T: 'static> HotRef<T> {
    /// As [`HotKey::with`].
    #[inline(always)]
    pub fn with<F, U>(&self, f: F) -> U
    where
        F: FnOnce(&T) -> U,
    {
        f(resolved((self.resolve)(SLOT_UNASSIGNED)))
    }
}

/// The storage and the resolver of one declaration, as
/// [`crate::__perry_threaded_resolver`] is on a target with threads.
#[doc(hidden)]
#[macro_export]
macro_rules! __perry_single_thread_resolver {
    ($name:ident, $t:ty, const $init:block) => {
        static STORAGE: $crate::tls_hot::StaticCell<$t> = $crate::tls_hot::StaticCell::new($init);
        $crate::__perry_single_thread_resolver! { @impl $name, STORAGE.address() }
    };
    ($name:ident, $t:ty, expr ($init:expr_2021)) => {
        static STORAGE: $crate::tls_hot::LazyStatic<$t> = $crate::tls_hot::LazyStatic::EMPTY;
        $crate::__perry_single_thread_resolver! { @impl $name, STORAGE.address(|| $init) }
    };
    (@impl $name:ident, $address:expr) => {
        impl $crate::tls_hot::HotResolve for $name {
            #[inline(always)]
            fn resolve(_: u32) -> ::core::result::Result<*mut u8, $crate::tls_hot::AccessError> {
                ::core::result::Result::Ok($address)
            }
        }
    };
}
