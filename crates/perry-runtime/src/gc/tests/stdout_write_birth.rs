//! `process.stdout.write(...)` whose callee is not the builtin births the
//! stream inside `js_process_stdout_write_call` (R-STDOUT-WRITE-UNBORN: the
//! only birth of the direct entry). The callee and the arguments are young
//! values the caller holds only as raw words; the birth allocates, so a
//! forced evacuating minor inside it moves them. The call roots them in a
//! `RuntimeHandleScope` first and re-reads them after the birth.
//!
//! The twin drops that rooting (`SABOTAGE_UNROOTED`) and must go red.

use super::super::*;
use super::support::*;

thread_local! {
    static SEEN: std::cell::RefCell<Vec<(usize, Vec<u8>)>> = const { std::cell::RefCell::new(Vec::new()) };
}

const TEXT: &[u8] = b"first chunk written through the unborn site";

fn moving_minor() {
    let _ = collect_minor_trace(GcTriggerKind::Direct);
    if cell_generation(ARGUMENT.with(std::cell::Cell::get)).is_none() {
        eprintln!("{ARGUMENT_FREED}");
    }
}

thread_local! {
    static ARGUMENT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Printed by the hook when the collection inside the birth freed the argument.
const ARGUMENT_FREED: &str = "stdout birth: the collection freed the argument";
/// Printed by the twin's child if the unrooted call still delivered.
const NOT_DETECTED: &str = "SABOTAGE NOT DETECTED";
const TWIN_CHILD: &str = "PERRY_STDOUT_BIRTH_TWIN_CHILD";

/// The user `write`: records the chunk's address and bytes.
extern "C" fn recording_write(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    chunk: f64,
) -> f64 {
    let addr = (chunk.to_bits() & POINTER_MASK) as usize;
    let header = addr as *const crate::StringHeader;
    // A stale word names a forwarded (moved-from) cell: nothing to read.
    let forwarded = unsafe {
        (*((addr - crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader)).gc_flags
            & crate::gc::GC_FLAG_FORWARDED
            != 0
    };
    let bytes = if forwarded {
        Vec::new()
    } else {
        let len = unsafe { (*header).byte_len } as usize;
        unsafe { std::slice::from_raw_parts(crate::string::string_data(header), len).to_vec() }
    };
    SEEN.with(|s| s.borrow_mut().push((addr, bytes)));
    f64::from_bits(crate::value::TAG_TRUE)
}

/// (address before, address the callee saw, bytes the callee saw, minors that
/// ran inside the call).
/// `(the argument the callee saw is the cell of the call, reached; its bytes; collections inside)`.
fn first_write(sabotaged: bool) -> (bool, Vec<u8>, u64) {
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(move || unsafe {
            let _copying = CopyingNurseryTestGuard::new(0);
            // The raw words of this frame must not keep what the birth has to root.
            let _no_stack = ConservativeScanDisabledGuard::new();
            let triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
            register_runtime_handle_root_scanner_for_tests();
            crate::gc::ensure_gc_initialized();
            SEEN.with(|s| s.borrow_mut().clear());
            let stdout_born = crate::os::process_streams::unborn::stdout_is_born;
            assert!(!stdout_born(), "premise: the stream is unborn");
            // The raw words the compiled call holds: no handle roots them.
            let callee = crate::closure::js_closure_alloc(crate::fn_info!(recording_write, 1), 0);
            let callee = f64::from_bits(ptr_bits(callee as usize));
            let chunk = crate::string::js_string_from_bytes(TEXT.as_ptr(), TEXT.len() as u32);
            let chunk = f64::from_bits(string_bits(chunk as usize));
            let before = (chunk.to_bits() & POINTER_MASK) as usize;
            assert!(
                crate::arena::pointer_in_nursery(before),
                "premise: the argument is young"
            );
            ARGUMENT.with(|a| a.set(before));
            // A young collection at the start of the birth frees every
            // unrooted young cell.
            let _ = &triggers;
            crate::os::process_streams::BIRTH_TEST_HOOK.with(|h| h.set(Some(moving_minor)));
            let collections = gc_total_collection_count();
            crate::os::process_streams::unborn::SABOTAGE_UNROOTED.with(|s| s.set(sabotaged));
            let args = [chunk];
            crate::os::process_streams::unborn::js_process_stdout_write_call(
                callee,
                args.as_ptr(),
                1,
                std::ptr::null(),
            );
            crate::os::process_streams::unborn::SABOTAGE_UNROOTED.with(|s| s.set(false));
            assert!(stdout_born(), "the non-builtin callee births the stream");
            let ran = gc_total_collection_count() - collections;
            let (seen, bytes) = SEEN
                .with(|s| s.borrow().last().cloned())
                .expect("the callee ran");
            (crate::gc::kept_in_place(seen, before), bytes, ran)
        })
        .unwrap()
        .join()
        .unwrap_or_else(|_| (false, Vec::new(), 0))
}

#[test]
fn the_first_stdout_write_survives_the_collection_inside_its_birth() {
    let (kept, bytes, ran) = first_write(false);
    assert!(
        ran > 0,
        "a minor ran inside the birth (else the check is vacuous)"
    );
    assert!(
        kept,
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert_eq!(bytes, TEXT);
}

#[test]
fn the_unrooted_twin_of_the_first_stdout_write_goes_red() {
    // The twin calls through freed cells and may die of it, so it runs in a
    // child of this binary.
    if std::env::var_os(TWIN_CHILD).is_some() {
        let (kept, bytes, _) = first_write(true);
        if kept && bytes == TEXT {
            eprintln!("{NOT_DETECTED}");
        }
        return;
    }
    let child = std::process::Command::new(std::env::current_exe().expect("current test exe"))
        .args([
            "--exact",
            "gc::tests::stdout_write_birth::the_unrooted_twin_of_the_first_stdout_write_goes_red",
            "--nocapture",
            "--test-threads",
            "1",
        ])
        .env(TWIN_CHILD, "1")
        .output()
        .expect("spawn the twin");
    let stderr = String::from_utf8_lossy(&child.stderr);
    assert!(
        stderr.contains(ARGUMENT_FREED),
        "without the rooting the collection inside the birth must free the argument \
         (child ended {}): {stderr}",
        child.status
    );
    assert!(
        !stderr.contains(NOT_DETECTED),
        "{NOT_DETECTED}: without the rooting the call still delivered the argument"
    );
}
