//! Compile-time evaluation (CTEVAL) runner, runtime half.
//!
//! A binary compiled with `PERRY_CTEVAL=1` calls [`js_cteval_enter`] in `main`
//! after the runtime prelude and the eager literal pools, right before the
//! first module body. Without `PERRY_CTEVAL_OUT` it returns at once. With it,
//! it calls the generated runner, which runs the candidate module inits and
//! hands their module globals to [`js_cteval_cut`]: the cut images the cells
//! those roots reach (roots only: never the collector's other roots), writes
//! the image to `PERRY_CTEVAL_OUT` and a text dump to `<out>.txt`, and exits.

#[cfg(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"))]
use crate::snap_image::format::{self, Image, Val};

/// Runs the CTEVAL runner when the run asks for an image.
#[unsafe(no_mangle)]
pub extern "C" fn js_cteval_enter(runner: extern "C" fn()) {
    if std::env::var_os("PERRY_CTEVAL_OUT").is_none() {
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
pub unsafe extern "C" fn js_cteval_cut(roots: *const *const u64, n: usize, names: *const u8, len: usize) {
    let Some(out) = std::env::var_os("PERRY_CTEVAL_OUT") else {
        return;
    };
    // SAFETY: the runner's constant tables.
    let (addrs, names) = unsafe {
        (
            std::slice::from_raw_parts(roots, n),
            std::slice::from_raw_parts(names, len),
        )
    };
    // SAFETY: each root is a module global, a live JSValue word.
    let words: Vec<u64> = addrs.iter().map(|&a| unsafe { std::ptr::read_volatile(a) }).collect();
    let names: Vec<(String, String)> = String::from_utf8_lossy(names)
        .lines()
        .map(|l| {
            let (m, g) = l.split_once('\t').unwrap_or((l, ""));
            (m.to_owned(), g.to_owned())
        })
        .collect();
    let ok = capture(&out, &words, &names);
    std::process::exit(if ok { 0 } else { 70 });
}

#[cfg(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"))]
fn capture(out: &std::ffi::OsStr, words: &[u64], names: &[(String, String)]) -> bool {
    let (img, vals) = crate::snap_image::build_from(None, Vec::new(), true, Some(words));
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
    seen.iter().enumerate().filter_map(|(i, &s)| s.then_some(i)).collect()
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
        Val::Ext { hi, region, off, .. } => format!("ext region {region} off {off:#x} tag {hi:#x}"),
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
        let (m, g) = names.get(i).map_or(("?", "?"), |(m, g)| (m.as_str(), g.as_str()));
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
        for st in img.stops.iter().filter(|st| cells.binary_search(&(st.cell as usize)).is_ok()) {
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
            if why.is_empty() { "imaged".to_owned() } else { format!("not-imaged {}", why.join(",")) }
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
        let _ = writeln!(s, "cell\t{i}\ttype {}\tsize {}\tslots [{}]", c.obj_type, c.size, slots.join("; "));
    }
    for st in &img.stops {
        let _ = writeln!(s, "stop\tcell {}\tkind {}\toff {}\tvalue {:#x}", st.cell, st.kind, st.off, st.value);
    }
    s
}
