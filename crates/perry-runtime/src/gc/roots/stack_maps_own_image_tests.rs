//! Apple: each runtime copy reads the Perry sections of its own image and of
//! images that link no runtime, never those of another image that carries its
//! own runtime (a page executable and an agent dylib in one process).
//!
//! The fixtures are dylibs assembled at test time and `dlopen`ed into the test
//! process, whose own image (the test executable) carries this runtime.

use super::*;
use crate::own_image::{image_section, own_image_header, runtime_reads_image};
use std::ffi::{c_void, CString};
use std::os::unix::ffi::OsStrExt;
use std::process::Command;

struct TempDir(std::path::PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A loaded fixture dylib: its handle, its Mach-O header and its anchor.
struct Fixture {
    handle: *mut c_void,
    header: *const c_void,
    anchor: usize,
    _dir: TempDir,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        unsafe { libc::dlclose(self.handle) };
    }
}

/// Assemble `asm` (which defines `_perry_fixture_anchor`) into a dylib and load it.
fn load_fixture(name: &str, asm: &str) -> Fixture {
    let unique = format!(
        "perry-own-image-{name}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    );
    let dir = TempDir(std::env::temp_dir().join(unique));
    std::fs::create_dir(&dir.0).expect("create temporary dylib directory");
    let source = dir.0.join(format!("{name}.s"));
    let library = dir.0.join(format!("lib{name}.dylib"));
    std::fs::write(&source, asm).expect("write dylib source");
    let compiler = std::env::var_os("CC").unwrap_or_else(|| "cc".into());
    let output = Command::new(compiler)
        .args(["-dynamiclib", "-o"])
        .arg(&library)
        .arg(&source)
        .output()
        .expect("run C compiler");
    assert!(
        output.status.success(),
        "C compiler failed:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let path = CString::new(library.as_os_str().as_bytes()).expect("NUL-free dylib path");
    let handle = unsafe { libc::dlopen(path.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
    assert!(!handle.is_null(), "dlopen failed");
    let anchor = unsafe { libc::dlsym(handle, c"perry_fixture_anchor".as_ptr()) } as usize;
    assert_ne!(anchor, 0, "dlsym failed");
    let mut info: libc::Dl_info = unsafe { std::mem::zeroed() };
    assert_ne!(
        unsafe { libc::dladdr(anchor as *const c_void, &mut info) },
        0,
        "dladdr found no image for the fixture anchor"
    );
    Fixture {
        handle,
        header: info.dli_fbase.cast_const(),
        anchor,
        _dir: dir,
    }
}

const ANCHOR: &str = "\t.section\t__TEXT,__text,regular,pure_instructions\n\
                      \t.globl\t_perry_fixture_anchor\n\
                      \t.p2align\t2\n\
                      _perry_fixture_anchor:\n\
                      lperry_fixture_entry:\n\
                      \tret\n";

const FOREIGN_FACTS: &[u8] = b"PCS0 foreign facts";

/// Another Perry image with its own runtime: the runtime marker section, a GC
/// map from a different map version (this runtime cannot decode it), and its
/// own `__perry_facts`.
fn foreign_runtime_image() -> Fixture {
    // One v9-shaped entry whose version byte is not this runtime's.
    let foreign_version: u8 = if GC_MAP_VERSION == 0x7E { 0x7D } else { 0x7E };
    let counted = 1u32 | u32::from(foreign_version) << 24;
    let asm = format!(
        "{ANCHOR}\
         \t.section\t__DATA,__perry_runtime\n\
         \t.byte\t1\n\
         \t.section\t__PERRY_GCMAP,__perry_gcmap\n\
         \t.p2align\t2\n\
         lperry_fixture_map:\n\
         \t.long\tlperry_fixture_entry-lperry_fixture_map\n\
         \t.long\t32\n\
         \t.long\t{counted}\n\
         \t.long\t20\n\
         \t.long\t0\n\
         \t.section\t__DATA,__perry_facts\n\
         \t.ascii\t\"{facts}\"\n\
         \t.subsections_via_symbols\n",
        facts = std::str::from_utf8(FOREIGN_FACTS).unwrap(),
    );
    load_fixture("foreign", &asm)
}

#[test]
fn a_foreign_runtime_image_is_left_to_its_own_runtime() {
    crate::test_support::isolated_test(|| {
        let _loader = crate::test_support::loaded_objects_test_lock();
        let foreign = foreign_runtime_image();
        let own = own_image_header();
        assert_ne!(foreign.header, own, "the fixture is a separate image");
        // Not vacuous: the fixture's map and marker are where a scan looks.
        let foreign_map =
            unsafe { image_section(foreign.header, c"__PERRY_GCMAP", c"__perry_gcmap") }
                .expect("the fixture carries a GC map");
        assert!(unsafe { image_section(foreign.header, c"__DATA", c"__perry_runtime") }.is_some());
        assert!(unsafe { runtime_reads_image(own, own) });
        assert!(!unsafe { runtime_reads_image(foreign.header, own) });

        let sections = loaded_stack_map_sections().expect("inspect the loaded images");
        assert!(
            sections
                .iter()
                .all(|section| section.as_ptr() != foreign_map.as_ptr()),
            "the runtime indexed another runtime's GC map"
        );
        // The foreign map version would abort the decoder if it were indexed.
        let index = build_stack_map_index();
        assert!(
            !index
                .functions
                .iter()
                .any(|entry| entry.address == foreign.anchor),
            "the index resolved a function of another runtime's image"
        );
    });
}

#[test]
fn an_image_without_a_runtime_is_indexed_by_this_runtime() {
    // A provider app dylib (#8075) or a plugin: generated code only, its runtime
    // calls bound to a runtime in another image. That runtime owns its maps.
    crate::test_support::isolated_test(|| {
        let _loader = crate::test_support::loaded_objects_test_lock();
        // One record at +0x20 with one root at [fp - 8]: the record header
        // varint (one root, no derived) and the slot (fp tag, zigzag(-8)).
        let stream = [1u8 << 2, 15 << 2];
        let counted = 1u32 | u32::from(GC_MAP_VERSION) << 24;
        let asm = format!(
            "{ANCHOR}\
             \t.section\t__PERRY_GCMAP,__perry_gcrec\n\
             lperry_fixture_rec:\n\
             \t.long\t0x20\n\
             \t.byte\t{s0},{s1}\n\
             \t.section\t__PERRY_GCMAP,__perry_gcmap\n\
             \t.p2align\t2\n\
             lperry_fixture_map:\n\
             \t.long\tlperry_fixture_entry-lperry_fixture_map\n\
             \t.long\t32\n\
             \t.long\t{counted}\n\
             \t.long\tlperry_fixture_rec-lperry_fixture_map\n\
             \t.long\t6\n\
             \t.subsections_via_symbols\n",
            s0 = stream[0],
            s1 = stream[1],
        );
        let app = load_fixture("app", &asm);
        let map = unsafe { image_section(app.header, c"__PERRY_GCMAP", c"__perry_gcmap") }
            .expect("the fixture carries a GC map");
        assert!(unsafe { runtime_reads_image(app.header, own_image_header()) });
        let sections = loaded_stack_map_sections().expect("inspect the loaded images");
        assert!(
            sections
                .iter()
                .any(|section| section.as_ptr() == map.as_ptr()),
            "the runtime-less image's GC map was not discovered"
        );
        let index = build_stack_map_index();
        assert!(
            index
                .functions
                .iter()
                .any(|entry| entry.address == app.anchor),
            "the runtime-less image's GC map did not resolve to {:#x}",
            app.anchor
        );
    });
}

#[cfg(perry_contract_checks)]
#[test]
fn facts_are_read_from_the_runtime_s_own_image() {
    crate::test_support::isolated_test(|| {
        let _loader = crate::test_support::loaded_objects_test_lock();
        let foreign = foreign_runtime_image();
        assert_eq!(
            unsafe { image_section(foreign.header, c"__DATA", c"__perry_facts") },
            Some(FOREIGN_FACTS),
            "the fixture carries facts"
        );
        let own = own_image_header();
        for section in crate::contracts::facts_sections() {
            assert_ne!(section, FOREIGN_FACTS, "read another image's facts");
            let mut info: libc::Dl_info = unsafe { std::mem::zeroed() };
            assert_ne!(
                unsafe { libc::dladdr(section.as_ptr().cast(), &mut info) },
                0
            );
            assert_eq!(
                info.dli_fbase.cast_const(),
                own,
                "facts outside the own image"
            );
        }
    });
}
