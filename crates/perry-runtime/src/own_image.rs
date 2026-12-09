//! The Mach-O image this runtime copy is linked into, and which loaded images
//! it reads Perry sections from.
//!
//! One process can hold two Perry images that each link their own runtime: a
//! page executable and an agent dylib. dyld's image 0 is the executable, so a
//! runtime in the dylib that reads image 0 reads the page program's sections,
//! and a runtime that reads every image reads the other program's GC maps
//! (a map version from another Perry build makes the decoder abort). Each
//! runtime copy therefore finds its own image by the address of a static it
//! defines, and treats every other image that links a runtime as foreign.
//!
//! An image that links no runtime (an app dylib behind runtime and stdlib
//! providers, #8075, or a `--output-type dylib` plugin) has its generated
//! code bound to a runtime in another image, and that runtime indexes its GC
//! maps. These lookups run when the stack-map index is built and when the
//! facts are read, never on a collection or a call path.

use std::ffi::{c_void, CStr};
use std::os::raw::{c_char, c_ulong};

/// Present in every image that links this runtime: the section is the shape
/// that says "this image carries its own runtime". Its address is also how
/// the runtime finds its own image, so the reference below keeps it linked
/// (and `#[used]` keeps it through dead stripping) wherever the stack-map
/// loader or the facts reader is.
#[used]
#[unsafe(link_section = "__DATA,__perry_runtime")]
static RUNTIME_IMAGE_MARKER: u8 = 1;

const MARKER_SEGMENT: &CStr = c"__DATA";
const MARKER_SECTION: &CStr = c"__perry_runtime";

unsafe extern "C" {
    fn getsectiondata(
        header: *const c_void,
        segment: *const c_char,
        section: *const c_char,
        size: *mut c_ulong,
    ) -> *mut u8;
}

/// The Mach-O header of the image this runtime copy is linked into. In a
/// Perry executable that is dyld's image 0; in a dylib that links its own
/// runtime it is the dylib.
pub(crate) fn own_image_header() -> *const c_void {
    let marker = std::ptr::addr_of!(RUNTIME_IMAGE_MARKER).cast::<c_void>();
    let mut info: libc::Dl_info = unsafe { std::mem::zeroed() };
    if unsafe { libc::dladdr(marker, &mut info) } == 0 {
        // dyld always knows the image of a static it mapped; reaching this
        // means the loader cannot be trusted with any image lookup.
        panic!("perry: dladdr found no image for the runtime's own static");
    }
    info.dli_fbase.cast_const()
}

/// Section `segment,section` of the image at `header`, at its loaded address.
///
/// # Safety
/// `header` is the Mach-O header of an image that stays loaded while the
/// returned slice is used.
pub(crate) unsafe fn image_section(
    header: *const c_void,
    segment: &CStr,
    section: &CStr,
) -> Option<&'static [u8]> {
    if header.is_null() {
        return None;
    }
    let mut size: c_ulong = 0;
    let data = unsafe { getsectiondata(header, segment.as_ptr(), section.as_ptr(), &mut size) };
    if data.is_null() || size == 0 {
        return None;
    }
    Some(unsafe { std::slice::from_raw_parts(data, size as usize) })
}

/// Whether this runtime reads the Perry sections of the image at `header`: its
/// own image (`own`, from [`own_image_header`]), and any image that links no
/// runtime of its own.
///
/// # Safety
/// `header` is the Mach-O header of a loaded image.
pub(crate) unsafe fn runtime_reads_image(header: *const c_void, own: *const c_void) -> bool {
    header == own || unsafe { image_section(header, MARKER_SEGMENT, MARKER_SECTION) }.is_none()
}
