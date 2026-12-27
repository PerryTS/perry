//! Compile-time evaluation (CTEVAL) runner, runtime half.
//!
//! A binary compiled with `PERRY_CTEVAL=1` calls [`js_cteval_enter`] in `main`
//! after the runtime prelude and the eager literal pools, right before the
//! first module body. Without `PERRY_CTEVAL_OUT` it returns at once. With it,
//! it calls the generated runner, which runs the candidate module inits and
//! hands their module globals to [`js_cteval_cut`]: the cut images the cells
//! those roots reach (roots only: never the collector's other roots), writes
//! the image to `PERRY_CTEVAL_OUT`, a text dump to `<out>.txt` and the modules
//! that tripped to `<out>.trips`, and exits. The runner binary's link wraps
//! every `dispatch` entry with the gate in `cteval_gate`; a program link does
//! not, so the gate costs a program nothing.

#[cfg(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"))]
use crate::snap_image::format::{self, Image, Val};

/// Runs the CTEVAL runner when the run asks for an image.
#[unsafe(no_mangle)]
pub extern "C" fn js_cteval_enter(runner: extern "C" fn()) {
    if std::env::var_os("PERRY_CTEVAL_OUT").is_none() {
        // Verify mode: the runner runs the inits again and the cut compares.
        if verifying() {
            runner();
        }
        return;
    }
    runner();
    // The runner ends in the cut, which exits; a runner that returns has no cut.
    eprintln!("perry: cteval: the runner returned without a cut");
    std::process::exit(71);
}

/// The CTEVAL cut: `roots` are `n` module-global addresses, `names` one
/// `<module>\t<global>\n` line per root.
///
/// # Safety
/// `roots` holds `n` addresses of live JSValue words; `names` is `len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_cteval_cut(
    roots: *const *const u64,
    n: usize,
    names: *const u8,
    len: usize,
) {
    // SAFETY: the runner's constant tables.
    let (addrs, names) = unsafe {
        (
            std::slice::from_raw_parts(roots, n),
            std::slice::from_raw_parts(names, len),
        )
    };
    // SAFETY: each root is a module global, a live JSValue word.
    let words: Vec<u64> = addrs
        .iter()
        .map(|&a| unsafe { std::ptr::read_volatile(a) })
        .collect();
    let names: Vec<(String, String)> = String::from_utf8_lossy(names)
        .lines()
        .map(|l| {
            let (m, g) = l.split_once('\t').unwrap_or((l, ""));
            (m.to_owned(), g.to_owned())
        })
        .collect();
    let Some(out) = std::env::var_os("PERRY_CTEVAL_OUT") else {
        if verifying() {
            verify_cut(addrs, &names);
        }
        return;
    };
    // The modules whose init tripped or threw: the compiler keeps their
    // normal init (and drops what they import or are imported by).
    let trips: String = TRIPS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .map(|(m, why)| format!("{m}\t{why}\n"))
        .collect();
    let mut trips_path = std::path::PathBuf::from(&out).into_os_string();
    trips_path.push(".trips");
    if std::fs::write(&trips_path, trips).is_err() {
        std::process::exit(70);
    }
    let ok = capture(&out, &words, &names);
    std::process::exit(if ok { 0 } else { 70 });
}

/// True while the capture run executes a candidate init: the dispatch gate
/// (`cteval_gate`, linked in by the runner link's `--wrap`) checks only then.
pub(crate) static RUNNING: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// The first trip of the running init: why (the entry and the native).
pub(crate) static TRIP: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// (module, why) of every init that tripped or threw during the capture.
static TRIPS: std::sync::Mutex<Vec<(String, String)>> = std::sync::Mutex::new(Vec::new());

/// Attached inits that threw in verify mode (each a difference).
static VERIFY_THROWS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// The runner's call of one candidate init. The capture runs it with the
/// dispatch gate on and under a trap: a trip (the gate throws, and records
/// the trip even if the init catches that throw) or any throw marks only
/// this module, and the run goes on with the next init. Verify mode runs it
/// under the trap too; a throw there is a difference.
///
/// # Safety
/// `init` is a module's `__init`; `name` is `len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_cteval_run(init: extern "C-unwind" fn(), name: *const u8, len: usize) {
    use std::sync::atomic::Ordering;
    // SAFETY: the runner's constant module name.
    let name =
        String::from_utf8_lossy(unsafe { std::slice::from_raw_parts(name, len) }).into_owned();
    let capture = std::env::var_os("PERRY_CTEVAL_OUT").is_some();
    *TRIP.lock().unwrap_or_else(|e| e.into_inner()) = None;
    RUNNING.store(capture, Ordering::SeqCst);
    let outcome = crate::exception::catch_js_throw(|| init());
    RUNNING.store(false, Ordering::SeqCst);
    let trip = TRIP.lock().unwrap_or_else(|e| e.into_inner()).take();
    let why = match (trip, outcome) {
        (Some(why), _) => why,
        (None, Err(_)) => "throw".to_owned(),
        (None, Ok(())) => return,
    };
    if capture {
        TRIPS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((name, why));
    } else {
        VERIFY_THROWS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(format!("init of {name}: {why}"));
    }
}

/// `PERRY_CTEVAL_VERIFY` set (and not `0`) on a binary with an image.
fn verifying() -> bool {
    std::env::var_os("PERRY_CTEVAL_VERIFY").is_some_and(|v| !v.is_empty() && v != "0")
}

crate::perry_thread_local! {
    /// Only the runner that captured these image words may compare them at its cut.
    static VERIFY: std::cell::Cell<Option<Vec<(usize, u64)>>> = const { std::cell::Cell::new(None) };
}

fn scan_verify_roots(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    VERIFY.with(|slot| {
        if let Some(mut roots) = slot.take() {
            for (_, word) in &mut roots {
                visitor.visit_nanbox_u64_slot(word);
            }
            slot.set(Some(roots));
        }
    });
}

/// The runner's first call. Verify mode: remembers the image value of every
/// root whose module is attached, then clears every attach flag, so the inits
/// the runner calls next run their statements as a program without an image
/// would. Returns whether the runner runs every candidate init (the capture)
/// rather than the attached ones (verify mode).
///
/// # Safety
/// `roots` and `flags` hold `n` addresses each: a module global and its
/// module's attach flag.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_cteval_begin(
    roots: *const *const u64,
    flags: *const *mut u8,
    n: usize,
) -> bool {
    if std::env::var_os("PERRY_CTEVAL_OUT").is_some() || !verifying() {
        return true;
    }
    // SAFETY: the runner's constant tables.
    let (roots, flags) = unsafe {
        (
            std::slice::from_raw_parts(roots, n),
            std::slice::from_raw_parts(flags, n),
        )
    };
    let mut saved = Vec::new();
    for i in 0..n {
        // SAFETY: a live attach flag and module global.
        unsafe {
            if std::ptr::read_volatile(flags[i]) != 0 {
                saved.push((i, std::ptr::read_volatile(roots[i])));
            }
        }
    }
    for &f in flags {
        // SAFETY: as above.
        unsafe { std::ptr::write_volatile(f, 0) };
    }
    crate::gc::gc_register_mutable_root_scanner_named_once("cteval::verify", scan_verify_roots);
    VERIFY.with(|slot| slot.set(Some(saved)));
    false
}

/// The structural comparison of verify mode: an image graph against the graph
/// the inits built again. Cells pair one to one (identity is part of the
/// value); paired cells have the same type, size, non-slot bytes and slot
/// offsets, and their slots compare in turn.
struct Verify {
    pairs: std::collections::HashMap<usize, usize>,
    back: std::collections::HashMap<usize, usize>,
    work: Vec<(String, usize, usize)>,
    diffs: Vec<String>,
}

impl Verify {
    fn split(bits: u64) -> (u64, usize) {
        use crate::value::{POINTER_MASK, TAG_MASK};
        let tag = bits & TAG_MASK;
        if crate::value::is_heap_ref_bits(bits) {
            (tag, (bits & POINTER_MASK) as usize)
        } else {
            (0, bits as usize)
        }
    }

    fn word(&mut self, path: String, image: u64, fresh: u64) {
        if image == fresh {
            return;
        }
        let ((ti, ai), (tf, af)) = (Self::split(image), Self::split(fresh));
        if ti != tf || !crate::gc::image_cells::is_image_cell(ai) || af == 0 {
            self.diffs
                .push(format!("{path}: image {image:#x} fresh {fresh:#x}"));
            return;
        }
        match (self.pairs.get(&ai), self.back.get(&af)) {
            (Some(&f), _) if f != af => {
                self.diffs.push(format!(
                    "{path}: image cell {ai:#x} pairs {f:#x} and {af:#x}"
                ));
            }
            (_, Some(&i)) if i != ai => {
                self.diffs.push(format!(
                    "{path}: fresh cell {af:#x} pairs {i:#x} and {ai:#x}"
                ));
            }
            (Some(_), _) => {}
            _ => {
                self.pairs.insert(ai, af);
                self.back.insert(af, ai);
                self.work.push((path, ai, af));
            }
        }
    }

    /// Own traced slots of a cell: (offset from the header, bits).
    fn slots(header: usize) -> Vec<(usize, u64)> {
        let mut out = Vec::new();
        // SAFETY: a live cell (an image cell or one the inits just built).
        unsafe {
            crate::gc::image_cells::visit_own_slots(header, |off, bits| out.push((off, bits)));
        }
        out.sort_unstable();
        out
    }

    fn cell(&mut self, path: &str, ai: usize, af: usize) {
        use crate::gc::{GC_HEADER_SIZE, header_from_trusted_user_ptr};
        let (hi, hf) = (ai - GC_HEADER_SIZE, af - GC_HEADER_SIZE);
        // SAFETY: both are cell user addresses (see `word`).
        let (gi, gf) = unsafe {
            (
                &*header_from_trusted_user_ptr(ai as *const u8),
                &*header_from_trusted_user_ptr(af as *const u8),
            )
        };
        // The runtime's own recognizers must read the attached image cell as
        // they read the fresh one: an image cell lives outside the heap, and a
        // recognizer that proves a cell by its allocator would not see it.
        let view = |a: usize| {
            (
                crate::buffer::store::layout::byte_cell_type(a),
                crate::byte_cell_support::lookup_typed_array_kind(a),
                crate::closure::is_closure_ptr(a),
            )
        };
        if view(ai) != view(af) {
            self.diffs.push(format!(
                "{path}: type {} reads as {:?} attached, {:?} fresh",
                gi.obj_type,
                view(ai),
                view(af)
            ));
            return;
        }
        // An owner byte cell: the image holds it inline, a fresh one may hold
        // its bytes out of line; compare the extent and the bytes the runtime
        // reads, then the link.
        if gi.obj_type == gf.obj_type && crate::gc::is_byte_family_type(gi.obj_type) {
            // SAFETY: live byte cells.
            if let (Some(i), Some(f)) = unsafe {
                (
                    crate::buffer::store::owner_extent(ai),
                    crate::buffer::store::owner_extent(af),
                )
            } {
                if (i.0, i.1) != (f.0, f.1) || i.2 != f.2 {
                    self.diffs.push(format!(
                        "{path}: byte owner length {}/{} capacity {}/{} or bytes differ",
                        i.0, f.0, i.1, f.1
                    ));
                    return;
                }
                let link = crate::codegen_abi::BYTES_LINK;
                // SAFETY: the link word of each cell.
                let (li, lf) =
                    unsafe { (*((ai + link) as *const u64), *((af + link) as *const u64)) };
                self.word(format!("{path}+link"), li, lf);
                return;
            }
        }
        if gi.obj_type != gf.obj_type || gi.size != gf.size || gi._reserved != gf._reserved {
            self.diffs.push(format!(
                "{path}: header type {}/{} size {}/{} layout {:#x}/{:#x}",
                gi.obj_type, gf.obj_type, gi.size, gf.size, gi._reserved, gf._reserved
            ));
            return;
        }
        let (si, sf) = (Self::slots(hi), Self::slots(hf));
        if si.iter().map(|s| s.0).ne(sf.iter().map(|s| s.0)) {
            self.diffs.push(format!(
                "{path}: slot offsets differ ({} / {})",
                si.len(),
                sf.len()
            ));
            return;
        }
        let size = gi.size as usize;
        // SAFETY: `size` bytes from each header.
        let (bi, bf) = unsafe {
            (
                std::slice::from_raw_parts(hi as *const u8, size),
                std::slice::from_raw_parts(hf as *const u8, size),
            )
        };
        let mut o = GC_HEADER_SIZE;
        for &(s, _) in si.iter().chain(std::iter::once(&(size, 0))) {
            if let Some(d) = (o..s.min(size)).find(|&k| bi[k] != bf[k]) {
                self.diffs.push(format!(
                    "{path}: type {} byte {d} image {:#x} fresh {:#x}",
                    gi.obj_type, bi[d], bf[d]
                ));
                return;
            }
            o = s + 8;
        }
        for ((off, wi), (_, wf)) in si.into_iter().zip(sf) {
            self.word(format!("{path}+{off}"), wi, wf);
        }
    }

    fn run(&mut self) {
        while let Some((path, ai, af)) = self.work.pop() {
            self.cell(&path, ai, af);
            if self.diffs.len() >= 16 {
                return;
            }
        }
    }
}

/// The verify cut: each attached root's image value against the value the
/// inits computed again. Exits 72 on a difference; otherwise the program goes
/// on with the values the inits computed.
fn verify_cut(addrs: &[*const u64], names: &[(String, String)]) {
    let Some(saved) = VERIFY.with(std::cell::Cell::take) else {
        return;
    };
    let mut v = Verify {
        pairs: Default::default(),
        back: Default::default(),
        work: Vec::new(),
        diffs: Vec::new(),
    };
    for &(i, image) in &saved {
        // SAFETY: a module global.
        let fresh = unsafe { std::ptr::read_volatile(addrs[i]) };
        let name = names
            .get(i)
            .map_or("?".to_owned(), |(m, g)| format!("{m}.{g}"));
        v.word(name, image, fresh);
        v.run();
    }
    v.diffs.extend(
        VERIFY_THROWS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .drain(..),
    );
    // `PERRY_CTEVAL_VERIFY=quiet` prints differences only (parity runs).
    let quiet = std::env::var_os("PERRY_CTEVAL_VERIFY").is_some_and(|v| v == "quiet");
    if !quiet || !v.diffs.is_empty() {
        eprintln!(
            "perry: cteval verify: attached roots {} cells {} diffs {}",
            saved.len(),
            v.pairs.len(),
            v.diffs.len()
        );
    }
    if !v.diffs.is_empty() {
        for d in &v.diffs {
            eprintln!("perry: cteval verify: {d}");
        }
        std::process::exit(72);
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"))]
fn capture(out: &std::ffi::OsStr, words: &[u64], names: &[(String, String)]) -> bool {
    let (mut img, vals) = crate::snap_image::build_from(None, Vec::new(), true, Some(words));
    // Each root's form, by root index: the compiler emits the module globals from these.
    img.words = vals
        .iter()
        .enumerate()
        .map(|(i, v)| format::Word {
            region: format::WORD_DATA,
            off: i as u64,
            val: v.clone(),
        })
        .collect();
    let text = dump(&img, words, &vals, names);
    let mut txt = std::path::PathBuf::from(out).into_os_string();
    txt.push(".txt");
    std::fs::write(out, format::encode(&img)).is_ok() && std::fs::write(txt, text).is_ok()
}

#[cfg(not(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu")))]
fn capture(_out: &std::ffi::OsStr, _words: &[u64], _names: &[(String, String)]) -> bool {
    eprintln!("perry: cteval: no capture on this host");
    false
}

/// The cells a set of root forms reaches in `img`.
#[cfg(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"))]
fn reach(img: &Image, from: &[&Val]) -> Vec<usize> {
    let mut seen = vec![false; img.cells.len()];
    let mut work: Vec<usize> = Vec::new();
    let push = |v: &Val, work: &mut Vec<usize>, seen: &mut Vec<bool>| {
        if let Val::Cell { index, .. } = v {
            let i = *index as usize;
            if i < seen.len() && !seen[i] {
                seen[i] = true;
                work.push(i);
            }
        }
    };
    for v in from {
        push(v, &mut work, &mut seen);
    }
    while let Some(i) = work.pop() {
        for (_, v) in &img.cells[i].slots {
            push(v, &mut work, &mut seen);
        }
    }
    seen.iter()
        .enumerate()
        .filter_map(|(i, &s)| s.then_some(i))
        .collect()
}

#[cfg(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"))]
fn form(v: &Val, bits: u64) -> String {
    match v {
        Val::Scalar(_) => {
            let f = f64::from_bits(bits);
            match (bits >> 48, bits & 0xFFFF_FFFF_FFFF) {
                (0x7FFC, 1) => "undefined".to_owned(),
                (0x7FFC, 2) => "null".to_owned(),
                (0x7FFC, 3) => "false".to_owned(),
                (0x7FFC, 4) => "true".to_owned(),
                _ if !f.is_nan() => format!("number {f}"),
                _ => format!("scalar {bits:#x}"),
            }
        }
        Val::Cell { hi, index, .. } => format!("cell {index} tag {hi:#x}"),
        Val::Ext {
            hi, region, off, ..
        } => format!("ext region {region} off {off:#x} tag {hi:#x}"),
        Val::Opaque(b) => format!("opaque {b:#x}"),
        Val::Sym(b) => format!("sym {b:#x}"),
        Val::Derived(k) => format!("derived {k}"),
    }
}

/// The text dump: roots, then per module the cells its roots reach and the
/// stops among them (a module with a stop, an Ext or an opaque root word is
/// not imaged), then every cell with its slots.
#[cfg(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"))]
fn dump(img: &Image, words: &[u64], vals: &[Val], names: &[(String, String)]) -> String {
    use std::fmt::Write;
    let mut s = String::new();
    let bytes: usize = img.cells.iter().map(|c| c.size as usize).sum();
    let _ = writeln!(
        s,
        "cteval cells {} bytes {} stops {} roots {}",
        img.cells.len(),
        bytes,
        img.stops.len(),
        vals.len()
    );
    for (i, v) in vals.iter().enumerate() {
        let (m, g) = names
            .get(i)
            .map_or(("?", "?"), |(m, g)| (m.as_str(), g.as_str()));
        let _ = writeln!(s, "root\t{m}\t{g}\t{}", form(v, words[i]));
    }
    let mut modules: Vec<&str> = Vec::new();
    for (m, _) in names {
        if !modules.contains(&m.as_str()) {
            modules.push(m);
        }
    }
    for m in modules {
        let own: Vec<&Val> = vals
            .iter()
            .zip(names)
            .filter(|(_, (n, _))| n == m)
            .map(|(v, _)| v)
            .collect();
        let cells = reach(img, &own);
        let b: usize = cells.iter().map(|&i| img.cells[i].size as usize).sum();
        let mut why: Vec<String> = Vec::new();
        for st in img
            .stops
            .iter()
            .filter(|st| cells.binary_search(&(st.cell as usize)).is_ok())
        {
            why.push(format!("stop{}@{}", st.kind, st.cell));
        }
        for &i in &cells {
            for (off, v) in &img.cells[i].slots {
                match v {
                    Val::Ext { .. } => why.push(format!("ext@{i}+{off}")),
                    Val::Opaque(_) | Val::Sym(_) => why.push(format!("opaque@{i}+{off}")),
                    _ => {}
                }
            }
        }
        for v in &own {
            if matches!(v, Val::Ext { .. } | Val::Opaque(_) | Val::Sym(_)) {
                why.push("root-not-cell".to_owned());
            }
        }
        why.truncate(8);
        let _ = writeln!(
            s,
            "module\t{m}\troots {}\tcells {}\tbytes {}\t{}",
            own.len(),
            cells.len(),
            b,
            if why.is_empty() {
                "imaged".to_owned()
            } else {
                format!("not-imaged {}", why.join(","))
            }
        );
    }
    for (i, c) in img.cells.iter().enumerate() {
        let slots: Vec<String> = c
            .slots
            .iter()
            .map(|(off, v)| {
                let bits = match v {
                    Val::Scalar(b) => *b,
                    _ => 0,
                };
                format!("{off}={}", form(v, bits))
            })
            .collect();
        let _ = writeln!(
            s,
            "cell\t{i}\ttype {}\tsize {}\tslots [{}]",
            c.obj_type,
            c.size,
            slots.join("; ")
        );
    }
    for st in &img.stops {
        let _ = writeln!(
            s,
            "stop\tcell {}\tkind {}\toff {}\tvalue {:#x}",
            st.cell, st.kind, st.off, st.value
        );
    }
    s
}
