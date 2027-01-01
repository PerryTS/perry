//! Each case runs in a process of its own (this test binary, filtered to the
//! probe): what is owed and the helper thread belong to the process.

use super::*;
use crate::arena::{map_paged, unmap_paged};
use crate::pheap::REGION_BYTES as REGION;
use std::time::{Duration, Instant};

const ENV: &str = "PERRY_GIVE_BACK_PROBE";
const REGIONS_TO_GIVE: usize = 32;

fn in_a_process(case: &str) {
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "gc::give_back::tests::probe",
            "--exact",
            "--nocapture",
            "--test-threads=2",
        ])
        .env(ENV, case)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success() && text.contains("1 passed"),
        "{case}: {text}{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn probe() {
    let Ok(case) = std::env::var(ENV) else { return };
    match case.as_str() {
        "helper" => helper_gives_back(),
        "refused" => without_a_thread_it_goes_in_portions(),
        "growth" => a_growing_heap_pays_first(),
        "taken" => a_region_taken_back_keeps_its_cells(),
        "native" => native_memory_goes_in_portions(),
        #[cfg(unix)]
        "fork" => a_forked_child_starts_its_own(),
        _ => unreachable!(),
    }
}

#[test]
fn the_helper_gives_regions_back() {
    in_a_process("helper");
}
#[test]
fn a_refused_thread_leaves_portions() {
    in_a_process("refused");
}
#[cfg(target_os = "linux")]
#[test]
fn growth_while_memory_is_owed_adds_nothing() {
    in_a_process("growth");
}
#[test]
fn a_claim_before_the_release_takes_the_region_back() {
    in_a_process("taken");
}
#[cfg(all(target_os = "linux", feature = "alloc-mimalloc"))]
#[test]
fn the_allocator_is_purged_in_portions() {
    in_a_process("native");
}
#[cfg(unix)]
#[test]
fn a_fork_while_memory_is_owed() {
    in_a_process("fork");
}

fn refuse(on: bool) {
    helper::tests::REFUSE.store(on, SeqCst);
}
fn filled(n: usize) -> Vec<usize> {
    let map = |i: usize| {
        let base = map_paged(1);
        assert_ne!(base, 0);
        unsafe { std::ptr::write_bytes(base as *mut u8, i as u8 | 1, REGION) };
        base
    };
    (0..n).map(map).collect()
}
fn hand_all(regions: &[usize]) {
    for base in regions {
        unmap_paged(*base, 1);
    }
}
fn wait_until_paid() {
    let start = Instant::now();
    while owed() || TURN.load(SeqCst) {
        assert!(start.elapsed() < Duration::from_secs(20), "still owed");
        std::thread::sleep(Duration::from_millis(1));
    }
}
#[cfg(target_os = "linux")]
fn resident() -> usize {
    let statm = std::fs::read_to_string("/proc/self/statm").unwrap();
    let pages: usize = statm.split(' ').nth(1).unwrap().parse().unwrap();
    pages * unsafe { libc::sysconf(libc::_SC_PAGESIZE) as usize }
}

fn helper_gives_back() {
    let one = filled(1);
    hand_all(&one);
    settle();
    assert!(!owed() && !helper::running(), "one region needs no thread");
    let regions = filled(REGIONS_TO_GIVE);
    #[cfg(target_os = "linux")]
    let full = resident();
    hand_all(&regions);
    settle();
    assert!(helper::running());
    wait_until_paid();
    #[cfg(target_os = "linux")]
    assert!(resident() + (REGIONS_TO_GIVE - 2) * REGION < full);
    // The slots are free again, and read zero.
    let again = map_paged(1);
    assert!(regions.contains(&again) || one.contains(&again));
    assert_eq!(unsafe { *(again as *const u64) }, 0);
}

fn without_a_thread_it_goes_in_portions() {
    refuse(true);
    let regions = filled(REGIONS_TO_GIVE);
    hand_all(&regions);
    // Nothing is mapped where memory is still owed.
    settle();
    assert!(!helper::running() && owed_here());
    assert_eq!(ENTRIES.load(SeqCst), REGIONS_TO_GIVE - 1, "one per call");
    assert!(
        regions
            .iter()
            .all(|b| crate::arena::paged_span(*b).is_none())
    );
    let mut steps = 1;
    while owed_here() {
        portion();
        steps += 1;
    }
    assert_eq!(steps, REGIONS_TO_GIVE);
    // A later attempt gets its thread.
    refuse(false);
    hand_all(&filled(4));
    settle();
    assert!(helper::running());
    wait_until_paid();
}

#[cfg(not(target_os = "linux"))]
fn a_growing_heap_pays_first() {}
#[cfg(target_os = "linux")]
fn a_growing_heap_pays_first() {
    refuse(true);
    let regions = filled(REGIONS_TO_GIVE);
    let full = resident();
    hand_all(&regions);
    let mut peak = 0;
    for _ in 0..REGIONS_TO_GIVE {
        before_growth(1);
        filled(1);
        peak = peak.max(resident());
    }
    assert!(peak < full + REGION, "{peak} resident, {full} before");
    assert!(!owed());
}

fn a_region_taken_back_keeps_its_cells() {
    refuse(true);
    crate::pheap::test_region_taken_back(portion);
}

#[cfg(not(all(target_os = "linux", feature = "alloc-mimalloc")))]
fn native_memory_goes_in_portions() {}
#[cfg(all(target_os = "linux", feature = "alloc-mimalloc"))]
fn native_memory_goes_in_portions() {
    refuse(true);
    const MIB: usize = 1 << 20;
    let blocks: Vec<Vec<u8>> = (0..128).map(|i| vec![i as u8 | 1; MIB]).collect();
    drop(blocks);
    unsafe { libmimalloc_sys::mi_collect_thread(true) };
    let full = resident();
    owe_purge(true);
    let (mut before, mut steps) = (full, 0);
    while owed() {
        portion();
        let now = resident();
        // A range of the allocator's bitmap: at most 64 slices of 64 KiB.
        assert!(before < now + 5 * MIB, "{} bytes at once", before - now);
        (before, steps) = (now, steps + 1);
    }
    assert!(full > before + 100 * MIB, "{full} then {before}");
    assert!(steps >= 25, "{steps} portions");
}

#[cfg(unix)]
fn a_forked_child_starts_its_own() {
    hand_all(&filled(4));
    settle();
    assert!(helper::running());
    for round in 0..50 {
        // The parent's helper is at work while the process is copied.
        hand_all(&filled(REGIONS_TO_GIVE));
        owe_purge(true);
        let pid = unsafe { libc::fork() };
        assert!(pid >= 0);
        if pid == 0 {
            // No panic may unwind into the copied test harness.
            unsafe { libc::alarm(30) };
            let mut ok = !helper::running();
            hand_all(&filled(4));
            settle();
            ok &= helper::running();
            while owed() || TURN.load(SeqCst) {
                std::thread::yield_now();
            }
            unsafe { libc::_exit(if ok { 0 } else { 1 }) };
        }
        let mut status = 0;
        assert_eq!(unsafe { libc::waitpid(pid, &mut status, 0) }, pid);
        assert_eq!(status, 0, "child of round {round}");
        assert!(helper::running());
    }
    wait_until_paid();
}
