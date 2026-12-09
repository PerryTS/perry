//! Host-owned fixed storage and detach metadata, carried by actual byte owners.
//! No address-keyed JS state: the managed owner's footer holds all native custody.
use super::{backing::Backing, BufferHeader};
use std::{cell::Cell, ffi::c_void};

pub type Release = unsafe extern "C" fn(*mut c_void);
pub type DetachedObserver = unsafe extern "C" fn(*mut u8);
crate::perry_thread_local! {
    static DETACHED_OBSERVER: Cell<Option<DetachedObserver>> = const { Cell::new(None) };
}

// Public ArrayBuffers include main's real AB alias over a Uint8Array owner.
fn owner_of(array_buffer: usize) -> Option<usize> {
    if !crate::gc::host_active()
        || crate::gc::host_header(array_buffer).is_none()
        || !super::is_array_buffer(array_buffer)
    {
        return None;
    }
    let owner = unsafe { super::store::owner(array_buffer) };
    if crate::gc::host_header(owner).is_none() || !super::is_foreign_backed_buffer(owner) {
        return None;
    }
    Some(owner)
}
pub(crate) fn has_detach_key(array_buffer: usize) -> bool {
    owner_of(array_buffer).is_some_and(super::header::native_detach_key_present)
}
unsafe fn units<'a>(data: *const u16, length: u64) -> Option<&'a [u16]> {
    let length = usize::try_from(length).ok()?;
    if length > isize::MAX as usize / 2 {
        return None;
    }
    if length == 0 {
        return Some(&[]);
    }
    if data.is_null() || (data as usize) % 2 != 0 {
        return None;
    }
    Some(std::slice::from_raw_parts(data, length))
}
pub(super) fn span_length(data: *mut u8, length: u64) -> Option<u32> {
    let length = i32::try_from(length).ok()? as u32;
    if length != 0 && (data.is_null() || data as usize % 8 != 0) {
        return None;
    }
    Some(length)
}

/// Success consumes exactly one stable host storage reference; failure none.
/// The release function may run during finalization (or on a transfer recipient)
/// and must not execute JS or allocate managed objects.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_array_buffer_external_new_v1(
    data: *mut u8,
    length: u64,
    opaque: *mut c_void,
    release: Option<Release>,
) -> *mut BufferHeader {
    let Some(release) = release else {
        return std::ptr::null_mut();
    };
    let Some(length) = span_length(data, length) else {
        return std::ptr::null_mut();
    };
    if !crate::gc::host_active() {
        return std::ptr::null_mut();
    }
    super::header::alloc_backing(
        crate::gc::GC_TYPE_BUFFER_ARRAY_BUFFER,
        Backing::external(data, length, opaque, release),
        length,
    )
}

/// Replace storage without changing the ArrayBuffer identity, aliases or key.
/// No borrowed pointer/byte lease may survive this operation. Rejecting active
/// leases preserves their stronger lifetime guarantee without retiring raw slots.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_array_buffer_adopt_storage_v1(
    array_buffer: *mut u8,
    data: *mut u8,
    length: u64,
    opaque: *mut c_void,
    release: Option<Release>,
) -> u32 {
    let Some(release) = release else {
        return 0;
    };
    let Some(length) = span_length(data, length) else {
        return 0;
    };
    let Some(owner) = owner_of(array_buffer as usize) else {
        return 0;
    };
    if super::is_detached_buffer(owner)
        || super::is_resizable_buffer(owner)
        || super::bytes::has_pins(owner)
        || unsafe { super::store::length(array_buffer as usize) } != length as usize
    {
        return 0;
    }
    let backing = Backing::external(data, length, opaque, release);
    // Commit first, then release prior custody outside every in-cell borrow.
    let old = super::header::native_replace_backing(owner, backing);
    drop(old);
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_array_buffer_set_detach_key_v1(
    array_buffer: *mut u8,
    data: *const u16,
    length: u64,
) -> u32 {
    let Some(owner) = owner_of(array_buffer as usize) else {
        return 0;
    };
    let Some(units) = units(data, length) else {
        return 0;
    };
    u32::from(super::header::native_set_detach_key(owner, units.to_vec()))
}
/// 0 invalid, 1 matching, 2 mismatched. Undefined differs from an empty string.
/// No coercion; validate the key even when the buffer is already detached.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_array_buffer_validate_detach_key_v1(
    array_buffer: *mut u8,
    data: *const u16,
    length: u64,
    kind: u32,
) -> u32 {
    let Some(owner) = owner_of(array_buffer as usize) else {
        return 0;
    };
    if kind > 2 {
        return 0;
    }
    let key = if kind == 1 {
        let Some(units) = units(data, length) else {
            return 0;
        };
        Some(units)
    } else {
        None
    };
    if kind != 2 && super::header::native_detach_key_matches(owner, key) {
        1
    } else {
        2
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_array_buffer_detach_with_key_v1(
    array_buffer: *mut u8,
    data: *const u16,
    length: u64,
    kind: u32,
) -> u32 {
    let result = perry_array_buffer_validate_detach_key_v1(array_buffer, data, length, kind);
    if result != 1 {
        return result;
    }
    super::detach::detach_array_buffer(array_buffer as usize);
    1
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_array_buffer_detach_v1(array_buffer: *mut u8) -> u32 {
    perry_array_buffer_detach_with_key_v1(array_buffer, std::ptr::null(), 0, 0)
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_array_buffer_install_detached_observer_v1(
    observer: DetachedObserver,
) -> bool {
    DETACHED_OBSERVER.with(|slot| match slot.get() {
        None => {
            slot.set(Some(observer));
            true
        }
        Some(old) => old as usize == observer as usize,
    })
}
// Stable embedding ABI deliberately has no JsThis operand. Never alias it to
// the latest function-info body, whose explicit receiver is a separate operand.
#[unsafe(no_mangle)]
pub extern "C" fn perry_array_buffer_is_view_v1(_closure: *const c_void, value: f64) -> f64 {
    f64::from_bits(
        crate::value::JSValue::bool(
            crate::value::JSValue::from_bits(value.to_bits()).is_pointer()
                && crate::object::view_brand::view_brand(value).is_some(),
        )
        .bits(),
    )
}

pub(crate) fn notify_detached(owner: usize) {
    if !crate::gc::host_active() {
        return;
    }
    // A Uint8Array's .buffer is main's cached real AB view. Its DOM peer belongs
    // to that AB identity, while its bytes and key belong to the canonical owner.
    let target = if super::is_array_buffer(owner) {
        owner
    } else {
        let alias = unsafe { super::store::bag_get(owner, super::store::ARRAY_BUFFER_KEY) };
        let Some(alias) = alias else {
            return;
        };
        (alias.to_bits() & crate::value::POINTER_MASK) as usize
    };
    DETACHED_OBSERVER.with(|slot| {
        if let Some(observer) = slot.get() {
            unsafe { observer(target as *mut u8) }
        }
    });
}
