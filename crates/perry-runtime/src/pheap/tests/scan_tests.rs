use super::*;
use crate::pheap::scan::{self, Form, ScanOrigin};

const MASK: usize = 0xA5A5_0000_0000_0000;
const FLOOR: usize = perry_abi::RECEIVER_HANDLE_FLOOR;

type Body = extern "C" fn(usize, *const ScanOrigin);

/// r12 = `(disguised ^ mask) + delta` across `body(arg, origin)`. The scan
/// origin is captured here, so the word is in the captured r12 and in no
/// scanned stack word (the r12 pushed here is the caller's).
#[cfg(target_arch = "x86_64")]
#[unsafe(naked)]
extern "C" fn hold_in_r12(disguised: usize, mask: usize, body: Body, arg: usize, delta: usize) {
    core::arch::naked_asm!(
        "push r12",
        "sub rsp, 64",
        "xor rdi, rsi",
        "add rdi, r8",
        "mov r12, rdi",
        "mov qword ptr [rsp], rsp",
        "mov qword ptr [rsp + 8], rbx",
        "mov qword ptr [rsp + 16], rbp",
        "mov qword ptr [rsp + 24], r12",
        "mov qword ptr [rsp + 32], r13",
        "mov qword ptr [rsp + 40], r14",
        "mov qword ptr [rsp + 48], r15",
        "mov rdi, rcx",
        "mov rsi, rsp",
        "call rdx",
        "xor r12d, r12d",
        "add rsp, 64",
        "pop r12",
        "ret",
    )
}

/// The word in a stack slot of this frame (above the origin record), in no register.
#[cfg(target_arch = "x86_64")]
#[unsafe(naked)]
extern "C" fn hold_in_slot(disguised: usize, mask: usize, body: Body, arg: usize, delta: usize) {
    core::arch::naked_asm!(
        "sub rsp, 88",
        "xor rdi, rsi",
        "add rdi, r8",
        "mov qword ptr [rsp + 64], rdi",
        "mov qword ptr [rsp], rsp",
        "mov qword ptr [rsp + 8], rbx",
        "mov qword ptr [rsp + 16], rbp",
        "mov qword ptr [rsp + 24], r12",
        "mov qword ptr [rsp + 32], r13",
        "mov qword ptr [rsp + 40], r14",
        "mov qword ptr [rsp + 48], r15",
        "mov rdi, rcx",
        "mov rsi, rsp",
        "call rdx",
        "mov qword ptr [rsp + 64], 0",
        "add rsp, 88",
        "ret",
    )
}

/// The word in r12, no origin: `body` captures its own with `scan_origin!`,
/// as the collector's entries do.
#[cfg(target_arch = "x86_64")]
#[unsafe(naked)]
extern "C" fn hold_in_r12_plain(
    disguised: usize,
    mask: usize,
    body: Body,
    arg: usize,
    delta: usize,
) {
    core::arch::naked_asm!(
        "push r12",
        "xor rdi, rsi",
        "add rdi, r8",
        "mov r12, rdi",
        "mov rdi, rcx",
        "xor esi, esi",
        "call rdx",
        "xor r12d, r12d",
        "pop r12",
        "ret",
    )
}

/// The word in a stack slot of this frame, in no register; no origin (`body` or a caller captures one).
#[cfg(target_arch = "x86_64")]
#[unsafe(naked)]
extern "C" fn hold_in_slot_plain(
    disguised: usize,
    mask: usize,
    body: Body,
    arg: usize,
    delta: usize,
) {
    core::arch::naked_asm!(
        "sub rsp, 24",
        "xor rdi, rsi",
        "add rdi, r8",
        "mov qword ptr [rsp + 8], rdi",
        "mov rdi, rcx",
        "xor esi, esi",
        "call rdx",
        "mov qword ptr [rsp + 8], 0",
        "add rsp, 24",
        "ret",
    )
}

// AArch64 forms: the general register is x19, the record is 160 bytes
// (sp, x19..x28, x29, d8..d15), and the link register is saved by hand.
#[cfg(target_arch = "aarch64")]
#[unsafe(naked)]
extern "C" fn hold_in_r12(disguised: usize, mask: usize, body: Body, arg: usize, delta: usize) {
    core::arch::naked_asm!(
        "sub sp, sp, #176",
        "stp x19, x30, [sp, #160]",
        "eor x0, x0, x1",
        "add x19, x0, x4",
        "mov x9, sp",
        "str x9, [sp]",
        "stp x19, x20, [sp, #8]",
        "stp x21, x22, [sp, #24]",
        "stp x23, x24, [sp, #40]",
        "stp x25, x26, [sp, #56]",
        "stp x27, x28, [sp, #72]",
        "str x29, [sp, #88]",
        "stp d8, d9, [sp, #96]",
        "stp d10, d11, [sp, #112]",
        "stp d12, d13, [sp, #128]",
        "stp d14, d15, [sp, #144]",
        "mov x0, x3",
        "mov x1, sp",
        "blr x2",
        "mov x19, xzr",
        "ldp x19, x30, [sp, #160]",
        "add sp, sp, #176",
        "ret",
    )
}

#[cfg(target_arch = "aarch64")]
#[unsafe(naked)]
extern "C" fn hold_in_slot(disguised: usize, mask: usize, body: Body, arg: usize, delta: usize) {
    core::arch::naked_asm!(
        "sub sp, sp, #192",
        "str x30, [sp, #176]",
        "eor x0, x0, x1",
        "add x0, x0, x4",
        "str x0, [sp, #160]",
        "mov x9, sp",
        "str x9, [sp]",
        "stp x19, x20, [sp, #8]",
        "stp x21, x22, [sp, #24]",
        "stp x23, x24, [sp, #40]",
        "stp x25, x26, [sp, #56]",
        "stp x27, x28, [sp, #72]",
        "str x29, [sp, #88]",
        "stp d8, d9, [sp, #96]",
        "stp d10, d11, [sp, #112]",
        "stp d12, d13, [sp, #128]",
        "stp d14, d15, [sp, #144]",
        "mov x0, x3",
        "mov x1, sp",
        "blr x2",
        "str xzr, [sp, #160]",
        "ldr x30, [sp, #176]",
        "add sp, sp, #192",
        "ret",
    )
}

#[cfg(target_arch = "aarch64")]
#[unsafe(naked)]
extern "C" fn hold_in_r12_plain(
    disguised: usize,
    mask: usize,
    body: Body,
    arg: usize,
    delta: usize,
) {
    core::arch::naked_asm!(
        "stp x19, x30, [sp, #-16]!",
        "eor x0, x0, x1",
        "add x19, x0, x4",
        "mov x0, x3",
        "mov x1, xzr",
        "blr x2",
        "mov x19, xzr",
        "ldp x19, x30, [sp], #16",
        "ret",
    )
}

#[cfg(target_arch = "aarch64")]
#[unsafe(naked)]
extern "C" fn hold_in_slot_plain(
    disguised: usize,
    mask: usize,
    body: Body,
    arg: usize,
    delta: usize,
) {
    core::arch::naked_asm!(
        "sub sp, sp, #32",
        "str x30, [sp, #16]",
        "eor x0, x0, x1",
        "add x0, x0, x4",
        "str x0, [sp, #8]",
        "mov x0, x3",
        "mov x1, xzr",
        "blr x2",
        "str xzr, [sp, #8]",
        "ldr x30, [sp, #16]",
        "add sp, sp, #32",
        "ret",
    )
}

/// The word in d8 (a callee-saved FP register: where compiled code keeps
/// a NaN-boxed `double` across a call) and nowhere else; `body` captures
/// its own origin. The d8 saved here is the caller's.
#[cfg(target_arch = "aarch64")]
#[unsafe(naked)]
extern "C" fn hold_in_d8_plain(
    disguised: usize,
    mask: usize,
    body: Body,
    arg: usize,
    delta: usize,
) {
    core::arch::naked_asm!(
        "sub sp, sp, #32",
        "str x30, [sp, #16]",
        "str d8, [sp, #8]",
        "eor x0, x0, x1",
        "add x0, x0, x4",
        "fmov d8, x0",
        "mov x0, x3",
        "mov x1, xzr",
        "blr x2",
        "ldr d8, [sp, #8]",
        "ldr x30, [sp, #16]",
        "add sp, sp, #32",
        "ret",
    )
}

/// A host whose roots are the test host's and what the scan names.
struct Ctx {
    kind: Kind,
    host: TestHost,
    /// (cell, form) of everything the scan named.
    named: Vec<(usize, Form)>,
    /// Cells the scan handed to the collection as roots.
    visited: Vec<usize>,
    /// Calls of `roots` so far (the verifier asks again; only the collection's own call is recorded).
    calls: usize,
}

impl Host for Ctx {
    fn roots(&mut self, kind: Kind, visit: &mut dyn FnMut(usize)) {
        self.host.roots(kind, visit);
        let first = self.calls == 0;
        self.calls += 1;
        let (named, visited) = (&mut self.named, &mut self.visited);
        scan::for_each_word(&mut |word, _| {
            scan::named(word, &mut |cell, form| {
                if first {
                    named.push((cell.header as usize, form));
                }
                // An old target in a young collection is left alone.
                if kind == Kind::Young && cell.generation == Gen::Old {
                    return;
                }
                if first {
                    visited.push(cell.header as usize);
                }
                visit(cell.header as usize);
            });
        });
    }
    fn trace(&mut self, cell: *mut u8, lo: usize, hi: usize, visit: &mut dyn FnMut(usize, usize)) {
        self.host.trace(cell, lo, hi, visit);
    }
    fn finalize(&mut self, cell: *mut u8) {
        self.host.finalize(cell);
    }
}

#[inline(never)]
fn run(ctx: &mut Ctx) {
    match ctx.kind {
        Kind::Young => collect_young(ctx),
        Kind::Full => collect_full(ctx),
    }
}

extern "C" fn collect(arg: usize, origin: *const ScanOrigin) {
    let ctx = unsafe { &mut *(arg as *mut Ctx) };
    if origin.is_null() {
        scan::scan_origin!();
        run(ctx);
    } else {
        let _published = scan::OriginGuard::enter(unsafe { &*origin });
        run(ctx);
    }
}

/// Rule NP-5: the collection is asked for through an early entry.
extern "C" fn collect_entered(arg: usize, _origin: *const ScanOrigin) {
    let ctx = unsafe { &mut *(arg as *mut Ctx) };
    scan::from_entry(|| run(ctx));
}

/// A new young cell: its address xor `MASK`, and its slot's bytes.
#[inline(never)]
fn make(total: usize) -> (usize, usize) {
    let c = young(total, false);
    (c ^ MASK, cell_of(c).unwrap().bytes)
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

#[derive(Clone, Copy, Debug)]
enum Hold {
    Reg,
    Slot,
    RegPlain,
    /// In d8 (AArch64): the collection's own entry captures the origin.
    #[cfg(target_arch = "aarch64")]
    FpRegPlain,
    /// In d8 of a frame that calls the early entry.
    #[cfg(target_arch = "aarch64")]
    FpRegAboveEntry,
    Nothing,
    /// In a slot; the collection's own entry captures the origin (below the slot).
    SlotPlain,
    /// In a slot of a frame BELOW an early entry.
    SlotBelowEntry,
    /// In a slot / in r12 of a frame that calls the early entry.
    SlotAboveEntry,
    RegAboveEntry,
    /// In a slot between an outer early entry and an inner one.
    SlotBetweenEntries,
}

struct Seen {
    /// The forms under which the scan named the cell `d ^ MASK`.
    forms: Vec<Form>,
    /// Was that cell handed to the collection as a root?
    visited: bool,
}

/// One collection while `(d ^ MASK) + delta` is held as `hold` says.
/// The caller has called `wipe()` after the last call that saw the plain address: this
/// frame and the ones below it lie where that call's frames were.
#[inline(never)]
fn collect_holding(hold: Hold, kind: Kind, d: usize, delta: usize) -> Seen {
    let mut ctx = Ctx {
        kind,
        host: host(&[]),
        named: Vec::new(),
        visited: Vec::new(),
        calls: 0,
    };
    let arg = &mut ctx as *mut Ctx as usize;
    match hold {
        Hold::Reg => hold_in_r12(d, MASK, collect, arg, delta),
        Hold::Slot => hold_in_slot(d, MASK, collect, arg, delta),
        Hold::RegPlain => hold_in_r12_plain(d, MASK, collect, arg, delta),
        #[cfg(target_arch = "aarch64")]
        Hold::FpRegPlain => hold_in_d8_plain(d, MASK, collect, arg, delta),
        #[cfg(target_arch = "aarch64")]
        Hold::FpRegAboveEntry => hold_in_d8_plain(d, MASK, collect_entered, arg, delta),
        Hold::Nothing => hold_in_r12(MASK, MASK, collect, arg, 0),
        Hold::SlotPlain => hold_in_slot_plain(d, MASK, collect, arg, delta),
        Hold::SlotBelowEntry => {
            scan::from_entry(|| hold_in_slot_plain(d, MASK, collect, arg, delta))
        }
        Hold::SlotAboveEntry => hold_in_slot_plain(d, MASK, collect_entered, arg, delta),
        Hold::RegAboveEntry => hold_in_r12_plain(d, MASK, collect_entered, arg, delta),
        Hold::SlotBetweenEntries => {
            scan::from_entry(|| hold_in_slot_plain(d, MASK, collect_entered, arg, delta))
        }
    }
    let c = d ^ MASK;
    Seen {
        forms: ctx.named.iter().filter(|e| e.0 == c).map(|e| e.1).collect(),
        visited: ctx.visited.contains(&c),
    }
}

/// The held word keeps the cell and is named as `want`; without the word the cell is freed.
fn held(hold: Hold, total: usize, delta: impl Fn(usize) -> usize, want: Form) {
    for kind in [Kind::Young, Kind::Full] {
        let (d, bytes) = make(total);
        wipe();
        let seen = collect_holding(hold, kind, d, delta(bytes));
        assert!(
            seen.forms.contains(&want),
            "{hold:?} {kind:?}: the scan named the cell as {:?}, not as {want:?}",
            seen.forms
        );
        assert!(
            generation_of(d ^ MASK).is_some(),
            "{hold:?} {kind:?}: the held cell was freed"
        );
        let (d, _) = make(total);
        wipe();
        let seen = collect_holding(Hold::Nothing, kind, d, 0);
        assert!(
            seen.forms.is_empty(),
            "control {kind:?}: a word names the cell nobody holds: {:?}",
            seen.forms
        );
        assert!(
            cell_of(d ^ MASK).is_none(),
            "control {kind:?}: the cell nobody holds survived"
        );
    }
}

#[test]
fn scan_finds_register_only_reference() {
    held(Hold::Reg, 64, |_| 8, Form::Start);
}

#[test]
fn scan_origin_macro_captures_the_registers() {
    held(Hold::RegPlain, 64, |_| 8, Form::Start);
}

/// A boxed reference that lives only in a callee-saved FP register
/// (`PHEAP_SABOTAGE=nofpreg` and `noregs` must fail this).
#[cfg(target_arch = "aarch64")]
#[test]
fn scan_finds_a_boxed_reference_held_only_in_d8() {
    held(
        Hold::FpRegPlain,
        64,
        |_| (crate::value::POINTER_TAG as usize).wrapping_add(8),
        Form::Boxed,
    );
}

#[cfg(target_arch = "aarch64")]
#[test]
fn early_origin_keeps_a_cell_held_in_a_callee_saved_fp_register() {
    scan::test_force_scan();
    for kind in [Kind::Young, Kind::Full] {
        assert!(
            kept_when(Hold::FpRegAboveEntry, kind),
            "{kind:?}: d8 of the entry's caller was not scanned"
        );
    }
}

#[test]
fn scan_finds_header_address() {
    held(Hold::Slot, 64, |_| 0, Form::Header);
}

#[test]
fn scan_finds_interior() {
    held(Hold::Slot, 64, |_| 24, Form::Interior);
    held(Hold::Slot, 64, |_| 29, Form::Interior);
}

#[test]
fn scan_finds_end_address() {
    held(Hold::Slot, 64, |bytes| bytes, Form::End);
}

#[test]
fn scan_finds_biased_receiver() {
    held(Hold::Slot, 64, |_| 8usize.wrapping_sub(FLOOR), Form::Bias);
}

/// The bias form names a cell by its exact start only (`word + floor == header + header size`): a word
/// whose biased value is the header address, an interior address or the end address names nothing.
#[test]
fn scan_bias_form_names_a_cell_by_its_exact_start_only() {
    for kind in [Kind::Young, Kind::Full] {
        for pick in 0..3 {
            let (d, bytes) = make(64);
            let delta = [0, 24, bytes][pick];
            wipe();
            let seen = collect_holding(Hold::Slot, kind, d, delta.wrapping_sub(FLOOR));
            assert!(
                seen.forms.is_empty(),
                "{kind:?}: a biased word {delta} bytes past the header named the cell: {:?}",
                seen.forms
            );
            assert!(
                cell_of(d ^ MASK).is_none(),
                "{kind:?}: a biased word {delta} bytes past the header kept the cell"
            );
        }
    }
}

/// The floor is added once: a word two floors below the start, or one floor above it, is not the bias
/// form of this cell.
#[test]
fn scan_bias_form_adds_the_floor_exactly_once() {
    let (d, _) = make(64);
    let c = d ^ MASK;
    let mut n = 0;
    for word in [
        (c + 8).wrapping_sub(2 * FLOOR),
        c + 8 + FLOOR,
        (c + 8).wrapping_sub(FLOOR - 4096),
        (c + 8).wrapping_sub(FLOOR + 4096),
    ] {
        scan::named(word as u64, &mut |cell, _| {
            n += (cell.header as usize == c) as usize
        });
    }
    assert_eq!(
        n, 0,
        "a word that is not `cell address - floor` named the cell through the bias form"
    );
    let mut forms = Vec::new();
    scan::named((c + 8).wrapping_sub(FLOOR) as u64, &mut |cell, form| {
        if cell.header as usize == c {
            forms.push(form as u8);
        }
    });
    assert_eq!(forms, [Form::Bias as u8]);
}

#[test]
fn scan_finds_boxed_start() {
    held(Hold::Slot, 64, |_| 8 + 0x7FFD_0000_0000_0000, Form::Boxed);
    // A boxed word names a start only.
    let (d, _) = make(64);
    wipe();
    let seen = collect_holding(Hold::Slot, Kind::Young, d, 24 + 0x7FFD_0000_0000_0000);
    assert!(
        seen.forms.is_empty() && cell_of(d ^ MASK).is_none(),
        "a boxed interior word kept a cell"
    );
}

#[test]
fn scan_finds_large_run_interior() {
    let total = MAX_SMALL_BYTES + 4 * PAGE;
    held(Hold::Slot, total, |_| 3 * PAGE + 5, Form::Interior);
    held(Hold::Slot, total, |bytes| bytes, Form::End);
}

#[test]
fn free_slot_word_keeps_nothing() {
    let (d, bytes) = make(64);
    wipe();
    let seen = collect_holding(Hold::Nothing, Kind::Young, d, 0);
    assert!(seen.forms.is_empty() && cell_of(d ^ MASK).is_none());
    for delta in [
        0,
        8,
        24,
        bytes - 1,
        8usize.wrapping_sub(FLOOR),
        8 + 0x7FFD_0000_0000_0000,
    ] {
        for kind in [Kind::Young, Kind::Full] {
            let seen = collect_holding(Hold::Slot, kind, d, delta);
            assert!(
                seen.forms.is_empty(),
                "a word into a free slot named it: {:?}",
                seen.forms
            );
            assert!(
                cell_of(d ^ MASK).is_none(),
                "a word into a free slot made it a cell"
            );
        }
    }
}

#[test]
fn foreign_heap_word_is_ignored() {
    let _own = young(64, false);
    let (cell_tx, cell_rx) = std::sync::mpsc::channel::<usize>();
    let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
    let other = std::thread::spawn(move || {
        cell_tx.send(young(64, false)).unwrap();
        done_rx.recv().unwrap();
        thread_exit();
    });
    let c = cell_rx.recv().unwrap();
    // The cell is allocated in the other thread's heap for as long as it waits.
    for a in [c, c + 8, c + 24, c + 64] {
        let (holds, ends) = cells_named(a);
        assert!(
            holds.is_none() && ends.is_none(),
            "a cell of another heap answered"
        );
        assert!(!contains(a));
    }
    let mut n = 0;
    for word in [
        c,
        c + 8,
        c + 24,
        c + 64,
        (c + 8).wrapping_sub(FLOOR),
        c + 8 + 0x7FFD_0000_0000_0000,
    ] {
        // The biased word may fall into this thread's own heap; it must not name the foreign cell.
        scan::named(word as u64, &mut |cell, _| {
            n += (cell.header as usize == c) as usize
        });
    }
    assert_eq!(n, 0, "a word into another thread's heap named a cell");
    done_tx.send(()).unwrap();
    other.join().unwrap();
}

/// One collection of `kind` with a fresh young cell held as `hold` says: was it kept?
#[inline(never)]
fn kept_when(hold: Hold, kind: Kind) -> bool {
    let (d, _) = make(64);
    wipe();
    let seen = collect_holding(hold, kind, d, 8);
    let alive = generation_of(d ^ MASK).is_some();
    assert_eq!(
        seen.visited, alive,
        "{hold:?} {kind:?}: named {:?}, visited {}, alive {alive}",
        seen.forms, seen.visited
    );
    alive
}

#[test]
fn early_origin_frees_a_cell_held_only_below_it() {
    scan::test_force_scan();
    for kind in [Kind::Young, Kind::Full] {
        assert!(
            !kept_when(Hold::SlotBelowEntry, kind),
            "{kind:?}: a frame below the early entry was scanned"
        );
        // Control: the same holder with no early entry above it is scanned.
        assert!(
            kept_when(Hold::SlotPlain, kind),
            "{kind:?}: the holder's slot was not scanned from the collection's own entry"
        );
    }
}

#[test]
fn early_origin_keeps_a_cell_held_in_a_caller_slot() {
    scan::test_force_scan();
    for kind in [Kind::Young, Kind::Full] {
        assert!(
            kept_when(Hold::SlotAboveEntry, kind),
            "{kind:?}: a slot of the entry's caller was not scanned"
        );
    }
}

#[test]
fn early_origin_keeps_a_cell_held_in_a_callee_saved_register() {
    scan::test_force_scan();
    for kind in [Kind::Young, Kind::Full] {
        assert!(
            kept_when(Hold::RegAboveEntry, kind),
            "{kind:?}: r12 of the entry's caller was not scanned"
        );
    }
}

#[test]
fn inner_early_entry_takes_over_from_an_outer_one() {
    scan::test_force_scan();
    for kind in [Kind::Young, Kind::Full] {
        assert!(
            kept_when(Hold::SlotBetweenEntries, kind),
            "{kind:?}: a frame between two early entries was not scanned"
        );
    }
}

#[test]
fn early_entry_outside_scan_mode_captures_nothing() {
    // Not in scan mode the collection's own entry is the origin: a holder below `from_entry` is scanned.
    for kind in [Kind::Young, Kind::Full] {
        assert!(
            kept_when(Hold::SlotBelowEntry, kind),
            "{kind:?}: from_entry captured an origin outside scan mode"
        );
    }
}

#[test]
fn old_target_in_young_is_left_alone() {
    let old = born_old(64, false);
    let before = flags(old);
    let seen = collect_holding(Hold::Slot, Kind::Young, old ^ MASK, 8);
    assert!(
        seen.forms.contains(&Form::Start),
        "the scan did not name the old cell: {:?}",
        seen.forms
    );
    assert!(
        !seen.visited,
        "an old cell was made a root of a young collection"
    );
    assert_eq!(generation_of(old), Some(Gen::Old));
    assert_eq!(
        flags(old),
        before,
        "the old cell's flags changed (pinned or remembered)"
    );
    // A full collection takes the same word as a root.
    let seen = collect_holding(Hold::Slot, Kind::Full, old ^ MASK, 8);
    assert!(seen.visited && generation_of(old).is_some());
}
