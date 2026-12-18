//! R-INLINE-FRAMES: the cold inline-chain table of the compact GC map.
//!
//! The in-process stamping pass (`inprocess/inline_frames.rs`) gives every
//! inlined call that can record frames a statepoint ID naming its chain, and
//! writes the chains as `#perry_inline_chain` lines after the assembly. Here
//! they become one cold entry per function with chains, in its own section
//! tied to the function like the map's (`emit_cold_chains`). The record
//! stream the collector decodes is not touched: no bit or byte in it, no
//! bytes for functions without chains. Only `.stack` rendering reads the
//! table (`perry-runtime/src/error_inline_frames.rs`).

use super::*;

/// The line prefix that carries one inline chain from the in-process emitter
/// to this rewrite: `#perry_inline_chain\t<chain>\t<f1>,<f2>,..` (LLVM names,
/// innermost first; chains numbered from 1 across the module). The rewrite
/// removes every such line.
pub(crate) const INLINE_CHAIN_LINE: &str = "#perry_inline_chain\t";

/// Version of the cold inline-chain entry (its third word's top byte).
const INLINE_CHAIN_VERSION: u32 = 2;
const MACHO_INLINE_SECTION: &str = "__PERRY_GCMAP,__perry_gcinl,regular,live_support";
const ELF_INLINE_SECTION: &str = ".perry_gcinl,\"ao\",@progbits";

/// The module's inline chains: chain `i` (1-based) is entry `i-1`.
pub(super) type InlineChains = Vec<Vec<String>>;

/// Split the chain lines off `asm`.
pub(super) fn take_inline_chains(asm: &str) -> Result<(String, InlineChains), String> {
    if !asm.contains(INLINE_CHAIN_LINE) {
        return Ok((asm.to_string(), Vec::new()));
    }
    let mut chains: InlineChains = Vec::new();
    let mut rest = String::with_capacity(asm.len());
    for line in asm.lines() {
        let Some(fields) = line.strip_prefix(INLINE_CHAIN_LINE) else {
            rest.push_str(line);
            rest.push('\n');
            continue;
        };
        let Some((index, names)) = fields.split_once('\t') else {
            return Err(format!("malformed inline chain line `{line}`"));
        };
        let index: usize = index
            .parse()
            .map_err(|_| format!("malformed inline chain index in `{line}`"))?;
        if index != chains.len() + 1 {
            return Err(format!("inline chain {index} is out of order"));
        }
        chains.push(names.split(',').map(str::to_string).collect());
    }
    Ok((rest, chains))
}

/// The LLVM name an assembly spelling stands for: quotes removed and, on
/// Mach-O, the global prefix.
pub(super) fn llvm_name_of(spelling: &str, format: ObjectFormat) -> String {
    let unquoted = spelling
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(spelling);
    match format {
        ObjectFormat::MachO => unquoted.strip_prefix('_').unwrap_or(unquoted).to_string(),
        _ => unquoted.to_string(),
    }
}

/// Every label defined at column 0 outside the stack-map block, by LLVM name:
/// (line index, spelling).
pub(super) fn definitions(
    lines: &[&str],
    block: &RawBlock,
    format: ObjectFormat,
) -> HashMap<String, (usize, String)> {
    let mut out = HashMap::new();
    for (index, line) in lines.iter().enumerate() {
        if (block.start_line..block.end_line).contains(&index)
            || line.starts_with(['\t', ' ', '.', '#'])
        {
            continue;
        }
        let split = if line.starts_with('"') {
            line[1..].find('"').map(|end| line.split_at(end + 2))
        } else {
            line.split_once(':')
                .map(|(name, _)| (name, &line[name.len()..]))
        };
        let Some((name, rest)) = split else {
            continue;
        };
        let Some(rest) = rest.strip_prefix(':') else {
            continue;
        };
        if !(rest.is_empty() || rest.starts_with([' ', '\t'])) || name.is_empty() {
            continue;
        }
        out.entry(llvm_name_of(name, format))
            .or_insert((index, name.to_string()));
    }
    out
}

/// How an undefined chain function is spelled (it is defined in another
/// codegen unit of the same program).
pub(super) fn external_spelling(name: &str, format: ObjectFormat) -> String {
    let prefixed = match format {
        ObjectFormat::MachO => format!("_{name}"),
        _ => name.to_string(),
    };
    if prefixed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'$'))
    {
        prefixed
    } else {
        format!("\"{prefixed}\"")
    }
}

/// Mach-O: the line that ends the function defined at line `definition`,
/// its `.cfi_endproc`. What follows that line and precedes the next symbol
/// is still the function's atom (`.subsections_via_symbols`) and is after
/// its last instruction and outside its unwind range. `None` when the
/// function has no such line before `limit` (a function with stack-map
/// records is walked by the unwinder, so it has unwind directives).
pub(super) fn macho_function_end(lines: &[&str], definition: usize, limit: usize) -> Option<usize> {
    let mut started = false;
    for (index, line) in lines.iter().enumerate().take(limit).skip(definition + 1) {
        match line.split_whitespace().next() {
            Some(".cfi_endproc") => return Some(index),
            // The next function's: this one had no end of its own.
            Some(".cfi_startproc") if started => return None,
            Some(".cfi_startproc") => started = true,
            _ => {}
        }
    }
    None
}

/// One function's inline chains, as `.stack` rendering reads them.
pub(super) struct ColdChains {
    /// `(record ordinal, chain)`, the chain 0-based into `chains`, by ordinal.
    pub(super) pairs: Vec<(u32, u32)>,
    /// Each chain's functions, innermost first, as assembly symbol
    /// expressions (`None`: not nameable here, rendered as no frame).
    pub(super) chains: Vec<Vec<Option<String>>>,
}

/// The cold entry of one function (R-INLINE-FRAMES), in its own section tied
/// to the function's like the map's (the link keeps it exactly when it keeps
/// the function). Never read by the collector: only `.stack` rendering looks
/// a return address up here. Words, all 32-bit:
///   fn - entry, records blob - entry, version << 24 | pairs, chains,
///   pairs as LEB128 bytes (record ordinal delta, chain index), zero
///   padding to 4,
///   chains x (length, length x (function - entry), 0 = unnamed).
pub(super) fn emit_cold_chains(
    out: &mut String,
    function: &FunctionMap,
    index: usize,
    format: ObjectFormat,
    entry: &str,
    rec_label: &str,
    cold: &ColdChains,
) {
    let (section, label) = match format {
        ObjectFormat::Elf => (
            format!(
                "{ELF_INLINE_SECTION},{},unique,{}",
                function.symbol,
                ELF_UNIQUE_BASE / 2 + index as u64
            ),
            format!(".Lperry_gcinl{index}"),
        ),
        ObjectFormat::MachO => (
            MACHO_INLINE_SECTION.to_string(),
            format!("lperry_gcinl{index}"),
        ),
        // Refused before emission (`compact_stack_map_asm`).
        ObjectFormat::Coff => return,
    };
    out.push_str(&format!("\t.section\t{section}\n"));
    out.push_str("\t.p2align\t2\n");
    out.push_str(&format!("{label}:\n"));
    out.push_str(&format!("\t.long\t{entry}-{label}\n"));
    out.push_str(&format!("\t.long\t{rec_label}-{label}\n"));
    out.push_str(&format!(
        "\t.long\t{}\n",
        cold.pairs.len() as u32 | INLINE_CHAIN_VERSION << 24
    ));
    out.push_str(&format!("\t.long\t{}\n", cold.chains.len()));
    let pairs = pair_bytes(&cold.pairs);
    for chunk in pairs.chunks(16) {
        let bytes: Vec<String> = chunk.iter().map(u8::to_string).collect();
        out.push_str(&format!("\t.byte\t{}\n", bytes.join(",")));
    }
    out.push_str("\t.p2align\t2, 0\n");
    for chain in &cold.chains {
        out.push_str(&format!("\t.long\t{}\n", chain.len()));
        for symbol in chain {
            match symbol {
                Some(symbol) => out.push_str(&format!("\t.long\t{symbol}-{label}\n")),
                None => out.push_str("\t.long\t0\n"),
            }
        }
    }
}

fn uleb(mut value: u32, out: &mut Vec<u8>) {
    loop {
        let byte = (value & 0x7f) as u8;
        value >>= 7;
        if value == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

/// The pairs as LEB128 (ordinal delta, chain): records come in ordinal order
/// and a function has few chains, so a pair is two bytes, not eight.
pub(super) fn pair_bytes(pairs: &[(u32, u32)]) -> Vec<u8> {
    let mut out = Vec::with_capacity(pairs.len() * 2);
    let mut last = 0u32;
    for &(ordinal, chain) in pairs {
        uleb(ordinal - last, &mut out);
        uleb(chain, &mut out);
        last = ordinal;
    }
    out
}

/// Bytes of the cold chain entries (the size report).
pub(super) fn cold_len(cold: &[Option<ColdChains>]) -> usize {
    cold.iter()
        .flatten()
        .map(|c| {
            16 + pair_bytes(&c.pairs).len().div_ceil(4) * 4
                + c.chains.iter().map(|k| 4 + k.len() * 4).sum::<usize>()
        })
        .sum()
}

/// Join each mapped function's records with the chains its emitter wrote.
/// A record naming a chain its function does not have is a hard error: the
/// frame it describes could not be rendered.
pub(super) fn cold_chains(
    functions: &[FunctionMap],
    chains: &InlineChains,
    format: ObjectFormat,
    symbol_of: &dyn Fn(&str) -> Option<String>,
) -> Result<Vec<Option<ColdChains>>, String> {
    let mut out = Vec::with_capacity(functions.len());
    let mut used = 0usize;
    for function in functions {
        if function.records.iter().all(|r| r.chain == 0) {
            out.push(None);
            continue;
        }
        let name = llvm_name_of(&function.symbol, format);
        let table = chains;
        used += 1;
        // Only the chains a record still names (the optimizer deletes calls).
        let mut local: HashMap<u32, u32> = HashMap::new();
        let mut kept: Vec<Vec<Option<String>>> = Vec::new();
        let mut pairs = Vec::new();
        for (ordinal, record) in function.records.iter().enumerate() {
            if record.chain == 0 {
                continue;
            }
            let names = table.get(record.chain as usize - 1).ok_or_else(|| {
                format!(
                    "`{name}` record {ordinal} names inline chain {} of {}",
                    record.chain,
                    table.len()
                )
            })?;
            let at = *local.entry(record.chain).or_insert_with(|| {
                kept.push(names.iter().map(|n| symbol_of(n)).collect());
                kept.len() as u32 - 1
            });
            pairs.push((ordinal as u32, at));
        }
        out.push(Some(ColdChains {
            pairs,
            chains: kept,
        }));
    }
    log::debug!(
        "perry-codegen: {used} functions name {} inline chains",
        chains.len()
    );
    Ok(out)
}
