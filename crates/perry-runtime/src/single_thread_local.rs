//! `thread_local!` on single-threaded WebAssembly: the same syntax over a static
//! ([`crate::tls_hot::LocalKey`]).
//!
//! std's WASI port treats the target as threaded: every declaration links a lazy
//! state machine and a destructor registration that no program there ever uses
//! (`tls_hot::single_thread`). This macro shadows the prelude's in every module
//! declared below it, so a declaration needs no spelling of its own.

macro_rules! thread_local {
    () => {};
    ($(#[$attr:meta])* $vis:vis static $name:ident: $t:ty = const $init:block $(; $($rest:tt)*)?) => {
        $(#[$attr])*
        $vis static $name: $crate::tls_hot::LocalKey<$t> = {
            static STORAGE: $crate::tls_hot::StaticCell<$t> =
                $crate::tls_hot::StaticCell::new($init);
            // SAFETY: the static is initialized and never dropped.
            unsafe { $crate::tls_hot::LocalKey::new(|| STORAGE.address()) }
        };
        $(thread_local! { $($rest)* })?
    };
    ($(#[$attr:meta])* $vis:vis static $name:ident: $t:ty = $init:expr $(; $($rest:tt)*)?) => {
        $(#[$attr])*
        $vis static $name: $crate::tls_hot::LocalKey<$t> = {
            static STORAGE: $crate::tls_hot::LazyStatic<$t> =
                $crate::tls_hot::LazyStatic::EMPTY;
            // SAFETY: `address` initializes the static, which is never dropped.
            unsafe { $crate::tls_hot::LocalKey::new(|| STORAGE.address(|| $init)) }
        };
        $(thread_local! { $($rest)* })?
    };
}
