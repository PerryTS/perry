//! A CommonJS module whose body throws (Node's `Module._load`): the load's
//! entry leaves `require.cache`, the record leaves its parent's `children`,
//! and the next `require` runs the body again. What the first run handed out
//! keeps its own record and exports.
//!
//! A run after the first calls the factory the wrapper registered, never the
//! module's `<init>`: what stands at module scope is evaluated once. A
//! module without a factory (an ES module, a body emitted at module scope)
//! repeats its first error, and so does an `import`, as Node's ES module
//! loader does for the job it keeps. Everything here runs after a throw or
//! a deletion; a first load that completes never enters this file.

use super::path_registry::PathModuleRequireError;
use super::*;

/// Leave the module boundary of a body that threw `error` and forget the
/// CommonJS records it had published. The error, to throw on.
#[cold]
#[inline(never)]
pub(super) fn leave_failed_body(
    boundary: u64,
    error: crate::exception::Caught,
) -> crate::exception::Caught {
    let scope = crate::gc::RuntimeHandleScope::new();
    let error = error.root(&scope);
    // Rooted before the registry lets go of them.
    let mut records = crate::gc::RootedSlice::new();
    let published: Vec<_> = MODULE_PATH_REGISTRY
        .with(|r| r.unfinished_publications(boundary))
        .into_iter()
        .map(|(path, record)| {
            (
                path,
                scope
                    .root_nanbox_f64(f64::from_bits(record))
                    .held(&mut records),
            )
        })
        .collect();
    MODULE_PATH_REGISTRY.with(|r| r.finish_module_boundary(boundary, Some(error.caught())));
    for (path, record) in &published {
        forget(path, record.get_nanbox_f64());
    }
    error.caught()
}

/// A `require` of `key`, whose last run threw `error`: run it again.
#[cold]
#[inline(never)]
pub(super) fn retry(
    key: &str,
    error: crate::exception::Caught,
) -> Result<Option<u64>, PathModuleRequireError> {
    let factory = MODULE_PATH_REGISTRY.with(|r| r.factory(key));
    let Some(factory) = factory.map(f64::from_bits).filter(|f| is_closure_value(*f)) else {
        return Err(PathModuleRequireError::Initializer(error));
    };
    rerun(key, factory).map_err(PathModuleRequireError::Initializer)?;
    MODULE_PATH_REGISTRY.with(|r| r.require_with(key, &run_path_initializer))
}

/// Run the body of `key` again through its factory: after a throw, or after
/// its entry left `require.cache`.
#[cold]
#[inline(never)]
pub(super) fn rerun(key: &str, factory: f64) -> Result<(), crate::exception::Caught> {
    let scope = crate::gc::RuntimeHandleScope::new();
    let factory = scope.root_nanbox_f64(factory);
    let before = MODULE_PATH_REGISTRY.with(|r| r.begin_rerun(key));
    let exports = before
        .as_ref()
        .and_then(|b| b.exports)
        .map(|bits| scope.root_nanbox_f64(f64::from_bits(bits)));
    let boundary = MODULE_PATH_REGISTRY.with(|r| r.begin_module_boundary());
    let outcome = crate::exception::catch_thrown(|| {
        crate::closure::js_closure_call0(
            crate::value::js_nanbox_get_pointer(factory.get_nanbox_f64()) as *const ClosureHeader,
            crate::closure::plain_call_receiver(),
        )
    });
    let outcome = match outcome {
        Ok(_) => {
            MODULE_PATH_REGISTRY.with(|r| r.finish_module_boundary(boundary, None));
            Ok(())
        }
        Err(error) => Err(leave_failed_body(boundary, error)),
    };
    if let Some(mut before) = before {
        before.exports = exports.map(|e| e.get_nanbox_f64().to_bits());
        MODULE_PATH_REGISTRY.with(|r| r.end_rerun(key, before, outcome.err()));
    }
    outcome
}

/// `delete Module._cache[path]`, whatever the entry holds, and take `record`
/// out of its parent's `children`.
fn forget(path: &str, record: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let record = scope.root_nanbox_f64(record);
    // The cache first: its first read allocates, and `key` is a raw pointer.
    let cache = scope.root_nanbox_f64(crate::object::module_cjs_cache_value());
    let key = js_string_from_bytes(path.as_ptr(), path.len() as u32);
    // The general delete: a key that leaves and comes back is the last one
    // again, as in Node.
    crate::object::js_object_delete_field(object_ptr(cache.get_nanbox_f64()), key);
    let Some(parent) = cjs_record_field(record.get_nanbox_f64(), "parent") else {
        return;
    };
    let Some(children) = cjs_record_field(parent, "children") else {
        return;
    };
    let value = JSValue::from_bits(children.to_bits());
    if !value.is_pointer()
        || !unsafe {
            crate::value::addr_class::try_read_gc_header(value.as_pointer::<u8>() as usize)
        }
        .is_some_and(|header| crate::gc_type_is_array!(header.obj_type))
    {
        return;
    }
    let children = value.as_pointer::<u8>() as *mut crate::array::ArrayHeader;
    let index = crate::array::js_array_indexOf_jsvalue(children, record.get_nanbox_f64(), 0.0, 0);
    if index >= 0 {
        let mut kept = std::ptr::null_mut();
        crate::array::js_array_splice(children, index as i32, 1, std::ptr::null(), 0, &mut kept);
    }
}
