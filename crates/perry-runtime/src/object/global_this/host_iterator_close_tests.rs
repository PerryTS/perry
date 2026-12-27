//! IteratorClose (ECMA-262 7.4.11) as the host Iterator helpers run it: an
//! iterator without a `return` method completes normally (array iterators
//! have none, so `take`/`some`/`find` closing them must not throw), while a
//! present `return` must produce an Object.

use super::*;

// (A present `return` is invoked through the native host's invocation
// provider, which only a host realm installs; the fixture covers that arm.)
fn iterator_with_return(body: Option<()>) -> f64 {
    assert!(body.is_none());
    crate::value::js_nanbox_pointer(crate::object::js_object_alloc(0, 0) as i64)
}

#[test]
fn closing_an_iterator_without_return_completes_normally() {
    let _scope = RuntimeHandleScope::new();
    let iterator = iterator_with_return(None);
    assert!(
        catching(|| {
            close(iterator, None);
            undefined()
        })
        .is_ok()
    );
}
