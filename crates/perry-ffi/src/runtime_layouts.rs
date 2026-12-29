//! Static runtime-record allocation through the shared descriptor ABI.
use crate::{JsValue, ObjectHeader, TransientRootScope, TransientRootedAddr};

unsafe extern "C" {
    fn perry_runtime_image_result(handle: i64, width: f64, height: f64) -> i64;
}

/// The birth of one runtime layout. The runtime's constructor reads the
/// descriptor the compiler emitted, and aborts naming the layout when the
/// program's realm does not reach it.
pub struct RecordLayout {
    allocate: fn() -> *mut ObjectHeader,
}

impl RecordLayout {
    /// This constructor exists only while the layout permits raw record initialization.
    #[inline]
    pub fn alloc_record(&self) -> *mut ObjectHeader {
        (self.allocate)()
    }

    /// Keep the record live while its field expressions allocate.
    pub fn rooted_record<'scope>(
        &self,
        roots: &'scope TransientRootScope,
    ) -> UntypedRecord<'scope> {
        UntypedRecord {
            object: roots.root_addr(self.alloc_record() as i64),
            _scope: std::marker::PhantomData,
        }
    }
}

macro_rules! runtime_layout_refs {
    ($($name:ident),* $(,)?) => {$(
        #[doc = concat!("The runtime layout `", stringify!($name), "`.")]
        pub const $name: RecordLayout = {
            #[cfg(feature = "runtime-link")]
            fn allocate() -> *mut ObjectHeader {
                crate::_perry_runtime_link::object::runtime_layouts::$name::alloc_record().cast()
            }
            #[cfg(not(feature = "runtime-link"))]
            fn allocate() -> *mut ObjectHeader {
                unsafe extern "C" {
                    #[link_name = concat!("perry_alloc_record_", stringify!($name))]
                    fn allocate() -> *mut ObjectHeader;
                }
                // SAFETY: the constructor takes nothing.
                unsafe { allocate() }
            }
            RecordLayout { allocate }
        };
    )*};
}

runtime_layout_refs!(
    RECORD_V026,
    RECORD_F0_0,
    RECORD_F6_0,
    RECORD_F7_0,
    RECORD_F13_0,
    RECORD_F17_0,
    RECORD_F20_0,
    RECORD_F29_0,
    RECORD_F30_0,
    RECORD_F31_0,
    RECORD_F37_0,
    RECORD_F327_0,
    RECORD_F328_0,
    RECORD_F411_0,
    RECORD_F412_0,
    RECORD_F413_0,
    RECORD_F414_0,
    RECORD_F418_0,
    RECORD_F426_0,
    RECORD_F427_0,
    RECORD_F429_0,
    RECORD_F430_0,
    RECORD_F434_0,
    RECORD_F470_0,
    RECORD_F471_0,
    RECORD_F473_0,
    RECORD_F483_0,
    RECORD_F487_0,
    RECORD_F568_0,
    RECORD_PCHECKED031,
    RECORD_U610,
    RECORD_U613,
    RECORD_Q435_0,
    RECORD_Q436_0,
    RECORD_Q439_0,
    RECORD_Q440_0,
    RECORD_Q441_0,
    RECORD_Q443_0,
    RECORD_Q448_0,
    RECORD_Q449_0,
    RECORD_Q450_0,
    RECORD_Q451_0,
    RECORD_Q452_0,
    RECORD_Q453_0,
    RECORD_Q454_0,
    RECORD_Q455_0,
    RECORD_Q456_0,
    RECORD_Q457_0,
    RECORD_Q458_0,
    RECORD_Q459_0,
    RECORD_Q460_0,
    RECORD_Q461_0,
    RECORD_Q462_0,
    RECORD_Q463_0,
    RECORD_Q464_0,
    RECORD_Q465_0,
    RECORD_Q466_0,
    RECORD_Q467_0,
    RECORD_Q468_0,
    RECORD_Q468_1,
    RECORD_Q468_2,
    RECORD_Q468_3,
);

/// A fresh record whose declaration admits numeric field initialization.
/// Only a layout-generated constructor can produce this root.
pub struct UntypedRecord<'scope> {
    object: TransientRootedAddr,
    _scope: std::marker::PhantomData<&'scope TransientRootScope>,
}

impl UntypedRecord<'_> {
    /// Read the current address after any intervening collection.
    pub fn get(&self) -> i64 {
        self.object.get()
    }

    /// # Safety
    /// The slot must belong to this record and the value must be live.
    pub unsafe fn set(&self, slot: u32, value: JsValue) {
        unsafe { crate::js_object_set_field(self.get() as *mut ObjectHeader, slot, value) };
    }
}

#[cfg(all(test, feature = "runtime-link"))]
mod tests {
    use super::*;

    #[test]
    fn static_layout_ffi_record_imports_have_present_undefined_slots() {
        crate::_perry_runtime_link::gc::initialize_runtime_fixture();
        let roots = crate::TransientRootScope::enter();
        let object = RECORD_F17_0.rooted_record(&roots);
        for slot in 0..5 {
            assert_eq!(
                unsafe { crate::js_object_get_field(object.get() as *const ObjectHeader, slot) }
                    .bits(),
                crate::JsValue::UNDEFINED.bits()
            );
        }
        unsafe {
            object.set(0, crate::JsValue::from_number(17.0));
        }
        assert_eq!(
            unsafe { crate::js_object_get_field(object.get() as *const ObjectHeader, 0) }.bits(),
            17.0f64.to_bits()
        );
    }
}

/// The shared native UI image-result record and resolved promise.
pub fn image_result(handle: i64, width: f64, height: f64) -> i64 {
    unsafe { perry_runtime_image_result(handle, width, height) }
}
