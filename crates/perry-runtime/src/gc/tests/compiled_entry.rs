//! R-ENTRY-ORIGIN (`pheap::scan::from_compiled`): a collection run by a birth of compiled
//! code reads that code's frame and the registers it left, and no frame of the birth.
//! A word an earlier call left in such a frame kept the first buffer of a growing array,
//! and through it every later one.

use super::super::*;
use crate::pheap::scan::{self, OWNFRAMES, REGS};

const MASK: usize = 0xA5A5_0000_0000_0000;
const TOTAL: usize = 512;

/// Compiled code at a birth: `disguised ^ mask` in r12 and in no stack word, and its stack
/// pointer at the call in `*sp`.
#[unsafe(naked)]
extern "C" fn birth_holding(
    disguised: usize,
    mask: usize,
    state: *mut crate::arena::InlineArenaState,
    total: usize,
    sp: *mut usize,
) -> *mut u8 {
    core::arch::naked_asm!(
        "push r12",
        "xor rdi, rsi",
        "mov r12, rdi",
        "mov qword ptr [r8], rsp",
        "mov rdi, rdx",
        "mov rsi, rcx",
        "mov edx, 8",
        "call {entry}",
        "xor r12d, r12d",
        "pop r12",
        "ret",
        entry = sym crate::arena::js_inline_arena_slow_alloc,
    )
}

#[inline(never)]
fn string_cell() -> usize {
    let cell = crate::arena::arena_alloc_gc(64, 8, GC_TYPE_STRING);
    unsafe { std::ptr::write_bytes(cell, 0, 64) };
    cell as usize ^ MASK
}

/// Overwrite the dead stack below the caller.
#[inline(never)]
fn wipe() {
    let mut pad = [0usize; 4096];
    for word in pad.iter_mut() {
        unsafe { core::ptr::write_volatile(word, 0) };
    }
    std::hint::black_box(&pad);
}

/// One birth that collects: did a cell named by r12 alone (`held`), or by nothing, outlive
/// it, and how many words did the scan read beyond the caller's stack and the registers?
fn birth(held: bool, sabotage: u16) -> (bool, u64) {
    let run = move || {
        gc_init();
        scan::test_force_scan();
        scan::set_sabotage(scan::sabotage() | sabotage);
        // The next birth collects when one was made since the last collection: this one.
        scan::test_every_birth_collects(true);
        let d = string_cell();
        let state = crate::pheap::class_state(crate::pheap::class_of(TOTAL)).cast();
        let before = (scan::stats().collections, scan::stats().words_sum);
        wipe();
        let mut sp = 0;
        let word = if held { d } else { MASK };
        let raw = birth_holding(word, MASK, state, TOTAL, &mut sp);
        scan::test_every_birth_collects(false);
        unsafe {
            std::ptr::write_bytes(raw, 0, TOTAL);
            raw.cast::<GcHeader>().write(GcHeader {
                obj_type: GC_TYPE_STRING,
                gc_flags: GC_FLAG_ARENA,
                _reserved: 0,
                size: TOTAL as u32,
            });
        }
        let stats = scan::stats();
        assert_eq!(stats.collections, before.0 + 1, "premise: one collection");
        let own = scan::test_words_from(sp) + REGS as u64;
        // Not "is a cell there": the page of the freed cell may already hold `raw`, a new one.
        let kept = collection_reached(d ^ MASK);
        (kept, stats.words_sum - before.1 - own)
    };
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(run)
        .unwrap()
        .join()
        .unwrap()
}

#[test]
fn a_birth_of_compiled_code_scans_none_of_its_own_frames() {
    assert_eq!(birth(true, 0), (true, 0), "r12 of compiled code is a root");
    assert_eq!(birth(false, 0), (false, 0), "nothing names the cell");
    let (_, beyond) = birth(false, OWNFRAMES);
    assert!(
        beyond > 0,
        "the sabotage word reads the frames of the birth"
    );
}

/// Of the words one `gc()` reads below a block of `N` numbers: how many it reads and how many
/// it looks up.
fn looked_up_below_numbers(sabotage: u16) -> (u64, u64) {
    let run = move || {
        gc_init();
        scan::test_force_scan();
        scan::set_sabotage(scan::sabotage() | sabotage);
        // No address and no tagged value: zero, a small number, a double, a negative number.
        let numbers = [0u64, 7, 0x3FF0_0000_0000_0000, -5i64 as u64];
        let block: [u64; N] = std::array::from_fn(|i| numbers[i % 4]);
        std::hint::black_box(&block);
        let looked_up = super::super::noroots::LOOKED_UP.get();
        let words = scan::stats().words_sum;
        js_gc_collect();
        std::hint::black_box(&block);
        (
            scan::stats().words_sum - words,
            super::super::noroots::LOOKED_UP.get() - looked_up,
        )
    };
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(run)
        .unwrap()
        .join()
        .unwrap()
}
const N: usize = 4096;

#[test]
fn the_scan_looks_up_no_word_that_can_name_nothing() {
    let (words, looked_up) = looked_up_below_numbers(0);
    assert!(words >= N as u64, "premise: the block is read");
    assert!(
        looked_up + N as u64 <= words,
        "{looked_up} of {words} words looked up"
    );
    let (words, looked_up) = looked_up_below_numbers(scan::ALLWORDS);
    assert!(looked_up + N as u64 > words, "the sabotage word");
}

/// The words one `gc()` reads from the stack.
fn words_of_a_manual_collection(sabotage: u16) -> u64 {
    let run = move || {
        gc_init();
        scan::test_force_scan();
        scan::set_sabotage(scan::sabotage() | sabotage);
        let before = (scan::stats().collections, scan::stats().words_sum);
        js_gc_collect();
        let stats = scan::stats();
        let ran = stats.collections - before.0;
        assert!(ran > 0, "premise: gc() scans the stack");
        (stats.words_sum - before.1) / ran
    };
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(run)
        .unwrap()
        .join()
        .unwrap()
}

/// The frame that receives the outcome of a `gc()` lies below its scan origin: its words are
/// what an earlier `gc()` left there.
#[test]
fn a_manual_collection_does_not_scan_the_home_of_its_outcome() {
    let home = (size_of::<GcCollectOutcome>() / size_of::<usize>()) as u64;
    let own = words_of_a_manual_collection(0);
    let with_home = words_of_a_manual_collection(OWNFRAMES);
    assert!(
        own + home <= with_home,
        "{own} words read, {with_home} with the home of {home} words"
    );
}

/// Compiled code at a `JSON.parse`, as [`birth_holding`].
#[unsafe(naked)]
unsafe extern "C" fn parse_holding(
    disguised: usize,
    mask: usize,
    text: *const crate::StringHeader,
    sp: *mut usize,
) -> u64 {
    core::arch::naked_asm!(
        "push r12",
        "xor rdi, rsi",
        "mov r12, rdi",
        "mov qword ptr [rcx], rsp",
        "mov rdi, rdx",
        "call {entry}",
        "xor r12d, r12d",
        "pop r12",
        "ret",
        entry = sym crate::json::js_json_parse,
    )
}

/// [`birth`] for the collection at the start of a parse.
fn parse(held: bool, sabotage: u16) -> (bool, u64) {
    let run = move || {
        gc_init();
        scan::test_force_scan();
        scan::set_sabotage(scan::sabotage() | sabotage);
        let text = b"[1, 2, 3]";
        let text = crate::js_string_from_bytes(text.as_ptr(), text.len() as u32);
        scan::test_every_birth_collects(true);
        let d = string_cell();
        let before = (scan::stats().collections, scan::stats().words_sum);
        wipe();
        let mut sp = 0;
        let word = if held { d } else { MASK };
        let parsed = unsafe { parse_holding(word, MASK, text, &mut sp) };
        scan::test_every_birth_collects(false);
        let stats = scan::stats();
        assert_eq!(stats.collections, before.0 + 1, "premise: one collection");
        let own = scan::test_words_from(sp) + REGS as u64;
        let kept = collection_reached(d ^ MASK);
        let array = crate::JSValue::from_bits(parsed).as_pointer::<crate::array::ArrayHeader>();
        assert_eq!(unsafe { (*array).length }, 3, "the text outlived it");
        (kept, stats.words_sum - before.1 - own)
    };
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(run)
        .unwrap()
        .join()
        .unwrap()
}

#[test]
fn a_parse_scans_none_of_its_own_frames() {
    assert_eq!(parse(true, 0), (true, 0), "r12 of compiled code is a root");
    assert_eq!(parse(false, 0), (false, 0), "nothing names the cell");
    let (_, beyond) = parse(false, OWNFRAMES);
    assert!(
        beyond > 0,
        "the sabotage word reads the frames of the parse"
    );
}
