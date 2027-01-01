//! The Python analyzer's instruction and reaching-definition rules, in AT&T
//! x86 and LLVM AArch64 syntax. LLVM MC supplies the same printer as objdump.
use crate::graph::Node;
use std::collections::{BTreeSet, HashMap, HashSet};

macro_rules! rx {
    ($s:expr_2021) => {{
        static RX: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
        RX.get_or_init(|| regex::Regex::new($s).expect("constant instruction regex"))
    }};
}
pub(crate) use rx;
pub(crate) fn starts(s: &str, prefixes: &[&str]) -> bool {
    prefixes.iter().any(|p| s.starts_with(p))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Arch {
    X86,
    Arm64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Format {
    Elf,
    MachO,
    Coff,
}
impl Format {
    pub fn norm_owned(self, mut name: String) -> String {
        if self == Self::MachO && name.starts_with('_') {
            name.remove(0);
        }
        if name.starts_with("__imp_") {
            name.drain(..6);
        }
        name
    }
    pub fn norm(self, name: &str) -> String {
        let name = if self == Self::MachO {
            name.strip_prefix('_').unwrap_or(name)
        } else {
            name
        };
        name.strip_prefix("__imp_").unwrap_or(name).to_owned()
    }
}
#[derive(Debug, Clone)]
pub(crate) struct Insn {
    pub addr: u64,
    pub mn: String,
    pub ops: String,
    pub relocs: Vec<(String, String)>,
    /// The entries of the jump table this rip-relative instruction addresses
    /// (ELF x86-64: the table's `R_X86_64_PC32` entries into this
    /// instruction's own text section, as section addresses); `None` when it
    /// addresses none, or one that cannot be read.
    pub jump_table: Option<Vec<u64>>,
}
impl Insn {
    pub fn new(addr: u64, text: &str) -> Self {
        let (mut mn, mut raw) = text
            .trim()
            .split_once(char::is_whitespace)
            .unwrap_or((text.trim(), ""));
        raw = raw.trim();
        while [
            "notrack", "lock", "rep", "repe", "repne", "repz", "repnz", "bnd", "data16", "cs", "ds",
        ]
        .contains(&mn)
            && !raw.is_empty()
        {
            (mn, raw) = raw.split_once(char::is_whitespace).unwrap_or((raw, ""));
            raw = raw.trim();
        }
        let ops = raw
            .split("//")
            .next()
            .unwrap()
            .split(" # ")
            .next()
            .unwrap()
            .split('<')
            .next()
            .unwrap()
            .trim()
            .to_owned();
        Self {
            addr,
            mn: mn.to_owned(),
            ops,
            relocs: Vec::new(),
            jump_table: None,
        }
    }
}
pub(crate) fn x86_family(reg: &str) -> String {
    let reg = reg.trim_start_matches('%');
    if let Some(c) = rx!(r"^r(\d{1,2})[dwb]?$").captures(reg) {
        return format!("r{}", &c[1]);
    }
    let base = match reg {
        "al" | "ah" => "ax",
        "bl" | "bh" => "bx",
        "cl" | "ch" => "cx",
        "dl" | "dh" => "dx",
        "sil" => "si",
        "dil" => "di",
        "spl" => "sp",
        "bpl" => "bp",
        _ => {
            if starts(reg, &["r", "e"]) && reg.len() == 3 {
                &reg[1..]
            } else {
                reg
            }
        }
    };
    format!("r{base}")
}
fn a64_family(reg: &str) -> Option<String> {
    rx!(r"^[xw](\d{1,2})$")
        .captures(reg.trim())
        .map(|c| format!("x{}", &c[1]))
}
const X86_IMPLICIT: &[&str] = &["rax", "rcx", "rdx", "rsi", "rdi", "r11"];
const X86_CALLER_SAVED: &[&str] = &["rax", "rcx", "rdx", "rsi", "rdi", "r8", "r9", "r10", "r11"];
/// Caller-saved in the System V ABI, callee-saved in that of Windows.
const WIN64_CALLEE_SAVED: &[&str] = &["rsi", "rdi"];
const ARG_REGS: &[&str] = &[
    "rdi", "rsi", "rdx", "rcx", "r8", "r9", "x0", "x1", "x2", "x3", "x4", "x5", "x6", "x7", "x8",
];
const REGEX_REG: &str =
    r"%([re]?[a-z]{1,2}x?|r\d{1,2}[dwb]?|[re]?[sd]il?|[re]?[sb]pl?|[a-d][lh])\b";

fn writes(ins: &Insn, reg: &str, arch: Arch) -> bool {
    let mn = ins.mn.as_str();
    let ops = ins.ops.as_str();
    if arch == Arch::X86 {
        if mn.starts_with("call") {
            return X86_CALLER_SAVED.contains(&reg);
        }
        if starts(mn, &["j", "ret"]) {
            return false;
        }
        if starts(
            mn,
            &[
                "mul", "div", "imul", "idiv", "cqto", "cqo", "cltd", "cltq", "cwtl", "cpuid",
                "rdtsc", "rdtscp", "syscall", "rep", "movs", "stos", "lods", "scas", "cmps",
                "xgetbv", "rdrand", "rdseed",
            ],
        ) && X86_IMPLICIT.contains(&reg)
        {
            return true;
        }
        if starts(mn, &["xchg", "cmpxchg", "xadd"]) {
            // Beside its operands `cmpxchg` writes `rax`, and `cmpxchg16b` also `rdx`.
            if mn.starts_with("cmpxchg") && ["rax", "rdx"].contains(&reg) {
                return true;
            }
            let no_mem = rx!(r"\([^)]*\)").replace_all(ops, "");
            return rx!(REGEX_REG)
                .captures_iter(&no_mem)
                .any(|c| x86_family(&c[1]) == reg);
        }
        if mn.starts_with("pop") {
            return rx!(REGEX_REG)
                .captures(ops)
                .is_some_and(|c| x86_family(&c[1]) == reg);
        }
        if (mn.starts_with("cmp") && !starts(mn, &["cmps", "cmov"]))
            || starts(
                mn,
                &[
                    "test", "push", "ucomis", "comis", "vucomis", "vcomis", "nop",
                ],
            )
            || ["bt", "btl", "btq", "btw"].contains(&mn)
        {
            return false;
        }
        let mut depth = 0;
        let mut last = 0;
        for (i, c) in ops.char_indices() {
            match c {
                '(' => depth += 1,
                ')' => depth -= 1,
                ',' if depth == 0 => last = i + 1,
                _ => {}
            }
        }
        let dest = ops[last..].trim();
        dest.starts_with('%')
            && rx!(REGEX_REG)
                .captures(dest)
                .is_some_and(|c| x86_family(&c[1]) == reg)
    } else {
        if ["bl", "blr"].contains(&mn) || mn.starts_with("blra") {
            return reg == "x30"
                || reg
                    .strip_prefix('x')
                    .and_then(|s| s.parse::<u32>().ok())
                    .is_some_and(|n| n < 19);
        }
        if (ops.contains("]!") || rx!(r"\],\s*#").is_match(ops))
            && rx!(r"\[(x\d+|sp)")
                .captures(ops)
                .is_some_and(|c| &c[1] != "sp" && &c[1] == reg)
        {
            return true;
        }
        if [
            "b", "br", "ret", "cbz", "cbnz", "tbz", "tbnz", "nop", "dmb", "dsb", "isb", "hint",
            "brk", "udf", "yield", "prfm", "prfum", "cmp", "cmn", "tst", "fcmp", "fcmpe", "ccmp",
            "ccmn", "fccmp", "fccmpe", "bti", "pacibsp", "autibsp", "paciasp", "autiasp", "retab",
            "retaa",
        ]
        .contains(&mn)
            || starts(
                mn,
                &[
                    "b.", "str", "stp", "stur", "stlr", "st1", "st2", "st3", "st4", "stnp", "sttr",
                    "stg", "stz",
                ],
            )
        {
            return false;
        }
        let nwrite = if starts(mn, &["ldp", "ldnp", "ldaxp", "ldxp", "casp"]) {
            2
        } else {
            1
        };
        ops.split('[')
            .next()
            .unwrap()
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .take(nwrite)
            .any(|r| a64_family(r).as_deref() == Some(reg))
    }
}
/// `cl` keeps the places of a switch relative to the image: `leaq __ImageBase, %b;
/// movl $LN(%b,%i,4), %t; addq %b, %t`. `$LN` is a label inside the function, so the
/// table is the function's own and no table of callbacks.
fn msvc_table(window: &[Insn], entry: &Insn) -> bool {
    let names = |w: &Insn, name: &str| w.relocs.iter().any(|(_, t)| t.starts_with(name));
    entry.mn == "movl"
        && rx!(r"^(?:0x0)?\(%r\w+,%r\w+,4\), %\w+$").is_match(&entry.ops)
        && names(entry, "$LN")
        && window
            .iter()
            .any(|w| w.mn.starts_with("lea") && names(w, "__ImageBase"))
}
/// The load of the table entry whose sum with the base is the last write of `target`.
/// A case that loads `target` again and jumps to it calls what it loaded.
fn summed_entry<'a>(window: &'a [Insn], target: &str) -> Option<&'a Insn> {
    let last_write = |insns: &'a [Insn], reg: &str| {
        insns.iter().rposition(|w| {
            // `writes` takes `movslq` for a string `movs`, which writes more registers.
            writes(w, reg, Arch::X86) && (w.mn != "movslq" || w.ops.ends_with(&format!("%{reg}")))
        })
    };
    let sum = last_write(window, target.strip_prefix('%')?)?;
    let add = &window[sum];
    let c = rx!(r"^%(r\w+), %(r\w+)$").captures(&add.ops)?;
    if !add.mn.starts_with("add") {
        return None;
    }
    // The sum may be in the register of the base or in that of the entry.
    [&c[1], &c[2]].into_iter().find_map(|reg| {
        let load = &window[last_write(&window[..sum], reg)?];
        load.ops.contains(",4)").then_some(load)
    })
}
fn switch(insns: &[Insn], i: usize, arch: Arch) -> bool {
    let window = &insns[i.saturating_sub(8)..i];
    let ops = &insns[i].ops;
    if arch == Arch::X86 {
        if rx!(r"\*-?(0x[0-9a-f]+)?\((%r\w+)?,%r\w+,8\)").is_match(ops) {
            return window.iter().any(|w| w.mn.starts_with("lea"));
        }
        let target = ops.trim_start_matches('*').trim();
        summed_entry(window, target)
            .is_some_and(|entry| entry.mn.starts_with("movslq") || msvc_table(window, entry))
    } else {
        let reg = ops.split(',').next().unwrap().trim();
        let prefix = format!("{reg},");
        // A table of bytes or halfwords holds word distances. A table of words
        // holds byte distances: `ldrsw d, [table, index, lsl #2]`, `add r, r, d`.
        let wide = |k: usize| {
            let last = !window[k + 1..].iter().any(|w| writes(w, reg, arch));
            let ops = &window[k].ops;
            last && ops
                .strip_prefix(&format!("{reg}, {reg}, "))
                .is_some_and(|d| {
                    let load = format!("{d}, [");
                    window.iter().any(|l| {
                        l.mn == "ldrsw" && l.ops.starts_with(&load) && l.ops.ends_with(", lsl #2]")
                    })
                })
        };
        window.iter().enumerate().any(|(k, w)| {
            w.mn == "add"
                && w.ops.starts_with(&prefix)
                && (w.ops.contains("sxtw #2") || w.ops.contains("lsl #2") || wide(k))
        }) && window
            .iter()
            .any(|w| w.mn == "adr" && w.ops.starts_with(&prefix))
    }
}
fn got_symbol(ins: &Insn, tlvp: bool) -> Option<String> {
    ins.relocs
        .iter()
        .find(|(r, t)| {
            if tlvp {
                r.contains("TLVP_LOAD_PAGEOFF")
            } else {
                ["GOTPCREL", "GOT_LOAD", "GOTPAGE", "LD64_GOT", "ADR_GOT"]
                    .iter()
                    .any(|x| r.contains(x))
                    || t.starts_with("__imp_")
            }
        })
        .map(|(_, t)| t.clone())
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Flow {
    None,
    Call,
    Cond,
    Jump,
    Exit,
}
fn flow(ins: &Insn, arch: Arch) -> (Flow, Option<u64>) {
    let mn = ins.mn.as_str();
    let tgt = if ins.relocs.is_empty() && !ins.ops.starts_with('*') {
        rx!(r"\b0x([0-9a-f]+)\b")
            .captures(&ins.ops)
            .and_then(|c| u64::from_str_radix(&c[1], 16).ok())
    } else {
        None
    };
    if arch == Arch::X86 {
        if mn.starts_with("call") {
            (Flow::Call, None)
        } else if starts(mn, &["ret", "ud2", "hlt"]) {
            (Flow::Exit, None)
        } else if mn.starts_with("jmp") {
            (
                if tgt.is_some() {
                    Flow::Jump
                } else {
                    Flow::Exit
                },
                tgt,
            )
        } else if mn.starts_with('j') {
            (Flow::Cond, tgt)
        } else {
            (Flow::None, None)
        }
    } else {
        if ["bl", "blr"].contains(&mn) || mn.starts_with("blra") {
            (Flow::Call, None)
        } else if ["ret", "retaa", "retab", "brk", "udf", "br"].contains(&mn)
            || mn.starts_with("bra")
        {
            (Flow::Exit, None)
        } else if mn == "b" {
            (
                if tgt.is_some() {
                    Flow::Jump
                } else {
                    Flow::Exit
                },
                tgt,
            )
        } else if starts(mn, &["b.", "cbz", "cbnz", "tbz", "tbnz"]) {
            (Flow::Cond, tgt)
        } else {
            (Flow::None, None)
        }
    }
}
struct Cfg<'a> {
    insns: &'a [Insn],
    fmt: Format,
    starts: Vec<usize>,
    block_of: Vec<usize>,
    pred: Vec<BTreeSet<usize>>,
    /// The `(instruction, register)` queries of [`Cfg::pinned`] on the
    /// current recursion stack (a register copy followed back to itself).
    active: std::cell::RefCell<HashSet<(usize, String)>>,
}
/// What one register query found along every path it walked: `Err` some path
/// gives a value no relocation names; `Ok(Some(s))` every path that defines
/// the register loads `s`; `Ok(None)` no path defines it outside a query
/// already in progress (a copy cycle, which brings no value of its own).
type Pin = Result<Option<String>, ()>;
/// Join one path's finding into the paths' agreed symbol; `Ok(true)` when the
/// path closed a copy cycle (no value of its own).
fn join_pin(sym: &mut Option<String>, g: Pin) -> Result<bool, ()> {
    match g? {
        None => Ok(true),
        Some(g) if sym.as_ref().is_some_and(|s| s != &g) => Err(()),
        Some(g) => {
            *sym = Some(g);
            Ok(false)
        }
    }
}
impl<'a> Cfg<'a> {
    #[cfg(test)]
    fn new(insns: &'a [Insn], arch: Arch, switch_at: &HashSet<usize>) -> Self {
        Self::with_tables(insns, arch, Format::Elf, switch_at, &HashMap::new())
    }
    /// The CFG with each switch in `tables` (switch index -> the instruction
    /// indices its jump table names) jumping to exactly those targets. A
    /// switch without one may jump to any block: it is a predecessor of all.
    fn with_tables(
        insns: &'a [Insn],
        arch: Arch,
        fmt: Format,
        switch_at: &HashSet<usize>,
        tables: &HashMap<usize, Vec<usize>>,
    ) -> Self {
        let addr_ix: HashMap<_, _> = insns
            .iter()
            .enumerate()
            .map(|(i, ins)| (ins.addr, i))
            .collect();
        let mut leaders = BTreeSet::from([0]);
        leaders.extend(tables.values().flatten().copied());
        let flows: Vec<_> = insns.iter().map(|ins| flow(ins, arch)).collect();
        for (k, (kind, tgt)) in flows.iter().enumerate() {
            if *kind == Flow::None {
                continue;
            }
            if k + 1 < insns.len() {
                leaders.insert(k + 1);
            }
            if let Some(t) = tgt.and_then(|t| addr_ix.get(&t)) {
                leaders.insert(*t);
            }
        }
        let starts: Vec<_> = leaders.into_iter().collect();
        let mut block_of = vec![0; insns.len()];
        for (b, st) in starts.iter().enumerate() {
            block_of[*st..starts.get(b + 1).copied().unwrap_or(insns.len())].fill(b);
        }
        let mut pred = vec![BTreeSet::new(); starts.len()];
        let mut sw = BTreeSet::new();
        for b in 0..starts.len() {
            let last = starts.get(b + 1).copied().unwrap_or(insns.len()) - 1;
            if switch_at.contains(&last) {
                match tables.get(&last) {
                    Some(targets) => {
                        for &t in targets {
                            pred[block_of[t]].insert(b);
                        }
                    }
                    None => {
                        sw.insert(b);
                    }
                }
                continue;
            }
            let (kind, tgt) = flows[last];
            if [Flow::None, Flow::Call, Flow::Cond].contains(&kind) && b + 1 < starts.len() {
                pred[b + 1].insert(b);
            }
            if [Flow::Cond, Flow::Jump].contains(&kind)
                && let Some(t) = tgt.and_then(|t| addr_ix.get(&t))
            {
                pred[block_of[*t]].insert(b);
            }
        }
        for p in &mut pred {
            p.extend(&sw);
        }
        Self {
            insns,
            fmt,
            starts,
            block_of,
            pred,
            active: Default::default(),
        }
    }
    fn end(&self, b: usize) -> usize {
        self.starts.get(b + 1).copied().unwrap_or(self.insns.len())
    }
    fn padding(&self, b: usize) -> bool {
        self.insns[self.starts[b]..self.end(b)].iter().all(|w| {
            starts(&w.mn, &["nop", "data16", "xchg"])
                && (!w.mn.starts_with("xchg") || w.ops == "%ax, %ax")
        })
    }
    fn call_keeps(&self, ins: &Insn, reg: &str, arch: Arch) -> bool {
        self.fmt == Format::Coff
            && WIN64_CALLEE_SAVED.contains(&reg)
            && flow(ins, arch).0 == Flow::Call
    }
    /// The one GOT/TLVP symbol `reg` holds before instruction `i` on every
    /// path, or `None`.
    fn pinned(&self, i: usize, reg: &str, arch: Arch, depth: usize, tlvp: bool) -> Option<String> {
        self.pin(i, reg, arch, depth, tlvp).ok().flatten()
    }
    /// [`Cfg::pinned`] as a [`Pin`]. A query already on the recursion stack
    /// (a register copied back to itself around a loop: `rbx -> rbp -> rbx`)
    /// answers `Ok(None)`: the cycle carries only values that entered it
    /// along the other paths, which the outer query walks itself.
    fn pin(&self, i: usize, reg: &str, arch: Arch, depth: usize, tlvp: bool) -> Pin {
        let key = (i, format!("{reg}{}", if tlvp { "@tlvp" } else { "" }));
        if !self.active.borrow_mut().insert(key.clone()) {
            return Ok(None);
        }
        let result = self.pin_paths(i, reg, arch, depth, tlvp);
        self.active.borrow_mut().remove(&key);
        result
    }
    fn pin_paths(&self, i: usize, reg: &str, arch: Arch, depth: usize, tlvp: bool) -> Pin {
        let mut sym = None;
        let mut cycle = false;
        let mut seen = HashSet::new();
        let mut work = vec![(self.block_of[i], i)];
        while let Some((b, upto)) = work.pop() {
            let mut found = false;
            for k in (self.starts[b]..upto).rev() {
                let ins = &self.insns[k];
                if !writes(ins, reg, arch) || self.call_keeps(ins, reg, arch) {
                    continue;
                }
                let mut g: Pin = if flow(ins, arch).0 == Flow::Call {
                    Err(())
                } else {
                    got_symbol(ins, tlvp).map(Some).ok_or(())
                };
                if g.is_err() && depth < 6 && !tlvp {
                    let src = if arch == Arch::X86 && ins.mn == "movq" {
                        rx!(r"^%(r\w+), %(r\w+)$")
                            .captures(&ins.ops)
                            .map(|c| x86_family(&c[1]))
                    } else if arch == Arch::Arm64 && ins.mn == "mov" {
                        rx!(r"^x(\d+), x(\d+)$")
                            .captures(&ins.ops)
                            .map(|c| format!("x{}", &c[2]))
                    } else {
                        None
                    };
                    if let Some(src) = src.filter(|s| s != reg) {
                        g = self.pin(k, &src, arch, depth + 1, false);
                    } else {
                        let slot = if arch == Arch::X86 && ins.mn == "movq" {
                            rx!(r"^(-?0x[0-9a-f]+\(%rbp\)), %r\w+$")
                                .captures(&ins.ops)
                                .map(|c| c[1].to_owned())
                        } else if arch == Arch::Arm64 && ins.mn == "ldr" {
                            rx!(r"^x\d+, (\[(sp|x29), #-?0x[0-9a-f]+\])$")
                                .captures(&ins.ops)
                                .map(|c| c[1].to_owned())
                        } else {
                            None
                        };
                        if let Some(slot) = slot {
                            g = self.slot_pinned(k, &slot, arch, depth);
                        }
                    }
                }
                cycle |= join_pin(&mut sym, g)?;
                found = true;
                break;
            }
            if found {
                continue;
            }
            if b == 0 {
                if ARG_REGS.contains(&reg) {
                    return Err(());
                }
                continue;
            }
            if self.pred[b].is_empty() {
                if self.padding(b) {
                    continue;
                }
                return Err(());
            }
            for &p in &self.pred[b] {
                if seen.insert(p) {
                    work.push((p, self.end(p)));
                }
            }
        }
        settle(sym, cycle)
    }
    fn slot_pinned(&self, i: usize, slot: &str, arch: Arch, depth: usize) -> Pin {
        let mut sym = None;
        let mut cycle = false;
        let mut seen = HashSet::new();
        let mut work = vec![(self.block_of[i], i)];
        while let Some((b, upto)) = work.pop() {
            let mut found = false;
            for k in (self.starts[b]..upto).rev() {
                let ins = &self.insns[k];
                if !ins.ops.contains(slot) {
                    continue;
                }
                let src = if arch == Arch::X86 {
                    if ins.ops.rsplit(',').next().unwrap().trim() != slot {
                        continue;
                    }
                    if ins.mn == "movq" {
                        rx!(r"^%(r\w+), ")
                            .captures(&ins.ops)
                            .map(|c| x86_family(&c[1]))
                    } else {
                        None
                    }
                } else if ins.mn == "str" {
                    if !ins.ops.ends_with(slot) {
                        None
                    } else {
                        rx!(r"^x(\d+), ")
                            .captures(&ins.ops)
                            .map(|c| format!("x{}", &c[1]))
                    }
                } else if ins.mn.starts_with("st") {
                    None
                } else {
                    continue;
                };
                let g = match src {
                    Some(src) => self.pin(k, &src, arch, depth + 1, false),
                    None => Err(()),
                };
                cycle |= join_pin(&mut sym, g)?;
                found = true;
                break;
            }
            if found || b == 0 {
                continue;
            }
            if self.pred[b].is_empty() {
                if self.padding(b) {
                    continue;
                }
                return Err(());
            }
            for &p in &self.pred[b] {
                if seen.insert(p) {
                    work.push((p, self.end(p)));
                }
            }
        }
        settle(sym, cycle)
    }
}
/// A walk's answer: no symbol and no copy cycle means no path defined the
/// value at all, which pins nothing.
fn settle(sym: Option<String>, cycle: bool) -> Pin {
    if sym.is_none() && !cycle {
        Err(())
    } else {
        Ok(sym)
    }
}
fn idiom(insns: &[Insn], i: usize, arch: Arch, fmt: Format) -> Option<&'static str> {
    let ins = &insns[i];
    let window = &insns[i.saturating_sub(16)..i];
    let near = &window[window.len().saturating_sub(4)..];
    let os = || {
        insns
            .iter()
            .any(|w| w.relocs.iter().any(|(_, t)| t.contains("OS_FUNCTIONS")))
    };
    if arch == Arch::X86 {
        if let Some(c) = rx!(r"^\*0x17\(%(\w+)\)$").captures(&ins.ops) {
            let mut untag = near.iter().any(|w| {
                (w.mn.starts_with("lea") && w.ops.starts_with("-0x1(%"))
                    || (w.mn.starts_with("dec") && w.ops == "%rdi")
            });
            let tag = window
                .iter()
                .any(|w| w.mn.starts_with("and") && w.ops.starts_with("$0x3,"));
            if !untag && fmt == Format::Coff && window.len() >= 2 {
                let mov = &window[window.len() - 2];
                let dec = &window[window.len() - 1];
                untag = mov.mn.starts_with("mov")
                    && mov.ops == format!("%{}, %rcx", &c[1])
                    && dec.mn.starts_with("dec")
                    && dec.ops == "%rcx";
            }
            if untag && tag {
                return Some("io_error_drop");
            }
        }
        if rx!(r"^\*0x[0-9a-f]+\(%\w+\)$").is_match(&ins.ops) && os() {
            return Some("io_os_functions");
        }
    } else {
        let reg = ins.ops.split(',').next().unwrap().trim();
        for w in near {
            if !["ldur", "ldr"].contains(&w.mn.as_str()) {
                continue;
            }
            if let Some(c) = rx!(r"^(x\d+), \[(x\d+), #0x17\]$").captures(&w.ops)
                && &c[1] == reg
                && near
                    .iter()
                    .any(|v| v.mn == "sub" && v.ops.ends_with(&format!(", {}, #0x1", &c[2])))
            {
                return Some("io_error_drop");
            }
        }
        if ins.mn.starts_with("bl")
            && near.iter().any(|w| {
                w.mn == "ldr"
                    && rx!(r"^(x\d+), \[(x\d+), #0x[0-9a-f]+\]$")
                        .captures(&w.ops)
                        .is_some_and(|c| &c[1] == reg && &c[2] == reg)
            })
            && os()
        {
            return Some("io_os_functions");
        }
    }
    None
}
/// The targets of each x86 switch whose jump table is known: the PIC form
/// `leaq T(%rip), %b; movslq (%b,%i,4), %r; addq %b, %r; jmpq *%r`, where
/// the `leaq` carries [`Insn::jump_table`] and nothing writes `%b` between it
/// and the `movslq`. Every target must be an instruction of this function;
/// otherwise the switch is left out (it may then jump anywhere).
fn switch_tables(insns: &[Insn], switch_at: &HashSet<usize>) -> HashMap<usize, Vec<usize>> {
    let addr_ix: HashMap<_, _> = insns
        .iter()
        .enumerate()
        .map(|(i, ins)| (ins.addr, i))
        .collect();
    let entered: HashSet<u64> = insns
        .iter()
        .filter_map(|w| flow(w, Arch::X86).1)
        .chain(
            insns
                .iter()
                .filter_map(|w| w.jump_table.as_ref())
                .flatten()
                .copied(),
        )
        .collect();
    let mut out = HashMap::new();
    for &i in switch_at {
        let lo = i.saturating_sub(8);
        let Some((m, base)) = (lo..i).rev().find_map(|k| {
            (insns[k].mn == "movslq")
                .then(|| rx!(r"^\(%(r\w+),%r\w+,4\), %r\w+$").captures(&insns[k].ops))
                .flatten()
                .map(|c| (k, x86_family(&c[1])))
        }) else {
            continue;
        };
        let target = x86_family(insns[i].ops.trim_start_matches('*'));
        let adds_base = (m + 1..i).any(|k| {
            insns[k].mn.starts_with("add")
                && rx!(r"^%(r\w+), %(r\w+)$")
                    .captures(&insns[k].ops)
                    .is_some_and(|c| x86_family(&c[1]) == base && x86_family(&c[2]) == target)
        });
        if !adds_base || (m + 1..i).any(|k| writes(&insns[k], &base, Arch::X86)) {
            continue;
        }
        let Some(lea) = (lo..m).rev().find(|&k| writes(&insns[k], &base, Arch::X86)) else {
            continue;
        };
        let ins = &insns[lea];
        if !ins.mn.starts_with("lea") || !ins.ops.contains("(%rip)") {
            continue;
        }
        // One straight-line run from the `leaq` to the jump: nothing enters
        // it and nothing leaves it in between.
        let straight = (lea + 1..=i).all(|k| {
            !entered.contains(&insns[k].addr)
                && (k == i || flow(&insns[k], Arch::X86).0 == Flow::None)
        });
        if !straight {
            continue;
        }
        let Some(table) = &ins.jump_table else {
            continue;
        };
        let targets: Option<Vec<usize>> = table.iter().map(|a| addr_ix.get(a).copied()).collect();
        if let Some(targets) = targets.filter(|t| !t.is_empty()) {
            out.insert(i, targets);
        }
    }
    out
}
fn tlv_thunk(cfg: &Cfg<'_>, i: usize, reg: &str) -> bool {
    for k in (i.saturating_sub(7)..i).rev() {
        let w = &cfg.insns[k];
        if !writes(w, reg, Arch::Arm64) {
            continue;
        }
        if w.mn != "ldr" || cfg.block_of[k] != cfg.block_of[i] {
            return false;
        }
        if let Some(c) = rx!(r"^(x\d+), \[(x\d+)\]$").captures(&w.ops) {
            return &c[1] == reg && cfg.pinned(k, &c[2], Arch::Arm64, 0, true).is_some();
        }
        return false;
    }
    false
}
pub(crate) fn analyze_node(node: &mut Node, insns: &[Insn], arch: Arch) {
    if insns.is_empty() {
        return;
    }
    let switch_at: HashSet<_> = insns
        .iter()
        .enumerate()
        .filter(|(i, ins)| {
            ((arch == Arch::X86
                && ins.mn.starts_with("jmp")
                && ins.ops.starts_with('*')
                && !ins.ops.contains("(%rip)"))
                || (arch == Arch::Arm64 && ins.mn == "br"))
                && switch(insns, *i, arch)
        })
        .map(|(i, _)| i)
        .collect();
    node.switches = switch_at.len();
    let mut cfg = None;
    for (i, ins) in insns.iter().enumerate() {
        let mn = ins.mn.as_str();
        if arch == Arch::X86 {
            let call = mn.starts_with("call");
            if !call && !mn.starts_with('j') {
                for (_, t) in &ins.relocs {
                    node.refs.insert(node.fmt.norm(t));
                }
                continue;
            }
            if !ins.ops.starts_with('*') {
                for (_, t) in &ins.relocs {
                    node.calls.insert(node.fmt.norm(t));
                }
                continue;
            }
            let g = if ins.ops.contains("(%rip)") {
                got_symbol(ins, false)
            } else {
                rx!(r"^\*%(\w+)$").captures(&ins.ops).and_then(|c| {
                    cfg.get_or_insert_with(|| {
                        Cfg::with_tables(
                            insns,
                            arch,
                            node.fmt,
                            &switch_at,
                            &switch_tables(insns, &switch_at),
                        )
                    })
                    .pinned(i, &x86_family(&c[1]), arch, 0, false)
                })
            };
            if let Some(g) = g {
                node.calls.insert(node.fmt.norm(&g));
                continue;
            }
            if switch_at.contains(&i) {
                continue;
            }
            if let Some(id) = idiom(insns, i, arch, node.fmt) {
                node.idioms.insert(id.into());
                continue;
            }
            if call {
                node.indirect_calls += 1;
            } else {
                node.indirect_jmps += 1;
            }
        } else {
            if ["b", "bl"].contains(&mn) || starts(mn, &["b.", "cbz", "cbnz", "tbz", "tbnz"]) {
                for (kind, t) in &ins.relocs {
                    if kind == "BRANCH26_X0_THUNK"
                        && cfg
                            .get_or_insert_with(|| {
                                Cfg::with_tables(
                                    insns,
                                    arch,
                                    node.fmt,
                                    &switch_at,
                                    &switch_tables(insns, &switch_at),
                                )
                            })
                            .pinned(i, "x0", arch, 0, true)
                            .is_some()
                    {
                        node.calls.insert("__tlv_get_addr".into());
                    } else {
                        node.calls.insert(node.fmt.norm(t));
                    }
                }
                continue;
            }
            if !["blr", "br"].contains(&mn) && !starts(mn, &["blra", "bra"]) {
                for (_, t) in &ins.relocs {
                    node.refs.insert(node.fmt.norm(t));
                }
                continue;
            }
            let reg = a64_family(ins.ops.split(',').next().unwrap().trim())
                .unwrap_or_else(|| ins.ops.clone());
            let cfg = cfg.get_or_insert_with(|| {
                Cfg::with_tables(
                    insns,
                    arch,
                    node.fmt,
                    &switch_at,
                    &switch_tables(insns, &switch_at),
                )
            });
            if let Some(g) = cfg.pinned(i, &reg, arch, 0, false) {
                node.calls.insert(node.fmt.norm(&g));
                continue;
            }
            // A Mach-O thread-local access calls its descriptor's thunk. The
            // machine outliner can split that access off into an
            // `OUTLINED_FUNCTION_*` that tail-jumps (`br`) to the thunk,
            // which then returns to the outlined function's caller: the same
            // edge as the `blr` form.
            if (mn.starts_with("bl") || mn == "br") && tlv_thunk(cfg, i, &reg) {
                node.calls.insert("__tlv_get_addr".into());
                continue;
            }
            if switch_at.contains(&i) {
                continue;
            }
            if let Some(id) = idiom(insns, i, arch, node.fmt) {
                node.idioms.insert(id.into());
                continue;
            }
            if mn.starts_with("bl") {
                node.indirect_calls += 1;
            } else {
                node.indirect_jmps += 1;
            }
        }
        node.sites
            .push(format!("+{:#x} {} {}", ins.addr, ins.mn, ins.ops));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn ins(addr: u64, mn: &str, ops: &str) -> Insn {
        Insn {
            addr,
            mn: mn.into(),
            ops: ops.into(),
            relocs: Vec::new(),
            jump_table: None,
        }
    }
    #[test]
    fn got_call_clobbers_return_register() {
        let mut call = ins(0, "callq", "*0x0(%rip)");
        call.relocs
            .push(("R_X86_64_GOTPCREL".into(), "dlsym".into()));
        let later = ins(1, "callq", "*%rax");
        let body = [call, later.clone()];
        assert_eq!(
            Cfg::new(&body, Arch::X86, &HashSet::new()).pinned(1, "rax", Arch::X86, 0, false),
            None
        );
        let mut load = ins(0, "movq", "0x0(%rip), %rax");
        load.relocs
            .push(("R_X86_64_GOTPCREL".into(), "plugin_deactivate".into()));
        let body = [load, later];
        assert_eq!(
            Cfg::new(&body, Arch::X86, &HashSet::new())
                .pinned(1, "rax", Arch::X86, 0, false)
                .as_deref(),
            Some("plugin_deactivate")
        );
    }
    fn drop_site(fmt: Format, mov: &str, dec: &str, call: &str, tag: bool) -> Node {
        let mut body = vec![
            ("testq", "%rax, %rax"),
            ("je", "0x68"),
            ("movl", "%eax, %ecx"),
        ];
        if tag {
            body.push(("andl", "$0x3, %ecx"));
        }
        body.extend([
            ("leal", "-0x2(%rcx), %edx"),
            ("cmpl", "$0x2, %edx"),
            ("jb", "0x68"),
            ("testq", "%rcx, %rcx"),
            ("je", "0x68"),
        ]);
        body.push(mov.split_once(' ').unwrap());
        body.push(dec.split_once(' ').unwrap());
        body.extend([("callq", call), ("retq", "")]);
        let body: Vec<_> = body
            .into_iter()
            .enumerate()
            .map(|(k, (mn, ops))| ins(0x48 + 4 * k as u64, mn, ops))
            .collect();
        let mut n = Node::new("fixture.o".into(), ".text".into(), 0, fmt);
        analyze_node(&mut n, &body, Arch::X86);
        n
    }
    #[test]
    fn win64_io_drop_idiom_and_all_near_misses() {
        let n = drop_site(
            Format::Coff,
            "movq %rax, %rcx",
            "decq %rcx",
            "*0x17(%rax)",
            true,
        );
        assert_eq!(n.idioms, BTreeSet::from(["io_error_drop".into()]));
        assert_eq!(n.indirect_calls, 0);
        for n in [
            drop_site(
                Format::Elf,
                "movq %rax, %rcx",
                "decq %rcx",
                "*0x17(%rax)",
                true,
            ),
            drop_site(
                Format::Coff,
                "movq %rax, %rcx",
                "decq %rcx",
                "*0x17(%rax)",
                false,
            ),
            drop_site(
                Format::Coff,
                "movq %rbx, %rcx",
                "decq %rcx",
                "*0x17(%rax)",
                true,
            ),
            drop_site(
                Format::Coff,
                "movq %rax, %rdx",
                "decq %rdx",
                "*0x17(%rax)",
                true,
            ),
            drop_site(
                Format::Coff,
                "movq %rax, %rcx",
                "decq %rcx",
                "*0x1f(%rax)",
                true,
            ),
        ] {
            assert!(n.idioms.is_empty());
            assert_eq!(n.indirect_calls, 1);
        }
    }
    #[test]
    fn got_pinning_requires_every_cfg_predecessor() {
        for same in [true, false] {
            let mut first = ins(0, "movq", "0x0(%rip), %rax");
            first.relocs.push(("GOTPCREL".into(), "first".into()));
            let mut second = ins(2, "movq", "0x0(%rip), %rax");
            second.relocs.push((
                "GOTPCREL".into(),
                if same { "first" } else { "second" }.into(),
            ));
            let body = [first, ins(1, "je", "0x3"), second, ins(3, "callq", "*%rax")];
            let result =
                Cfg::new(&body, Arch::X86, &HashSet::new()).pinned(3, "rax", Arch::X86, 0, false);
            assert_eq!(result.as_deref(), same.then_some("first"));
        }
    }
    #[test]
    fn got_spill_reload_keeps_all_store_premises() {
        for overwrite in [false, true] {
            let mut load = ins(0, "movq", "0x0(%rip), %rax");
            load.relocs.push(("GOTPCREL".into(), "native_leaf".into()));
            let mut body = vec![
                load,
                ins(1, "movq", "%rax, -0x48(%rbp)"),
                ins(2, "callq", "0x0"),
            ];
            if overwrite {
                body.push(ins(3, "movq", "$0x0, -0x48(%rbp)"));
            }
            body.push(ins(4, "movq", "-0x48(%rbp), %r15"));
            body.push(ins(5, "callq", "*%r15"));
            let i = body.len() - 1;
            let result =
                Cfg::new(&body, Arch::X86, &HashSet::new()).pinned(i, "r15", Arch::X86, 0, false);
            assert_eq!(result.as_deref(), (!overwrite).then_some("native_leaf"));
        }
    }
    #[test]
    fn macho_tlv_descriptor_proof_rejects_clobber() {
        for clobber in [false, true] {
            let mut load = ins(0, "ldr", "x8, [x8]");
            load.relocs
                .push(("TLVP_LOAD_PAGEOFF12".into(), "_some_tls".into()));
            let mut body = vec![load];
            if clobber {
                body.push(ins(4, "mov", "x8, x0"));
            }
            body.push(ins(8, "ldr", "x9, [x8]"));
            body.push(ins(12, "blr", "x9"));
            let mut n = Node::new("fixture.o".into(), "__TEXT,__text".into(), 0, Format::MachO);
            analyze_node(&mut n, &body, Arch::Arm64);
            assert_eq!(n.indirect_calls, usize::from(clobber));
            assert_eq!(n.calls.contains("__tlv_get_addr"), !clobber);
        }
    }
    /// The outlined form (`OUTLINED_FUNCTION_*` on macOS, #12743's last
    /// witness): the descriptor load, then a tail jump to its thunk.
    #[test]
    fn macho_tlv_thunk_tail_jump_is_the_tlv_call() {
        for clobber in [false, true] {
            let mut load = ins(0, "ldr", "x0, [x0]");
            load.relocs
                .push(("TLVP_LOAD_PAGEOFF12".into(), "_some_tls".into()));
            let mut body = vec![load];
            if clobber {
                body.push(ins(4, "mov", "x0, x1"));
            }
            body.push(ins(8, "ldr", "x8, [x0]"));
            body.push(ins(12, "br", "x8"));
            let mut n = Node::new("fixture.o".into(), "__TEXT,__text".into(), 0, Format::MachO);
            analyze_node(&mut n, &body, Arch::Arm64);
            assert_eq!(n.indirect_jmps, usize::from(clobber));
            assert_eq!(n.calls.contains("__tlv_get_addr"), !clobber);
        }
    }
    /// A jump table of 32-bit distances. Twins: an entry that is a pointer
    /// from memory, and a target loaded after the sum; both stay unknown.
    #[test]
    fn arm64_table_of_words_is_a_switch() {
        for sabotage in [None, Some("entry"), Some("target")] {
            let mut body = vec![
                ("adrp", "x11, 0x0"),
                ("add", "x11, x11, #0x0"),
                ("adr", "x12, 0x8"),
                match sabotage {
                    Some("entry") => ("ldr", "x13, [x11, x10, lsl #3]"),
                    _ => ("ldrsw", "x13, [x11, x10, lsl #2]"),
                },
                ("add", "x12, x12, x13"),
            ];
            if sabotage == Some("target") {
                body.push(("ldr", "x12, [x0]"));
            }
            body.push(("br", "x12"));
            let mut n = Node::new("fixture.o".into(), "__TEXT,__text".into(), 0, Format::MachO);
            analyze_node(&mut n, &fixture(&body), Arch::Arm64);
            assert_eq!(n.switches, usize::from(sabotage.is_none()));
            assert_eq!(n.indirect_jmps, usize::from(sabotage.is_some()));
        }
    }
    #[test]
    fn outlined_dispatch_needs_a_live_descriptor_in_the_caller() {
        for clobber in [false, true] {
            let mut load = ins(0, "ldr", "x0, [x0]");
            load.relocs
                .push(("TLVP_LOAD_PAGEOFF12".into(), "_tls".into()));
            let mut body = vec![load];
            if clobber {
                body.push(ins(4, "mov", "x0, x1"));
            }
            let mut call = ins(8, "bl", "0x8");
            call.relocs
                .push(("BRANCH26_X0_THUNK".into(), "_dispatch".into()));
            body.push(call);
            let mut n = Node::new("fixture.o".into(), "__TEXT,__text".into(), 0, Format::MachO);
            analyze_node(&mut n, &body, Arch::Arm64);
            assert_eq!(n.calls.contains("__tlv_get_addr"), !clobber);
            assert_eq!(n.calls.contains("dispatch"), clobber);
        }
    }

    /// Addresses are the indices, so `jmp 0xN` targets instruction N.
    fn fixture(body: &[(&str, &str)]) -> Vec<Insn> {
        body.iter()
            .enumerate()
            .map(|(k, (mn, ops))| ins(k as u64, mn, ops))
            .collect()
    }
    /// A GOT pointer that a loop parks in another callee-saved register and
    /// copies back (`PagedColumn::drop`: `rbx -> rbp`, `rbx` reused for data,
    /// `rbp -> rbx`). The copy cycle brings no value, so both registers still
    /// hold the GOT symbol at every call. Twin: one copy source written from
    /// memory inside the loop -> unknown.
    #[test]
    fn register_copy_cycle_keeps_the_got_symbol() {
        for sabotage in [false, true] {
            let mut body = fixture(&[
                ("movq", "0x0(%rip), %rbx"),
                ("movq", "%rbx, %rbp"),
                ("movq", "(%rax), %rbx"),
                ("callq", "*%rbp"),
                if sabotage {
                    ("movq", "(%rcx), %rbp")
                } else {
                    ("nop", "")
                },
                ("movq", "%rbp, %rbx"),
                ("callq", "*%rbx"),
                ("jmp", "0x1"),
            ]);
            body[0]
                .relocs
                .push(("R_X86_64_GOTPCREL".into(), "mi_free".into()));
            let cfg = Cfg::new(&body, Arch::X86, &HashSet::new());
            let want = (!sabotage).then_some("mi_free");
            assert_eq!(
                cfg.pinned(3, "rbp", Arch::X86, 0, false).as_deref(),
                want,
                "{sabotage}"
            );
            assert_eq!(
                cfg.pinned(6, "rbx", Arch::X86, 0, false).as_deref(),
                want,
                "{sabotage}"
            );
            let mut n = Node::new("fixture.o".into(), ".text".into(), 0, Format::Elf);
            analyze_node(&mut n, &body, Arch::X86);
            assert_eq!(n.indirect_calls, if sabotage { 2 } else { 0 }, "{sabotage}");
        }
    }
    /// `ShapeTable::init_in`: `rbx` = memcpy@GOT, two `callq *%rbx` with a
    /// call between, in a function that also holds a jump-table switch whose
    /// block loads `rbx` from memory. With
    /// the table read, the switch jumps only to its targets and the second
    /// call keeps memcpy. Twins: the table names the second call's block (its
    /// `rbx` then comes from the switch path, unknown), or no table is known
    /// (the switch may jump anywhere): both unresolved.
    #[test]
    fn jump_table_targets_bound_the_switch_successors() {
        for table in [Some(vec![10]), Some(vec![2, 10]), None] {
            let mut body = fixture(&[
                ("movq", "0x0(%rip), %rbx"),
                ("callq", "*%rbx"),
                ("callq", "*%rbx"),
                ("retq", ""),
                ("movq", "(%rcx), %rbx"),
                ("leaq", "0x0(%rip), %rdi"),
                ("movslq", "(%rdi,%rsi,4), %rax"),
                ("addq", "%rdi, %rax"),
                ("jmpq", "*%rax"),
                ("retq", ""),
                ("movq", "%rdx, %rax"),
                ("retq", ""),
            ]);
            body[0]
                .relocs
                .push(("R_X86_64_GOTPCREL".into(), "memcpy".into()));
            body[5]
                .relocs
                .push(("other".into(), ".rodata.fixture".into()));
            body[5].jump_table = table.clone();
            let mut n = Node::new("fixture.o".into(), ".text".into(), 0, Format::Elf);
            analyze_node(&mut n, &body, Arch::X86);
            assert_eq!(n.switches, 1);
            assert!(n.calls.contains("memcpy"));
            let exact = table.as_deref() == Some(&[10][..]);
            assert_eq!(n.indirect_calls, usize::from(!exact), "{table:?}");
        }
    }
    /// `give_back::release_next`: an import held in `rsi` around a loop that
    /// calls it and tries to take a lock. Twins: the same code under the System V ABI, where the call
    /// may change `rsi`, and one where the loop writes `rsi` itself.
    #[test]
    fn a_windows_call_keeps_an_import_in_rsi() {
        for (fmt, last, known) in [
            (Format::Coff, ("nop", ""), true),
            (Format::Elf, ("nop", ""), false),
            (Format::Coff, ("movq", "(%rbx), %rsi"), false),
        ] {
            let mut body = fixture(&[
                ("movq", "(%rip), %rsi"),
                ("callq", "*%rsi"),
                ("cmpxchgb", "%dil, (%rip)"),
                last,
                ("jne", "0x1"),
                ("retq", ""),
            ]);
            body[0]
                .relocs
                .push(("other".into(), "__imp_SwitchToThread".into()));
            let mut n = Node::new("fixture.o".into(), ".text".into(), 0, fmt);
            analyze_node(&mut n, &body, Arch::X86);
            assert_eq!(
                n.calls.contains("SwitchToThread"),
                known,
                "{fmt:?} {last:?}"
            );
            assert_eq!(n.indirect_calls, usize::from(!known), "{fmt:?} {last:?}");
        }
    }
    /// A case of a `switch` that tail-calls a callback through the register of the
    /// dispatch. Only the first jump goes through the table, in both of its forms.
    #[test]
    fn a_callback_in_a_case_is_no_second_switch() {
        for (fmt, base, table, load) in [
            (
                Format::Coff,
                "__ImageBase",
                "$LN9",
                ("movl", "(%rdx,%rax,4), %eax"),
            ),
            (
                Format::Elf,
                ".rodata",
                "",
                ("movslq", "(%rdx,%rax,4), %rax"),
            ),
        ] {
            for callback in ["(%rcx), %rax", "0x8(%rcx), %rax"] {
                let mut body = fixture(&[
                    ("leaq", "(%rip), %rdx"),
                    load,
                    ("addq", "%rdx, %rax"),
                    ("jmpq", "*%rax"),
                    ("movq", callback),
                    ("jmpq", "*%rax"),
                ]);
                body[0].relocs.push(("other".into(), base.into()));
                if !table.is_empty() {
                    body[1].relocs.push(("other".into(), table.into()));
                }
                let mut n = Node::new("fixture.o".into(), ".text".into(), 0, fmt);
                analyze_node(&mut n, &body, Arch::X86);
                assert_eq!(n.switches, 1, "{fmt:?} {callback}");
                assert_eq!(n.indirect_jmps, 1, "{fmt:?} {callback}");
            }
        }
    }
    /// `ERR_getErrorString` of zstd as `cl` compiles it. Twins: a table that is
    /// no label of the function, and a base that is not the image.
    #[test]
    fn a_table_of_image_offsets_is_a_switch() {
        for (base, table, known) in [
            ("__ImageBase", "$LN43", true),
            ("__ImageBase", "callbacks", false),
            ("callbacks", "$LN43", false),
        ] {
            let mut body = fixture(&[
                ("leaq", "(%rip), %rdx"),
                ("movzbl", "(%rdx,%rax), %eax"),
                ("movl", "(%rdx,%rax,4), %ecx"),
                ("addq", "%rdx, %rcx"),
                ("jmpq", "*%rcx"),
            ]);
            body[0].relocs.push(("other".into(), base.into()));
            body[2].relocs.push(("other".into(), table.into()));
            let mut n = Node::new("fixture.o".into(), ".text".into(), 0, Format::Coff);
            analyze_node(&mut n, &body, Arch::X86);
            assert_eq!(n.switches, usize::from(known), "{base} {table}");
            assert_eq!(n.indirect_jmps, usize::from(!known), "{base} {table}");
        }
    }
}
