//! Re-encode LLVM's stack-map section into Perry's compact GC map.
//!
//! # Why this exists
//!
//! `gc.statepoint` metadata is the statepoint backend's *only* losing axis
//! against the shadow stack. Measured on `test-drizzle-pg`: generated `__text`
//! is 248 KB **smaller** under statepoints, but `__llvm_stackmaps` adds 3.9 MB,
//! so the binary loses by 3.5 MB overall.
//!
//! Almost none of those bytes carry information an AOT collector can use.
//! Measured composition of that section:
//!
//! * **60% of all location slots are `Constant`** — exactly three per record,
//!   `gc.statepoint`'s calling-convention / flags / num-deopt preamble.
//! * every root is recorded as a **(base, derived) pair**, and Perry has no
//!   interior pointers, so half of the remainder is the same slot twice;
//! * each record carries a 16-byte header whose 8-byte **patchpoint ID** only
//!   matters to a JIT that patches call sites, plus inter-record padding.
//!
//! The runtime already threw all of that away at startup (see
//! `perry-runtime/src/gc/roots/stack_maps.rs`): it kept `{dwarf_reg, offset}`
//! per distinct root and nothing else. This module simply stops shipping what
//! was always discarded.
//!
//! # Where the remaining win comes from
//!
//! Dropping the dead weight alone is ~11x. Two further facts about real
//! programs take it to ~32x:
//!
//! * roots within a record cluster in the frame, so **sorting by frame offset
//!   and delta-encoding** them makes most roots a single byte;
//! * **77% of records have exactly the live set of the record before them** —
//!   consecutive safepoints in a function usually share their roots — so a
//!   repeat flag replaces the whole payload.
//!
//! On drizzle: 4,214,384 B -> 131,402 B, which turns the 3.5 MB file-size loss
//! into a ~271 KB win and lets the statepoint backend lead on size, speed and
//! RSS simultaneously.
//!
//! # Why the rewrite happens on assembly rather than the object
//!
//! `clang -S` prints the stack map as ordinary directives with the function
//! addresses as **symbol names in plain text** (`.quad _main`). Rewriting there
//! needs one text parser. Rewriting the object instead would need Mach-O *and*
//! ELF relocation parsing (the addresses are external relocations), plus
//! `llvm-objcopy` to drop the old section, plus a second link pass.
//!
//! It costs almost nothing: `-S` takes the same time as `-c` (the codegen is
//! the cost; printing text is free), and assembling the result is ~0.02s.

use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, anyhow};

/// Format version. Bump on any layout change — the runtime rejects others.
///
/// v9 (DCE layer 0): one directory entry and one records blob PER FUNCTION,
/// each in its own input section tied to the function's section (ELF
/// `SHF_LINK_ORDER`, Mach-O `live_support`, COFF associative COMDAT), so the
/// link keeps a function's map exactly when it keeps the function. Nothing is
/// retained by itself any more: v8's per-module directory, which named every
/// function of the module and was `SHF_GNU_RETAIN` / `.no_dead_strip`, rooted
/// every one of them under `--gc-sections`. The entry carries the version (no
/// module header exists to carry it), and names its records blob by a
/// self-relative offset and length; first-record indices and stream offsets
/// are gone because each blob holds only its own function.
///
/// v8: the directory (header + one 20-byte entry per function) and the
/// records (instruction-offset array + varint stream) were split into two
/// sections, so building the index faults in only the directories.
///
/// v6 (#11508): each function's address is a signed 32-bit link-time offset
/// (`.long fn-anchor`) — PC32/PREL32 on ELF, REL32 on COFF, a SUBTRACTOR pair
/// on Mach-O — so the linked section carries NO dynamic relocations and on
/// ELF and COFF can be read-only.
///
/// v5: a function's records can be decoded without decoding every function
/// before it (a collection reads the 74 records a `claude --help` run needs
/// instead of all 2,078,970). v9 keeps that by construction.
///
/// v4 (#7803): the record header word gained a has-derived bit and records
/// carry DERIVED (interior) pointer slots tied to their bases.
const GC_MAP_VERSION: u8 = 9;
/// v9 directory entry: function offset, stack size, record count with the
/// version in its top byte, records offset, records length.
const DIRECTORY_ENTRY_BYTES: usize = 20;
/// Mach-O keeps its own segment so the runtime's lookup is unchanged. ld64
/// maps a custom segment `rw-`, but since v6 there is nothing in it to fix up,
/// so dyld never writes its pages and they stay clean, file-backed memory.
/// `live_support`: ld64 keeps an entry (its own atom, see the labels in
/// [`emit_asm`]) exactly when an atom it references, the function, is live.
const MACHO_SECTION: &str = "__PERRY_GCMAP,__perry_gcmap,regular,live_support";
/// v9 records: a plain section; a live entry's offset keeps its blob.
const MACHO_RECORDS_SECTION: &str = "__PERRY_GCMAP,__perry_gcrec";
/// `a` without `w`: since v6 the section holds no absolute addresses, only
/// link-time-resolved differences, so it needs no dynamic relocations. `o`
/// (`SHF_LINK_ORDER`) ties each entry to its function's section: `--gc-sections`
/// keeps it exactly when it keeps the function (GNU ld >= 2.36, lld). The
/// collector finds the section by name at run time.
const ELF_SECTION: &str = ".perry_gcmap,\"ao\",@progbits";
/// v9 records, tied to the function the same way.
const ELF_RECORDS_SECTION: &str = ".perry_gcrec,\"ao\",@progbits";
/// COFF/PE. The name is SHORT on purpose: a PE image section header has an
/// 8-byte name field, and long names survive only in object files — the
/// linker cannot put `.perry_gcmap` in the image, so the runtime would never
/// find it by name. `$m` groups every object's entries into `.pgcmap`; each is
/// an associative COMDAT of its function's section, so `/OPT:REF` drops it
/// with the function (and ICF folds two functions only when their maps are
/// equal too). `dr` is initialised, read-only data.
const COFF_SECTION: &str = ".pgcmap$m,\"dr\"";
/// v9 records; never looked up by name, so the 8-byte limit is only hygiene.
const COFF_RECORDS_SECTION: &str = ".pgcrec$m,\"dr\"";
/// What the runtime looks for in a PE image. Must match `COFF_SECTION`'s name
/// and stay within eight bytes.
#[cfg(test)]
pub(crate) const COFF_SECTION_NAME: &str = ".pgcmap";
/// `unique` ids for the ELF entry and records sections, far above the ids
/// LLVM gives its own sections in the same object.
const ELF_UNIQUE_BASE: u64 = 1 << 30;

/// LLVM stack-map v3 location kinds. Only these two describe a frame slot;
/// `Constant`/`ConstIndex` carry the statepoint preamble and `Register` cannot
/// be recovered at collection time (which is what made plain stack maps
/// unsound — see the experiment write-up).
const LOCATION_DIRECT: u8 = 2;
const LOCATION_INDIRECT: u8 = 3;

/// Perry's statepoint ID, a client value LLVM copies into each stack-map
/// record: bits 48-63 are the tag below, bit 47 says the record reports a
/// native home range, bits 32-46 are the record's inline chain (an index into
/// its function's chain table plus one; 0 = none) and bits 0-31 are the home
/// range's length in GC words. An ID without the tag is LLVM's default and
/// carries neither.
pub(crate) const STATEPOINT_ID_TAG: u64 = 0x5045 << 48;
const STATEPOINT_ID_TAG_MASK: u64 = 0xffff << 48;
const STATEPOINT_ID_HOME_BIT: u64 = 1 << 47;
const STATEPOINT_ID_CHAIN_SHIFT: u32 = 32;
/// The largest inline-chain index the ID holds (15 bits). A function that
/// would need more is refused the inlining, never wrapped.
pub(crate) const MAX_INLINE_CHAINS: u32 = 0x7fff;
/// Tag and home bit; OR in the words and keep the chain bits.
pub(crate) const HOME_RANGE_ID: u64 = STATEPOINT_ID_TAG | STATEPOINT_ID_HOME_BIT;

/// The chain bits of `id` (an ID without the tag has none).
pub(crate) fn statepoint_id_chain_bits(id: u64) -> u64 {
    if id & STATEPOINT_ID_TAG_MASK == STATEPOINT_ID_TAG {
        id & (u64::from(MAX_INLINE_CHAINS) << STATEPOINT_ID_CHAIN_SHIFT)
    } else {
        0
    }
}

/// The ID of a call whose record names inline chain `chain` (1-based).
pub(crate) fn inline_chain_statepoint_id(chain: u32) -> u64 {
    debug_assert!(chain != 0 && chain <= MAX_INLINE_CHAINS);
    STATEPOINT_ID_TAG | (u64::from(chain) << STATEPOINT_ID_CHAIN_SHIFT)
}

/// Whether `id` reports a native home range.
fn statepoint_id_has_home(id: u64) -> bool {
    id & STATEPOINT_ID_TAG_MASK == STATEPOINT_ID_TAG && id & STATEPOINT_ID_HOME_BIT != 0
}

/// The 1-based inline chain of `id`, 0 when it has none.
fn statepoint_id_chain(id: u64) -> u32 {
    (statepoint_id_chain_bits(id) >> STATEPOINT_ID_CHAIN_SHIFT) as u32
}

// R-INLINE-FRAMES: the cold inline-chain table, its own file for the
// 2000-line cap. A child module, so `use super::*` reaches this one.
#[path = "gc_map_inline_chains.rs"]
mod inline_chains;
pub(crate) use inline_chains::INLINE_CHAIN_LINE;
use inline_chains::{
    ColdChains, InlineChains, cold_chains, cold_len, definitions, emit_cold_chains,
    external_spelling, llvm_name_of, macho_function_end, take_inline_chains,
};

/// One safepoint: where it is in its function, and which frame slots are live.
///
/// `instruction_offset` is the **assembly expression**, not a number: at `-O3`
/// LLVM emits it as a label difference (`Ltmp9-_main`) that only the assembler
/// can evaluate. That is why the emitted map stores offsets in a fixed-width
/// `u32` array rather than folding them into the varint stream.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Record {
    instruction_offset: String,
    /// One directly reported LLVM alloca range (register, offset, GC words).
    native_range: Option<(u16, i32, u32)>,
    /// `(dwarf_reg, frame_offset)`, deduplicated and sorted by frame offset.
    roots: Vec<(u16, i32)>,
    /// #7803: DERIVED (interior) pointer slots, each tied to the base root it
    /// was derived from — `(index into `roots`, dwarf_reg, frame_offset)`.
    ///
    /// The v3 format collapsed every statepoint (base, derived) pair to one
    /// slot on the stated premise that "Perry has no interior pointers". The
    /// premise is false: the RS4GC prelude (`mem2reg,sccp`) hoists for-of
    /// element GEPs into values that live across the poll, and LLVM records
    /// them as derived pointers. Collapsing the pair made the runtime walker
    /// treat `&elements[i]` as an object start — misread as a garbage header
    /// by the pin-latch, and never rewritten as `base' + delta` when the
    /// array moves, which dangles the cursor. Deduplicated and sorted by
    /// frame offset, like `roots`.
    derived: Vec<(u32, u16, i32)>,
    /// The record's inline chain (1-based into its function's chains; 0 =
    /// none). Not part of the record stream: it goes to the cold chain table
    /// only, so `same_roots` and the encoding ignore it.
    chain: u32,
}

/// One function's safepoints, keyed by the symbol the linker will relocate.
#[derive(Debug, Clone)]
struct FunctionMap {
    symbol: String,
    stack_size: u64,
    records: Vec<Record>,
}

/// How wide `.word` is for the target being assembled.
///
/// **`.word` is not a fixed size.** GNU `as` defines it as the target's natural
/// machine word: 2 bytes on x86 (where it dates to 16-bit) and 4 bytes on
/// AArch64, ARM, PowerPC, MIPS, SPARC and RISC-V. LLVM picks its own spelling
/// per target through `MCAsmInfo::Data32bitsDirective`, and the AArch64 **ELF**
/// backend picks `.word` — so an aarch64-linux stack map writes every 32-bit
/// field (`.word 2` for the function count, `.word .Ltmp0-fn` for each
/// instruction offset) with a directive that means something else on the host
/// this parser was written on.
///
/// Getting this wrong is not a parse error, it is a *wrong answer*: two bytes
/// of drift per field silently relocates every root that follows.
fn word_width_for(target: &str) -> usize {
    let arch = target.split('-').next().unwrap_or_default();
    // `x86_64h` (Haswell Mach-O) and the whole i?86 family included.
    if arch.starts_with("x86_64")
        || (arch.len() == 4 && arch.starts_with('i') && arch.ends_with("86"))
    {
        2
    } else {
        4
    }
}

/// Byte width contributed by each data directive LLVM emits in the block.
///
/// Every spelling any LLVM `MCAsmInfo` can choose for a fixed-width integer is
/// listed, not just the ones the host happens to emit — `Data32bitsDirective`
/// and friends are per-target strings, and a table written against one host is
/// exactly how a rewriter desynchronises on another.
fn directive_width(directive: &str, word_width: usize) -> Option<usize> {
    match directive {
        ".byte" | ".1byte" | ".dc.b" => Some(1),
        ".short" | ".2byte" | ".value" | ".hword" | ".dc.w" => Some(2),
        ".long" | ".4byte" | ".dc.l" => Some(4),
        ".quad" | ".8byte" | ".xword" | ".dc.a" => Some(8),
        ".word" => Some(word_width),
        _ => None,
    }
}

/// Directives that legitimately appear inside the stack-map block and
/// contribute **zero** bytes to it.
///
/// This exists because the alternative — skipping anything unrecognised — is
/// unsound in a way that cannot be noticed. The block is a byte stream decoded
/// by structural offset, so one ignored directive that *does* emit bytes shifts
/// everything after it; the decode then either fails somewhere unrelated or,
/// worse, succeeds against garbage. Anything not on this list and not in
/// `directive_width` is a refusal that names the directive.
/// Is this a GNU-as symbol assignment (`sym = expr`) rather than a directive?
///
/// Assemblers accept `.set sym, expr` and the bare `sym = expr` for the same
/// thing. Only the former starts with a `.`, so the directive dispatch sees the
/// SYMBOL as the mnemonic and refuses it. Both emit zero bytes.
///
/// Deliberately narrow: the name must be a single token that is not itself a
/// directive, and the `=` must not be part of a comparison inside a longer
/// expression. `.size sym, .-sym` and `.byte 1` are unaffected.
fn is_symbol_assignment(line: &str) -> bool {
    let Some((lhs, _rhs)) = line.split_once('=') else {
        return false;
    };
    // `==`, `>=`, `<=`, `!=` are expression operators, not an assignment.
    if lhs.ends_with(['=', '>', '<', '!']) {
        return false;
    }
    let name = lhs.trim();
    // ELF local labels start with `.L`, so "does not start with a dot" is the
    // wrong test -- it would reject `.Lperry_ic_8 = …`, which -O3 emits. Test
    // what actually matters instead: the LHS must not be a directive this
    // module already models. Anything else that is a single bare token before
    // an `=` is a symbol assignment.
    !name.is_empty()
        && !name.contains(char::is_whitespace)
        && directive_width(name, 8).is_none()
        && !is_zero_width_directive(name)
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '$' || c == '.')
}

/// Every spelling LLVM's asm printer gives a symbol attribute
/// (`MCAsmStreamer::emitSymbolAttribute`, one per `MCSymbolAttr`), for every
/// object format. A symbol attribute never emits bytes, and LLVM prints the
/// attributes of a symbol defined by assignment (an alias) wherever the
/// assignment lands, which can be inside the stack-map block: on Mach-O an
/// `internal alias` prints `.alt_entry sym` + `sym = expr` after the map, before
/// `.subsections_via_symbols`. The list is the whole attribute set, not the
/// subset seen so far, so a new alias or linkage in the IR cannot refuse a
/// module on one format only.
const SYMBOL_ATTRIBUTE_DIRECTIVES: &[&str] = &[
    // ELF / common
    ".globl",
    ".global",
    ".local",
    ".weak",
    ".hidden",
    ".protected",
    ".internal",
    ".type",
    ".memtag",
    // Mach-O
    ".private_extern",
    ".no_dead_strip",
    ".alt_entry",
    ".weak_definition",
    ".weak_reference",
    ".weak_def_can_be_hidden",
    ".lazy_reference",
    ".reference",
    ".symbol_resolver",
    ".indirect_symbol",
    ".cold",
    // COFF
    ".weak_anti_dep",
    // COFF symbol definitions (`MCAsmStreamer::beginCOFFSymbolDef` and friends):
    // `.def sym; .scl 2; .type 32; .endef` describes a function symbol and emits
    // no bytes. LLVM can print one for the next function inside the stack-map
    // block, ahead of that function's section switch. (`.type` is listed above.)
    ".def",
    ".scl",
    ".endef",
];

fn is_zero_width_directive(directive: &str) -> bool {
    SYMBOL_ATTRIBUTE_DIRECTIVES.contains(&directive)
        || matches!(
            directive,
            ".size"
                | ".set"
                | ".equ"
                | ".file"
                | ".ident"
                | ".loc"
                | ".addrsig"
                | ".addrsig_sym"
                | ".end"
        )
        || directive.starts_with(".cfi_")
}

/// The assembled bytes of the stack-map block, plus the byte offsets at which
/// a `.quad` referenced a symbol instead of a literal.
struct RawBlock {
    start_line: usize,
    end_line: usize,
    bytes: Vec<u8>,
    symbols: HashMap<usize, String>,
    /// Zero-width lines found inside the block that describe some OTHER
    /// symbol — they must be re-emitted, not dropped with the map bytes.
    ///
    /// The block is delimited by section switches, but LLVM prints a
    /// symbol's *attributes* before it switches to that symbol's section.
    /// The ELF personality slot is the case that bit: `AsmPrinter`
    /// finalization emits the stack map, then `.hidden` + `.weak` for
    /// `DW.ref.perry_eh_personality`, and only then `.section
    /// .data.DW.ref.perry_eh_personality,"awG",…,comdat`. Swallowing those
    /// two lines assembles the COMDAT slot as a LOCAL symbol; every
    /// multi-object link (`ld -r` of split codegen units, or the final
    /// exe/dylib link) keeps one group and silently drops the other objects'
    /// CIE personality relocations (`.eh_frame` is exempt from the
    /// discarded-section diagnostic), so the first caught throw through a
    /// frame from any other object calls a garbage personality pointer and
    /// dies in `_Unwind_RaiseException`.
    carried: Vec<String>,
}

fn find_block_start(lines: &[&str]) -> Option<usize> {
    lines.iter().position(|line| {
        let t = line.trim_start();
        t.starts_with(".section")
            && (t.contains("__LLVM_STACKMAPS") || t.contains(".llvm_stackmaps"))
    })
}

fn parse_block(lines: &[&str], word_width: usize) -> Result<RawBlock, String> {
    let start_line = find_block_start(lines).ok_or_else(|| "no stack-map section".to_string())?;

    let mut bytes: Vec<u8> = Vec::new();
    let mut symbols: HashMap<usize, String> = HashMap::new();
    let mut carried: Vec<String> = Vec::new();
    let mut end_line = lines.len();

    for (index, raw) in lines.iter().enumerate().skip(start_line + 1) {
        // LLVM's assembly memory buffer may expose its terminating NUL as the
        // final line. It is not an assembler directive and emits no bytes.
        let line = raw.trim().trim_matches('\0').trim();
        // The block runs to the next section or to the Mach-O epilogue.
        //
        // The shorthand section directives are terminators too. Missing one
        // does not fail loudly: the parser would keep accumulating whatever
        // followed as if it were map bytes, `decode_v3` would finish the real
        // records and then try to read the trailing data as another map, and
        // the module would be REFUSED for a reason nowhere near the cause.
        if line.starts_with(".section")
            || line.starts_with(".subsections_via_symbols")
            || matches!(
                line.split_whitespace().next().unwrap_or_default(),
                ".text" | ".data" | ".bss" | ".rodata" | ".const" | ".cstring" | ".literal8"
            )
        {
            end_line = index;
            break;
        }
        if line.is_empty() || line.starts_with('#') || line.starts_with("//") || line.ends_with(':')
        {
            continue;
        }
        // GNU-as symbol assignment: `sym = expr`, the bare form of `.set`.
        // It defines a symbol and emits ZERO bytes. `.set`/`.equ` are already on
        // the zero-width list; this spelling is not a directive at all, so the
        // dispatch below would report the SYMBOL as an unrecognised directive.
        //
        // It only shows up at -O3, which is why the arm CI caught it and the -O2
        // paths never did: the optimiser materialises absolute-symbol aliases
        // (`perry_null_guard_zero = …`, `perry_class_keys__… = …`) and the ELF
        // asm printer emits them in this form. Mach-O output does not, so this
        // is invisible on the macOS arms.
        if is_symbol_assignment(line) {
            carry_if_foreign(&mut carried, line);
            continue;
        }

        let mut parts = line.splitn(2, char::is_whitespace);
        let directive = parts.next().unwrap_or_default();
        let operand = parts.next().unwrap_or_default();
        let operand = operand
            .split('#')
            .next()
            .unwrap_or_default()
            .split("//")
            .next()
            .unwrap_or_default()
            .trim();

        // Alignment is real content: LLVM aligns every record, and skipping
        // the padding desynchronises every offset that follows it.
        if directive == ".p2align" || directive == ".align" || directive == ".balign" {
            let first = operand.split(',').next().unwrap_or_default().trim();
            let value: u32 = first.parse().map_err(|_| {
                format!(
                    "line {}: unparseable alignment operand in `{line}`",
                    index + 1
                )
            })?;
            let align = if directive == ".p2align" {
                1usize << value
            } else {
                value as usize
            };
            while align > 1 && !bytes.len().is_multiple_of(align) {
                bytes.push(0);
            }
            continue;
        }

        // `.zero`/`.space`/`.skip` are pure padding, but they are padding that
        // OCCUPIES BYTES — the one shape where "skip what we don't model" turns
        // a decode into silent garbage rather than an error.
        if directive == ".zero" || directive == ".space" || directive == ".skip" {
            let first = operand.split(',').next().unwrap_or_default().trim();
            let count: usize = first
                .parse()
                .map_err(|_| format!("line {}: unparseable fill count in `{line}`", index + 1))?;
            bytes.resize(bytes.len() + count, 0);
            continue;
        }

        if let Some(width) = directive_width(directive, word_width) {
            match parse_int(operand) {
                Some(value) => bytes.extend_from_slice(&value.to_le_bytes()[..width]),
                None => {
                    // A symbolic operand. Two kinds appear: the `.quad`
                    // function address, and — at `-O3` — the `.long`
                    // instruction offset as a label difference. Remember the
                    // expression and reserve the slot so every later
                    // structural offset stays correct.
                    symbols.insert(bytes.len(), operand.to_string());
                    bytes.extend_from_slice(&0u64.to_le_bytes()[..width]);
                }
            }
            continue;
        }

        if !is_zero_width_directive(directive) {
            return Err(format!(
                "line {}: unrecognised directive `{directive}` inside the stack-map block \
                 (`{line}`). Its byte width is unknown, and guessing it would shift every \
                 offset after it — decoding a root list from the wrong bytes rather than \
                 failing. Add it to `directive_width` (with its width) or to \
                 `is_zero_width_directive`.",
                index + 1
            ));
        }
        carry_if_foreign(&mut carried, line);
    }

    Ok(RawBlock {
        start_line,
        end_line,
        bytes,
        symbols,
        carried,
    })
}

/// A zero-width line inside the block emits no map bytes, so it can only be
/// describing a symbol. If that symbol is the map's own label it belongs to
/// the block being replaced (the replacement declares its own); anything
/// else — a symbol attribute LLVM printed ahead of its section switch, or an
/// absolute-symbol assignment — is unrelated to the map and must survive the
/// rewrite verbatim.
fn carry_if_foreign(carried: &mut Vec<String>, line: &str) {
    if !line.contains("__LLVM_StackMaps") {
        carried.push(line.to_string());
    }
}

fn parse_int(text: &str) -> Option<u64> {
    let text = text.trim();
    if let Some(hex) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        return u64::from_str_radix(hex, 16).ok();
    }
    if let Some(negative) = text.strip_prefix('-') {
        return negative
            .parse::<u64>()
            .ok()
            .map(|v| (v as i64).wrapping_neg() as u64);
    }
    text.parse::<u64>().ok()
}

fn read_u16(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn read_u32(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn read_u64(bytes: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(bytes.get(at..at + 8)?.try_into().ok()?))
}

fn align_up(value: usize, alignment: usize) -> usize {
    value.div_ceil(alignment) * alignment
}

/// Decode every concatenated v3 map in the block.
///
/// The section is a *sequence* of maps, one per object the linker saw — a
/// decoder that reads only the first header silently drops the rest, so this
/// walks until the bytes are consumed.
fn decode_v3(block: &RawBlock) -> Result<Vec<FunctionMap>, String> {
    let bytes = &block.bytes;
    let mut out: Vec<FunctionMap> = Vec::new();
    let mut pos = 0usize;
    let mut maps = 0usize;

    let truncated = |what: &str, at: usize| {
        format!(
            "{what} runs past the end of the {} byte block (offset {at})",
            bytes.len()
        )
    };

    while pos + 16 <= bytes.len() {
        if bytes[pos] != 3 {
            // Inter-map alignment padding.
            pos += 1;
            continue;
        }
        maps += 1;
        let function_count =
            read_u32(bytes, pos + 4).ok_or_else(|| truncated("map header", pos))? as usize;
        let constant_count =
            read_u32(bytes, pos + 8).ok_or_else(|| truncated("map header", pos))? as usize;
        let record_count =
            read_u32(bytes, pos + 12).ok_or_else(|| truncated("map header", pos))? as usize;
        pos += 16;

        let mut heads = Vec::with_capacity(function_count);
        let mut expected = 0usize;
        for index in 0..function_count {
            let symbol = block.symbols.get(&pos).cloned().ok_or_else(|| {
                format!(
                    "map {maps} function[{index}]: the 8-byte function address at block offset \
                     {pos} is a literal ({:#x}), not a symbol reference. The rewriter re-emits \
                     that address as `<symbol>-_perry_gc_map` and has no way to name a function it was \
                     given only as a number.",
                    read_u64(bytes, pos).unwrap_or(0)
                )
            })?;
            let stack_size =
                read_u64(bytes, pos + 8).ok_or_else(|| truncated("function record", pos))?;
            let records = read_u64(bytes, pos + 16)
                .ok_or_else(|| truncated("function record", pos))?
                as usize;
            expected = expected
                .checked_add(records)
                .ok_or_else(|| "record count overflow".to_string())?;
            heads.push((symbol, stack_size, records));
            pos += 24;
        }
        if expected != record_count {
            return Err(format!(
                "map {maps}: the per-function record counts sum to {expected} but the map header \
                 declares {record_count}. The byte stream and the assembly directives that \
                 produced it have desynchronised — usually a directive inside the block whose \
                 width the rewriter models incorrectly."
            ));
        }
        pos = pos
            .checked_add(
                constant_count
                    .checked_mul(8)
                    .ok_or_else(|| "constant pool overflow".to_string())?,
            )
            .ok_or_else(|| "constant pool overflow".to_string())?;

        for (symbol, stack_size, count) in heads {
            let mut records = Vec::with_capacity(count);
            for index in 0..count {
                let record_start = pos;
                let point_id =
                    read_u64(bytes, pos).ok_or_else(|| truncated("statepoint ID", pos))?;
                let instruction_offset = block
                    .symbols
                    .get(&(pos + 8))
                    .cloned()
                    .unwrap_or_else(|| read_u32(bytes, pos + 8).unwrap_or(0).to_string());
                let location_count = read_u16(bytes, pos + 14)
                    .ok_or_else(|| truncated(&format!("{symbol} record {index}"), pos))?
                    as usize;
                pos += 16;

                // Read every location first: the statepoint layout is
                // POSITIONAL — three constants (calling convention, flags,
                // deopt count), then that many deopt locations, then the GC
                // pointer locations in (base, derived) PAIRS — and pairing
                // cannot be recovered from a flat filter.
                let mut locations: Vec<(u8, u16, u16, i32)> = Vec::with_capacity(location_count);
                for location in 0..location_count {
                    let kind = *bytes.get(pos).ok_or_else(|| {
                        truncated(&format!("{symbol} record {index} location {location}"), pos)
                    })?;
                    let size = read_u16(bytes, pos + 2).ok_or_else(|| {
                        truncated(&format!("{symbol} record {index} location {location}"), pos)
                    })?;
                    let dwarf_reg = read_u16(bytes, pos + 4).ok_or_else(|| {
                        truncated(&format!("{symbol} record {index} location {location}"), pos)
                    })?;
                    let offset = read_u32(bytes, pos + 8).ok_or_else(|| {
                        truncated(&format!("{symbol} record {index} location {location}"), pos)
                    })? as i32;
                    locations.push((kind, size, dwarf_reg, offset));
                    pos += 12;
                }

                // LLVM emits explicitly supplied gc-live allocas AFTER
                // base/derived pairs. Our client ID gives the range length;
                // its Direct location supplies the actual native address.
                let chain = statepoint_id_chain(point_id);
                let native_range = if statepoint_id_has_home(point_id) {
                    let words = point_id as u32;
                    let (kind, size, reg, offset) = locations
                        .pop()
                        .ok_or_else(|| format!("{symbol}: native home range has no location"))?;
                    if kind != LOCATION_DIRECT || size != 8 || words == 0 {
                        return Err(format!("{symbol}: invalid native home range location"));
                    }
                    let extent = i32::try_from(u64::from(words - 1) * 8)
                        .map_err(|_| format!("{symbol}: native home range exceeds i32"))?;
                    offset
                        .checked_add(extent)
                        .ok_or_else(|| format!("{symbol}: native home range offset overflow"))?;
                    Some((reg, offset, words))
                } else {
                    None
                };

                let is_root_slot = |&(kind, size, _, _): &(u8, u16, u16, i32)| {
                    matches!(kind, LOCATION_DIRECT | LOCATION_INDIRECT) && size == 8
                };
                let mut roots: Vec<(u16, i32)> = Vec::new();
                // `(base_reg, base_off, derived_reg, derived_off)` until the
                // roots list is final and indices can be resolved.
                let mut derived_pairs: Vec<(u16, i32, u16, i32)> = Vec::new();
                // The deopt count is the third constant's small value. A
                // malformed preamble (fewer than 3 locations, or a non-constant
                // where the count belongs) falls back to the v3 flat filter, never a new failure mode.
                const LOCATION_CONSTANT: u8 = 4;
                let gc_pairs_start = match locations.get(2) {
                    Some(&(LOCATION_CONSTANT, _, _, deopt_count)) if deopt_count >= 0 => {
                        Some(3usize + deopt_count as usize)
                    }
                    _ => None,
                };
                match gc_pairs_start {
                    Some(start)
                        if start <= locations.len() && (locations.len() - start) % 2 == 0 =>
                    {
                        for pair in locations[start..].as_chunks::<2>().0 {
                            let (base, derived) = (&pair[0], &pair[1]);
                            if !is_root_slot(base) || !is_root_slot(derived) {
                                // A constant/register operand (e.g. a null
                                // base): keep whichever half IS a frame slot,
                                // as the flat filter always has.
                                for loc in pair.iter().filter(|l| is_root_slot(l)) {
                                    if !roots.contains(&(loc.2, loc.3)) {
                                        roots.push((loc.2, loc.3));
                                    }
                                }
                                continue;
                            }
                            let base_slot = (base.2, base.3);
                            let derived_slot = (derived.2, derived.3);
                            if !roots.contains(&base_slot) {
                                roots.push(base_slot);
                            }
                            if derived_slot != base_slot {
                                derived_pairs.push((
                                    base_slot.0,
                                    base_slot.1,
                                    derived_slot.0,
                                    derived_slot.1,
                                ));
                            }
                        }
                    }
                    _ => {
                        for loc in locations.iter().filter(|l| is_root_slot(l)) {
                            if !roots.contains(&(loc.2, loc.3)) {
                                roots.push((loc.2, loc.3));
                            }
                        }
                    }
                }

                pos = align_up(pos - record_start, 8) + record_start;
                let live_out_count = read_u16(bytes, pos + 2)
                    .ok_or_else(|| truncated(&format!("{symbol} record {index} live-outs"), pos))?
                    as usize;
                pos = pos
                    .checked_add(4)
                    .and_then(|p| p.checked_add(live_out_count.checked_mul(4)?))
                    .ok_or_else(|| truncated(&format!("{symbol} record {index} live-outs"), pos))?;
                pos = align_up(pos - record_start, 8) + record_start;
                if pos > bytes.len() {
                    return Err(truncated(&format!("{symbol} record {index}"), pos));
                }

                roots.sort_unstable_by_key(|(_, offset)| *offset);
                // Resolve derived pairs against the SORTED roots list, drop
                // duplicates, and drop any derived slot that is also a plain
                // root (a slot cannot be both an object start and an interior
                // pointer; preferring the root keeps v3's behavior for the
                // ambiguous shape rather than inventing a new one).
                let mut derived: Vec<(u32, u16, i32)> = Vec::new();
                for (base_reg, base_off, d_reg, d_off) in derived_pairs {
                    if roots.contains(&(d_reg, d_off)) {
                        continue;
                    }
                    let Some(base_index) =
                        roots.iter().position(|&slot| slot == (base_reg, base_off))
                    else {
                        continue;
                    };
                    // Slot-level dedup: one slot holds one value, so a second
                    // pairing for the same (reg, offset) — same base or not —
                    // must not produce a second rewrite of it.
                    if !derived.iter().any(|&(_, r, o)| r == d_reg && o == d_off) {
                        derived.push((base_index as u32, d_reg, d_off));
                    }
                }
                derived.sort_unstable_by_key(|&(_, _, offset)| offset);
                records.push(Record {
                    instruction_offset,
                    native_range,
                    roots,
                    derived,
                    chain,
                });
            }
            out.push(FunctionMap {
                symbol,
                stack_size,
                records,
            });
        }
    }

    if out.is_empty() {
        return Err(format!(
            "walked {} bytes and found {maps} map header(s) but no function records",
            bytes.len()
        ));
    }
    Ok(out)
}

fn push_varint(out: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        out.push((value as u8 & 0x7F) | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

fn zigzag(value: i32) -> u64 {
    ((value << 1) ^ (value >> 31)) as u32 as u64
}

/// The two DWARF register numbers the compact format's short base tags stand
/// for. They are **aarch64** numbers *by definition of the format*, not by
/// assumption about the target: tag 0 means "DWARF 29" and tag 1 means
/// "DWARF 31" on every architecture, and the runtime decoder
/// (`gc/roots/stack_maps.rs`) maps them back to the same two constants.
///
/// This was the suspected cause of #7321 — the module names its bases in
/// aarch64 terms throughout — and it is not. On x86-64 every root comes back
/// with DWARF 7 (RSP; measured 56 of 56 on `01_nursery_churn`), which matches
/// neither constant, so it takes the explicit-register tag and round-trips
/// exactly; `verify_roundtrip` now proves that on every compile. The runtime's
/// `chain_walkable` test (`reg ∈ {29, 31}`) is correspondingly false there, so
/// it uses the platform unwinder — which is the correct walker for x86-64,
/// where no fp-chain walker is compiled in.
///
/// The cost of the mismatch is size, not correctness: an x86-64 root spends one
/// extra byte on its register number (403 compact bytes rather than ~347 on
/// that probe). Making the tags mean "the target's FP/SP" would recover it, but
/// it would put the compiler's idea of the target and the runtime's
/// `target_arch` in a position where disagreeing corrupts every root's base —
/// a size win is not worth that, so the tags stay literal.
const DWARF_REG_SP_AARCH64: u16 = 31;
/// Frame pointer, the other base the single-bit encoding can express.
const DWARF_REG_FP_AARCH64: u16 = 29;

/// Emit one root list in the shared tag/delta encoding (see the header-word
/// comment in [`encode_stream`]). Used for both the base roots and the
/// derived slots — the derived list restarts its own delta chain.
fn encode_slots(stream: &mut Vec<u8>, slots: impl Iterator<Item = (u16, i32)>) {
    let mut previous: Option<i32> = None;
    for (reg, offset) in slots {
        let tag = match reg {
            DWARF_REG_FP_AARCH64 => 0u64,
            DWARF_REG_SP_AARCH64 => 1,
            _ => 2,
        };
        let delta = match previous {
            None => offset,
            Some(prev) => offset.wrapping_sub(prev),
        };
        push_varint(stream, (zigzag(delta) << 2) | tag);
        if tag == 2 {
            push_varint(stream, u64::from(reg));
        }
        previous = Some(offset);
    }
}

/// The varint root stream, plus where each function's records start in it.
///
/// `function_offsets[i]` is not derived from anything: it is `bytes.len()` at
/// the moment `encode_stream` begins function `i`, so it IS that function's
/// position by construction. Nothing recomputes it, and a wrong value is not
/// expressible without changing the one line that records it.
///
/// It exists because a decoder that wants one function's records has no other
/// way to find them — the stream is varint-chained, so reaching function `i`
/// means decoding functions `0..i` first. `verify_roundtrip` proves the
/// offsets against the sequential decode on every compile, for every function.
#[derive(Clone)]
struct CompactStream {
    bytes: Vec<u8>,
    /// One entry per function, in `functions` order.
    function_offsets: Vec<u32>,
}

fn same_roots(a: &Record, b: &Record) -> bool {
    a.roots == b.roots && a.derived == b.derived && a.native_range == b.native_range
}

fn root_count(record: &Record) -> usize {
    record.roots.len()
        + record
            .native_range
            .map_or(0, |(_, _, words)| words as usize)
}

#[cfg(all(test, feature = "llvm-inprocess"))]
fn root_slots(record: &Record) -> impl Iterator<Item = (u16, i32)> + '_ {
    record.roots.iter().copied().chain(
        record
            .native_range
            .into_iter()
            .flat_map(|(reg, offset, words)| {
                (0..words).map(move |i| (reg, offset + (i as i32) * 8))
            }),
    )
}

fn encode_stream(functions: &[FunctionMap]) -> Result<CompactStream, String> {
    let mut stream = Vec::new();
    let mut function_offsets = Vec::with_capacity(functions.len());
    for function in functions {
        // Recorded BEFORE any of this function's bytes are pushed. `u32`
        // because that is the width a map format can afford to spend on it
        // per function; a blob that outgrows it must say so here rather than
        // silently wrap and point a decoder at another function's records.
        function_offsets.push(u32::try_from(stream.len()).map_err(|_| {
            format!(
                "{}: the compact stream reached {} bytes, past the u32 a per-function offset can \
                 hold. A wrapped offset would point a decoder at another function's records.",
                function.symbol,
                stream.len()
            )
        })?);
        let mut previous_record: Option<&Record> = None;
        for record in &function.records {
            if previous_record.is_some_and(|previous| same_roots(previous, record)) {
                // Repeat flag: the live set (bases AND deriveds) is the
                // previous record's.
                push_varint(&mut stream, 1);
                continue;
            }
            // v4 header word: (root_count << 2) | (has_derived << 1) | 0.
            // Bit 0 stays the repeat flag, so a v3-shaped record (no
            // deriveds) costs the same bytes it did.
            let has_derived = u64::from(!record.derived.is_empty());
            push_varint(
                &mut stream,
                ((root_count(record) as u64) << 2) | (has_derived << 1),
            );

            // Deltas are zigzagged rather than emitted raw. `decode_v3` sorts
            // roots so they are non-negative in practice, but a raw negative
            // delta sign-extends into a 10-byte varint and silently bloats the
            // map — the format must not depend on an ordering invariant held
            // somewhere else.
            // Base is a 2-bit tag, not a single FP/SP bit: LLVM also uses a
            // callee-saved register (x19 on aarch64) as a frame base pointer
            // in functions with dynamic stack allocation — measured 66 root
            // slots in one real module. A bit cannot express that, and the
            // format must not be the reason a root is unrepresentable.
            //   0 = frame pointer, 1 = stack pointer, 2 = explicit DWARF
            //   register number as a following varint.
            encode_slots(&mut stream, record.roots.iter().copied());
            if let Some((reg, offset, words)) = record.native_range {
                let delta = record
                    .roots
                    .last()
                    .map_or(offset, |&(_, previous)| offset.wrapping_sub(previous));
                // v7 tag 3 describes a contiguous range in constant space.
                push_varint(&mut stream, (zigzag(delta) << 2) | 3);
                push_varint(&mut stream, u64::from(reg));
                push_varint(&mut stream, u64::from(words));
            }
            if !record.derived.is_empty() {
                push_varint(&mut stream, record.derived.len() as u64);
                // Base indices first (into the sorted roots list), then the
                // slots themselves in the shared encoding with a fresh delta
                // chain.
                for &(base_index, _, _) in &record.derived {
                    push_varint(&mut stream, u64::from(base_index));
                }
                encode_slots(
                    &mut stream,
                    record.derived.iter().map(|&(_, reg, off)| (reg, off)),
                );
            }
            previous_record = Some(record);
        }
    }
    Ok(CompactStream {
        bytes: stream,
        function_offsets,
    })
}

fn read_varint(bytes: &[u8], mut at: usize) -> Option<(u64, usize)> {
    let mut value = 0u64;
    let mut shift = 0u32;
    loop {
        let byte = *bytes.get(at)?;
        at += 1;
        value |= u64::from(byte & 0x7F).checked_shl(shift)?;
        if byte & 0x80 == 0 {
            return Some((value, at));
        }
        shift += 7;
        if shift > 63 {
            return None;
        }
    }
}

fn unzigzag(value: u32) -> i32 {
    ((value >> 1) as i32) ^ -((value & 1) as i32)
}

/// Decode `stream` exactly as `perry-runtime`'s `parse_gc_map` does and assert
/// it reproduces the live set of every record.
///
/// This is the check that the *encoding* did not lose roots, and unlike the
/// walker cross-check (`PERRY_STACKMAP_WALKER=verify`) it needs no
/// architecture-specific stack walker, so it holds on every target. It is the
/// half of "did we parse correctly" that a decode-into-something-plausible
/// cannot fake: a repeat flag mis-set, a delta that sign-extends the wrong way,
/// or a base tag written for one architecture and read on another all produce a
/// stream that decodes fine and describes different memory.
///
/// Always on. It walks bytes already in cache and is far below the noise floor
/// of the LLVM run that produced them, and an assertion that has to be switched
/// on is one that is off when it matters.
fn decode_slots(
    stream: &[u8],
    mut cursor: usize,
    count: usize,
    where_: &dyn Fn() -> String,
) -> Result<(Vec<(u16, i32)>, usize), String> {
    let mut slots = Vec::with_capacity(count);
    let mut last: Option<i32> = None;
    for slot in 0..count {
        let (value, next) = read_varint(stream, cursor)
            .ok_or_else(|| format!("{}: truncated slot {slot}", where_()))?;
        cursor = next;
        let dwarf_reg = match value & 3 {
            0 => DWARF_REG_FP_AARCH64,
            1 => DWARF_REG_SP_AARCH64,
            2 => {
                let (reg, next) = read_varint(stream, cursor).ok_or_else(|| {
                    format!("{}: truncated explicit register for slot {slot}", where_())
                })?;
                cursor = next;
                u16::try_from(reg)
                    .map_err(|_| format!("{}: slot {slot} register {reg} exceeds u16", where_()))?
            }
            tag => {
                return Err(format!(
                    "{}: slot {slot} has reserved base tag {tag}",
                    where_()
                ));
            }
        };
        let delta = unzigzag((value >> 2) as u32);
        let offset = match last {
            None => delta,
            Some(previous_offset) => previous_offset.wrapping_add(delta),
        };
        last = Some(offset);
        slots.push((dwarf_reg, offset));
    }
    Ok((slots, cursor))
}

fn verify_roundtrip(functions: &[FunctionMap], compact: &CompactStream) -> Result<(), String> {
    let stream = &compact.bytes[..];
    let mut cursor = 0usize;
    for (function_index, function) in functions.iter().enumerate() {
        // The per-function offset must BE the position the sequential decode
        // reaches. Checked here rather than in a test because this runs on
        // every compile over every function of the binary being produced —
        // 72,669 of them for claude-code — so an offset that is ever wrong
        // fails the compile instead of pointing a decoder at another
        // function's live set. It cannot fire while nothing emits or reads
        // these offsets, which is the point of checking it now.
        let recorded = compact
            .function_offsets
            .get(function_index)
            .copied()
            .ok_or_else(|| {
                format!(
                    "{}: the encoder recorded {} function offsets for {} functions",
                    function.symbol,
                    compact.function_offsets.len(),
                    functions.len()
                )
            })?;
        if recorded as usize != cursor {
            return Err(format!(
                "{}: the encoder recorded this function's records starting at stream offset \
                 {recorded}, but decoding every earlier function reaches {cursor}. A decoder \
                 that trusted the recorded offset would read another function's live set.",
                function.symbol
            ));
        }
        let mut previous: Option<&Record> = None;
        for (index, record) in function.records.iter().enumerate() {
            let where_ = || format!("{} record {index}", function.symbol);
            let (header, next) = read_varint(stream, cursor)
                .ok_or_else(|| format!("{}: truncated record header", where_()))?;
            cursor = next;
            if header & 1 == 1 {
                let prior = previous.ok_or_else(|| {
                    format!("{}: repeat flag with no previous live set", where_())
                })?;
                if !same_roots(prior, record) {
                    return Err(format!("{}: repeat flag changed its live set", where_()));
                }
                continue;
            }
            let decoded = {
                let count = (header >> 2) as usize;
                let has_derived = header & 2 != 0;
                if count != root_count(record) {
                    return Err(format!("{}: decoded root count changed", where_()));
                }
                let (roots, next) = decode_slots(stream, cursor, record.roots.len(), &where_)?;
                cursor = next;
                if let Some((expected_reg, expected_offset, expected_words)) = record.native_range {
                    let (value, next) = read_varint(stream, cursor)
                        .ok_or_else(|| format!("{}: truncated range", where_()))?;
                    let (reg, next) = read_varint(stream, next)
                        .ok_or_else(|| format!("{}: truncated range register", where_()))?;
                    let (words, next) = read_varint(stream, next)
                        .ok_or_else(|| format!("{}: truncated range length", where_()))?;
                    let delta = unzigzag((value >> 2) as u32);
                    let offset = roots
                        .last()
                        .map_or(delta, |&(_, old)| old.wrapping_add(delta));
                    if value & 3 != 3
                        || reg != u64::from(expected_reg)
                        || offset != expected_offset
                        || words != u64::from(expected_words)
                    {
                        return Err(format!(
                            "{}: native root range changed during encoding",
                            where_()
                        ));
                    }
                    cursor = next;
                }
                let derived = if has_derived {
                    let (derived_count, next) = read_varint(stream, cursor)
                        .ok_or_else(|| format!("{}: truncated derived count", where_()))?;
                    cursor = next;
                    let mut bases = Vec::with_capacity(derived_count as usize);
                    for entry in 0..derived_count {
                        let (base_index, next) = read_varint(stream, cursor).ok_or_else(|| {
                            format!("{}: truncated derived base index {entry}", where_())
                        })?;
                        cursor = next;
                        if base_index as usize >= roots.len() {
                            return Err(format!(
                                "{}: derived entry {entry} names base {base_index} of {} roots",
                                where_(),
                                roots.len()
                            ));
                        }
                        bases.push(base_index as u32);
                    }
                    let (slots, next) =
                        decode_slots(stream, cursor, derived_count as usize, &where_)?;
                    cursor = next;
                    bases
                        .into_iter()
                        .zip(slots)
                        .map(|(base, (reg, off))| (base, reg, off))
                        .collect()
                } else {
                    Vec::new()
                };
                (roots, derived)
            };
            if decoded.0 != record.roots || decoded.1 != record.derived {
                return Err(format!(
                    "{}: the compact stream decodes to {decoded:?} but the stack map recorded \
                     roots {:?} derived {:?}. Re-encoding changed this safepoint's live set, so \
                     the collector would scan different words than LLVM described.",
                    where_(),
                    record.roots,
                    record.derived
                ));
            }
            previous = Some(record);
        }
    }
    if cursor != stream.len() {
        return Err(format!(
            "the compact stream has {} trailing byte(s) after the last record — the encoder and \
             the runtime's decoder disagree about the layout",
            stream.len() - cursor
        ));
    }
    Ok(())
}

/// Assemble the emitted directives for one compact map.
///
/// Layout (little-endian), mirrored by the runtime decoder. v9 emits two
/// blobs per FUNCTION, each in a section tied to the function's:
///
/// ```text
/// entry (map section, 4-byte aligned, `e` = the entry's own address):
///   0  i32 function - e
///   4  u32 stack_size
///   8  u32 record_count | version << 24
///  12  i32 records - e
///  16  u32 records_len
/// records (records section, byte aligned):
///      record_count x u32 instruction_offset
///      varint root stream of this function (see `encode_stream`)
/// ```
///
/// The linked map section is the entries of the functions the link kept, in
/// whatever order the link placed them; the runtime sorts by address. Offsets
/// are signed because the linker may place text on either side of the map;
/// the ±2 GiB reach is the same assumption every PC32/PREL32 relocation in
/// the program already makes.
///
/// Instruction offsets are a fixed-width array rather than part of the varint
/// stream because at `-O3` they are **label differences the assembler
/// evaluates** (`Ltmp9-_main`), so their values do not exist at rewrite time.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ObjectFormat {
    MachO,
    Elf,
    Coff,
}

fn format_for(target: &str) -> ObjectFormat {
    if matches!(
        crate::codegen::target_os_of(target),
        Some("macos" | "ios" | "tvos" | "watchos" | "visionos")
    ) {
        ObjectFormat::MachO
    } else if crate::codegen::target_os_of(target) == Some("windows") {
        ObjectFormat::Coff
    } else {
        ObjectFormat::Elf
    }
}

/// ELF only: a local label at each mapped function's entry, keyed by symbol,
/// plus the asm line each one goes after.
///
/// The map cannot name the function symbol itself on ELF. In a shared object
/// (a Linux plugin is `cc -shared` without `-Bsymbolic`) a global
/// default-visibility function is preemptible, and a PC-relative reference to
/// a preemptible symbol does not link: lld refuses (`R_X86_64_PC32 cannot be
/// used against symbol`) and bfd falls back to a DT_TEXTREL. A local label at
/// the same address is resolved against its section at link time whatever the
/// output is. Mach-O and COFF have no interposition for a SUBTRACTOR pair or a
/// REL32 to worry about, so they keep the symbol.
///
/// A mapped function whose definition is not in this file is a hard error: the
/// stack map only ever lists functions of its own module, so that means the
/// label scan is wrong, and guessing would bind the map to the wrong code.
fn elf_entry_labels(
    lines: &[&str],
    block: &RawBlock,
    functions: &[FunctionMap],
) -> Result<(HashMap<String, String>, HashMap<usize, String>), String> {
    let mut by_symbol: HashMap<String, String> = HashMap::new();
    for function in functions {
        let next = format!(".Lperry_gcmap_fn{}", by_symbol.len());
        by_symbol.entry(function.symbol.clone()).or_insert(next);
    }
    let mut by_line = HashMap::new();
    for (index, line) in lines.iter().enumerate() {
        if (block.start_line..block.end_line).contains(&index) {
            continue;
        }
        // LLVM prints a definition at column 0: `name:` then an optional
        // `# @name` comment.
        let Some((name, rest)) = line.split_once(':') else {
            continue;
        };
        if !(rest.is_empty() || rest.starts_with([' ', '\t'])) {
            continue;
        }
        if let Some(label) = by_symbol.get(name) {
            if by_line.values().any(|seen| seen == label) {
                return Err(format!("function `{name}` is defined twice in this module"));
            }
            by_line.insert(index, label.clone());
        }
    }
    if let Some((symbol, _)) = by_symbol
        .iter()
        .find(|(_, label)| !by_line.values().any(|seen| seen == *label))
    {
        return Err(format!(
            "the stack map names `{symbol}`, but no definition of it was found in this \
             module's assembly, so the map could not name its entry with a local label"
        ));
    }
    Ok((by_symbol, by_line))
}

/// Push `line`, then the ELF entry label that belongs right after it, if any.
fn push_line(out: &mut String, index: usize, line: &str, labels: &HashMap<usize, String>) {
    out.push_str(line);
    out.push('\n');
    if let Some(label) = labels.get(&index) {
        out.push_str(label);
        out.push_str(":\n");
    }
}

/// [`push_line`], then the directives that go after that line, if any.
fn push_line_with(
    out: &mut String,
    index: usize,
    line: &str,
    labels: &HashMap<usize, String>,
    after: &HashMap<usize, String>,
) {
    push_line(out, index, line, labels);
    if let Some(text) = after.get(&index) {
        out.push_str(text);
    }
}

/// `entry_labels` maps a function symbol to the local label the map names it
/// by (ELF — see [`elf_entry_labels`]); a symbol not in it is named directly.
fn emit_asm(
    functions: &[FunctionMap],
    compact: &CompactStream,
    format: ObjectFormat,
    entry_labels: &HashMap<String, String>,
    cold: &[Option<ColdChains>],
) -> String {
    let stream = &compact.bytes[..];
    let mut out = String::new();
    for (index, function) in functions.iter().enumerate() {
        let begin = compact.function_offsets[index] as usize;
        let end = compact
            .function_offsets
            .get(index + 1)
            .map_or(stream.len(), |&next| next as usize);
        let own_stream = &stream[begin..end];
        // Section directives that tie each blob to the function's section.
        // Mach-O labels start with `l`: linker-private symbols, each the start
        // of its own atom (`.subsections_via_symbols`), dropped from the
        // output; ELF and COFF tie sections, so `.L` temporaries do.
        let (map_section, rec_section, map_label, rec_label) = match format {
            ObjectFormat::Elf => (
                format!(
                    "{ELF_SECTION},{},unique,{}",
                    function.symbol,
                    ELF_UNIQUE_BASE + 2 * index as u64
                ),
                format!(
                    "{ELF_RECORDS_SECTION},{},unique,{}",
                    function.symbol,
                    ELF_UNIQUE_BASE + 2 * index as u64 + 1
                ),
                format!(".Lperry_gcmap{index}"),
                format!(".Lperry_gcrec{index}"),
            ),
            ObjectFormat::MachO => (
                MACHO_SECTION.to_string(),
                MACHO_RECORDS_SECTION.to_string(),
                format!("lperry_gcmap{index}"),
                format!("lperry_gcrec{index}"),
            ),
            ObjectFormat::Coff => (
                format!("{COFF_SECTION},associative,{}", function.symbol),
                format!("{COFF_RECORDS_SECTION},associative,{}", function.symbol),
                format!(".Lperry_gcmap{index}"),
                format!(".Lperry_gcrec{index}"),
            ),
        };
        out.push_str(&format!("\t.section\t{rec_section}\n"));
        out.push_str(&format!("{rec_label}:\n"));
        for record in &function.records {
            out.push_str(&format!("\t.long\t{}\n", record.instruction_offset));
        }
        for chunk in own_stream.chunks(32) {
            let bytes: Vec<String> = chunk.iter().map(|b| b.to_string()).collect();
            out.push_str(&format!("\t.byte\t{}\n", bytes.join(",")));
        }
        let records_len = function.records.len() * 4 + own_stream.len();
        out.push_str(&format!("\t.section\t{map_section}\n"));
        out.push_str("\t.p2align\t2\n");
        out.push_str(&format!("{map_label}:\n"));
        // v6: link-time differences, never absolute addresses — that is what
        // keeps the section free of dynamic relocations.
        let entry = entry_labels
            .get(&function.symbol)
            .unwrap_or(&function.symbol);
        out.push_str(&format!("\t.long\t{entry}-{map_label}\n"));
        out.push_str(&format!("\t.long\t{}\n", function.stack_size as u32));
        out.push_str(&format!(
            "\t.long\t{}\n",
            function.records.len() as u32 | u32::from(GC_MAP_VERSION) << 24
        ));
        out.push_str(&format!("\t.long\t{rec_label}-{map_label}\n"));
        out.push_str(&format!("\t.long\t{records_len}\n"));
        if let Some(Some(cold)) = cold.get(index) {
            emit_cold_chains(&mut out, function, index, format, entry, &rec_label, cold);
        }
    }
    out
}

/// Byte length of every v9 blob of one module: an entry and a records blob
/// per function.
fn compact_len(functions: &[FunctionMap], stream_len: usize) -> usize {
    let record_total: usize = functions.iter().map(|f| f.records.len()).sum();
    functions.len() * DIRECTORY_ENTRY_BYTES + record_total * 4 + stream_len
}

/// Statistics for the caller to log — a compaction that silently did nothing
/// must be distinguishable from one that ran.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct GcMapStats {
    original_bytes: usize,
    compact_bytes: usize,
    functions: usize,
    records: usize,
    roots: usize,
}

/// Rewrite the LLVM stack-map block in `asm` into the compact map.
///
/// Returns `None` when there is no stack-map block to rewrite (the common case
/// for a module without safepoints) or when the block does not parse.
///
/// Those two are NOT the same to the caller: no block is fine, while a block
/// that fails to parse is a hard error in `compact_and_assemble`. Keeping
/// LLVM's section in that case would look conservative and would in fact lose
/// the module's roots, because the runtime reads only the compact section.
#[cfg(test)]
fn compact_stack_map_asm(asm: &str, target: &str) -> Result<Option<(String, GcMapStats)>, String> {
    compact_stack_map_asm_with_chains(asm, target, &Vec::new())
}

fn compact_stack_map_asm_with_chains(
    asm: &str,
    target: &str,
    chains: &InlineChains,
) -> Result<Option<(String, GcMapStats)>, String> {
    rewrite_stack_map(asm, target, chains, false)
}

/// A line of [`compact_map_for_object`]'s text that names a function's entry
/// label: `#perry_bind\t<label>\t<line of the function's definition>`.
const BIND_LINE: &str = "#perry_bind\t";

/// Whether a unit for `target` can get its compact map while its object is
/// written (`inprocess::direct_object`): ELF only. Not COFF: the hosts that
/// emit it mostly have no C++ LLVM API. Not Mach-O: the functions of inline
/// chains are kept by a branch inside the caller's code
/// ([`macho_function_end`]), which only the assembly text can add.
#[cfg(feature = "llvm-inprocess")]
pub(crate) fn object_map_supported(target: &str) -> bool {
    let arch = target.starts_with("aarch64")
        || target.starts_with("arm64")
        || target.starts_with("x86_64");
    arch && matches!(format_for(target), ObjectFormat::Elf)
}

/// The compact map of a unit whose object is being written, as assembly for
/// that object alone.
///
/// `text` is one `name:` line per function the unit defines, then LLVM's
/// stack-map block as it prints it; `chain_lines` are the unit's
/// [`INLINE_CHAIN_LINE`]s. The answer is the map [`compact_and_assemble`]
/// splices into the unit's assembly, without the unit: [`BIND_LINE`]s for the
/// labels that text writes after a function's own, then the directives.
#[cfg(feature = "llvm-inprocess")]
pub(crate) fn compact_map_for_object(
    text: &str,
    target: &str,
    chain_lines: &str,
) -> Result<String, String> {
    let (_, chains) = take_inline_chains(chain_lines)?;
    let Some((map, stats)) = rewrite_stack_map(text, target, &chains, true)? else {
        return Err("LLVM handed over no stack-map section".to_string());
    };
    log::debug!(
        "perry-codegen: gc map {} -> {} bytes ({} functions, {} records, {} roots)",
        stats.original_bytes,
        stats.compact_bytes,
        stats.functions,
        stats.records,
        stats.roots,
    );
    crate::statepoint_report::note_gc_map(stats.functions, stats.records, stats.roots);
    Ok(map)
}

/// `map_only`: `asm` is definitions and the block
/// ([`compact_map_for_object`]), and the answer is the map alone.
fn rewrite_stack_map(
    asm: &str,
    target: &str,
    chains: &InlineChains,
    map_only: bool,
) -> Result<Option<(String, GcMapStats)>, String> {
    let lines: Vec<&str> = asm.lines().collect();
    if find_block_start(&lines).is_none() {
        if !chains.is_empty() {
            return Err("inline chains were stamped but the module has no stack map".into());
        }
        return Ok(None);
    }
    let block = parse_block(&lines, word_width_for(target))?;
    let functions = decode_v3(&block)?;
    let stream = encode_stream(&functions)?;
    verify_roundtrip(&functions, &stream)?;

    let stats = GcMapStats {
        original_bytes: block.bytes.len(),
        compact_bytes: compact_len(&functions, stream.bytes.len()),
        functions: functions.len(),
        records: functions.iter().map(|f| f.records.len()).sum(),
        roots: functions
            .iter()
            .flat_map(|f| f.records.iter())
            .map(root_count)
            .sum(),
    };

    let format = format_for(target);
    let (mut entry_labels, mut label_lines) = match format {
        ObjectFormat::Elf => elf_entry_labels(&lines, &block, &functions)?,
        ObjectFormat::MachO | ObjectFormat::Coff => (HashMap::new(), HashMap::new()),
    };
    let mut after_lines: HashMap<usize, String> = HashMap::new();
    let stamped = functions
        .iter()
        .any(|f| f.records.iter().any(|r| r.chain != 0));
    let cold = if chains.is_empty() && !stamped {
        Vec::new()
    } else {
        if matches!(format, ObjectFormat::Coff) {
            return Err("inline chains are not supported for COFF targets".into());
        }
        let defined = definitions(&lines, &block, format);
        // A chain names a function by its entry. On ELF a defined function
        // is named through a local label at its entry, as the map names it
        // (a PC-relative reference to a preemptible symbol does not link
        // into a shared object); elsewhere by its symbol.
        let label_of = std::cell::RefCell::new((&mut entry_labels, &mut label_lines));
        let symbol_of = |name: &str| -> Option<String> {
            match defined.get(name) {
                Some((line, spelling)) => {
                    if !matches!(format, ObjectFormat::Elf) {
                        return Some(spelling.clone());
                    }
                    let mut guard = label_of.borrow_mut();
                    let (labels, lines_map) = &mut *guard;
                    if let Some(label) = labels.get(spelling) {
                        return Some(label.clone());
                    }
                    if let Some(label) = lines_map.get(line) {
                        return Some(label.clone());
                    }
                    let label = format!(".Lperry_gcinl_fn{}", lines_map.len());
                    lines_map.insert(*line, label.clone());
                    labels.insert(spelling.clone(), label.clone());
                    Some(label)
                }
                // Defined in another codegen unit of the program.
                None => Some(external_spelling(name, format)),
            }
        };
        let cold = cold_chains(&functions, chains, format, &symbol_of)?;
        // The chain functions are referenced from the caller's own text, so
        // the link marks them exactly as it marks a called function. The
        // cold section alone is not enough, on either format: it is tied to
        // the caller (`SHF_LINK_ORDER`, `live_support`), and a function
        // reached only from such a section is marked after the pass that
        // keeps the tied sections, its own name record among them. The
        // function stays and its frame loses its name.
        //
        // ELF: a no-op relocation at the caller's entry. Mach-O has no such
        // relocation: a branch after the caller's last instruction, inside
        // its atom and never reached (`macho_function_end`).
        for (function, cold) in functions.iter().zip(&cold) {
            let Some(cold) = cold else { continue };
            let Some((line, _)) = defined.get(&llvm_name_of(&function.symbol, format)) else {
                return Err(format!(
                    "`{}` has inline chains but no definition here",
                    function.symbol
                ));
            };
            let (at, reference): (usize, Box<dyn Fn(&str) -> String>) = match format {
                ObjectFormat::Elf => {
                    let none = if target.starts_with("x86_64") {
                        "R_X86_64_NONE"
                    } else {
                        "R_AARCH64_NONE"
                    };
                    // In the unit's text the directive stands at the
                    // caller's entry; alone, it names the entry's label.
                    let position = if map_only {
                        label_of.borrow().1.get(line).cloned().ok_or_else(|| {
                            format!("`{}` has inline chains but no entry label", function.symbol)
                        })?
                    } else {
                        ".".to_string()
                    };
                    (
                        *line,
                        Box::new(move |symbol| format!("\t.reloc\t{position}, {none}, {symbol}\n")),
                    )
                }
                ObjectFormat::MachO => {
                    let Some(end) = macho_function_end(&lines, *line, block.start_line) else {
                        return Err(format!(
                            "`{}` has inline chains but no `.cfi_endproc` to end it",
                            function.symbol
                        ));
                    };
                    let branch = if target.starts_with("x86_64") {
                        "jmp"
                    } else {
                        "b"
                    };
                    (
                        end,
                        Box::new(move |symbol| format!("\t{branch}\t{symbol}\n")),
                    )
                }
                // Refused above.
                ObjectFormat::Coff => continue,
            };
            let mut seen = std::collections::BTreeSet::new();
            let text = after_lines.entry(at).or_default();
            for symbol in cold.chains.iter().flatten().flatten() {
                if seen.insert(symbol.clone()) {
                    text.push_str(&reference(symbol));
                }
            }
        }
        cold
    };
    let stats = GcMapStats {
        compact_bytes: stats.compact_bytes + cold_len(&cold),
        ..stats
    };
    if !cold.is_empty() && std::env::var_os("PERRY_INLINE_FRAMES_STATS").is_some() {
        let pairs: usize = cold.iter().flatten().map(|c| c.pairs.len()).sum();
        let records: usize = functions.iter().map(|f| f.records.len()).sum();
        eprintln!(
            "[perry] inline frames: {} functions with chains, {} chained records of {}, cold table {} bytes, gc map {} bytes",
            cold.iter().flatten().count(),
            pairs,
            records,
            cold_len(&cold),
            compact_len(&functions, stream.bytes.len()),
        );
    }
    let replacement = emit_asm(&functions, &stream, format, &entry_labels, &cold);
    if map_only {
        let mut out = String::new();
        let mut bound: Vec<_> = label_lines.iter().collect();
        bound.sort();
        for (line, label) in bound {
            out.push_str(&format!("{BIND_LINE}{label}\t{line}\n"));
        }
        let mut after: Vec<_> = after_lines.iter().collect();
        after.sort();
        for (_, text) in after {
            out.push_str(text);
        }
        out.push_str(&replacement);
        for line in &block.carried {
            if !is_symbol_assignment(line) {
                out.push('\t');
            }
            out.push_str(line);
            out.push('\n');
        }
        return Ok(Some((out, stats)));
    }
    let mut out = String::with_capacity(asm.len());
    for (index, line) in lines[..block.start_line].iter().enumerate() {
        // `.no_dead_strip` named LLVM's block from outside it. The compact
        // map retains nothing by itself (each entry lives with its function),
        // so it goes with the block.
        if line.contains(".no_dead_strip") && line.contains("__LLVM_StackMaps") {
            continue;
        } else {
            push_line_with(&mut out, index, line, &label_lines, &after_lines);
        }
    }
    out.push_str(&replacement);
    // Re-emit the symbol lines the block swallowed, in their original order,
    // exactly where they stood: after the map, before the section switch
    // that ends the block. They are position-independent (attributes and
    // assignments), so the only thing that matters is that they are present.
    for line in &block.carried {
        if !is_symbol_assignment(line) {
            out.push('\t');
        }
        out.push_str(line);
        out.push('\n');
    }
    for (index, line) in lines.iter().enumerate().skip(block.end_line) {
        if line.contains("__LLVM_StackMaps") {
            continue;
        }
        push_line_with(&mut out, index, line, &label_lines, &after_lines);
    }
    Ok(Some((out, stats)))
}

/// Decode the stack map in `asm` down to exactly what the collector reads at
/// run time: per function symbol, one entry per safepoint listing that
/// safepoint's deduplicated `(dwarf_reg, frame_offset)` roots.
///
/// The seam `native_root_coverage` asserts through (#7502). It deliberately
/// runs `encode_stream` + `verify_roundtrip` rather than handing back
/// `decode_v3`'s output, so a test's "this safepoint has N roots" is a claim
/// about the **compact map the binary ships**, not about an intermediate the
/// encoder could still drop on the floor. Absence of a block is an `Err`, not
/// an empty `Ok`: "there were no roots" and "there was no map" must not be the
/// same answer to a caller that is about to assert a root count is zero.
#[cfg(all(test, feature = "llvm-inprocess"))]
#[allow(clippy::type_complexity)]
pub(crate) fn decode_stack_map_roots(
    asm: &str,
    target: &str,
) -> Result<Vec<(String, Vec<Vec<(u16, i32)>>)>, String> {
    let lines: Vec<&str> = asm.lines().collect();
    if find_block_start(&lines).is_none() {
        return Err("assembly carries no stack-map section".to_string());
    }
    let block = parse_block(&lines, word_width_for(target))?;
    let functions = decode_v3(&block)?;
    let stream = encode_stream(&functions)?;
    verify_roundtrip(&functions, &stream)?;
    Ok(functions
        .into_iter()
        .map(|f| {
            (
                f.symbol,
                f.records
                    .iter()
                    .map(|r| root_slots(r).collect())
                    .collect::<Vec<_>>(),
            )
        })
        .collect())
}

/// Rewrite the stack map in `asm_path` into Perry's compact form, then
/// assemble it to `obj_path`.
///
/// A module with no stack-map block is assembled unchanged — there is nothing
/// to compact.
///
/// A module that HAS a block which does not parse is a hard error, not a
/// fallback. Keeping LLVM's section there looks conservative and is not: the
/// runtime reads only `__perry_gcmap`, so that module's records would be
/// present in the binary, unread, and its roots invisible to the collector —
/// while other modules still emit a valid section, so even the "section
/// present but undecodable" guard in the runtime stays quiet. Silent lost
/// roots are precisely what this backend exists to make impossible.
///
/// `clang` is the external clang that printed the assembly; `None` means
/// Perry's own LLVM printed it. The LLVM that printed the text assembles it,
/// because an older assembler rejects directives a newer printer emits.
pub fn compact_and_assemble(
    clang: Option<&Path>,
    target: &str,
    asm_path: &Path,
    obj_path: &Path,
    codegen_args: &[String],
) -> Result<()> {
    let asm = fs::read_to_string(asm_path)
        .with_context(|| format!("Failed to read assembly at {}", asm_path.display()))?;

    // Only the two object formats whose section syntax this module emits, and
    // whose section the runtime knows how to find, can be rewritten.
    //
    // Assembling unchanged on anything else looks like a graceful degradation
    // and is the opposite: the object would carry LLVM's `__llvm_stackmaps`
    // and no `__perry_gcmap`, the runtime reads only the compact section, and
    // the collector finds no native roots at all — the exact outcome the hard
    // error below exists to prevent, reached with no diagnostic. The mode is
    // opt-in, so refusing loudly costs nothing.
    // Architectures whose frame bases this runtime can resolve. x86-64 joined
    // aarch64 once SP-relative roots stopped going through
    // `_Unwind_GetGR(SP)` — not a supported query, and the garbage it returned
    // is what the collector wrote through — and started deriving the base from
    // `_Unwind_GetCFA` instead.
    //
    // Still a deny-list rather than an allow-anything: a target whose bases the
    // runtime cannot resolve must fail the compile, because the alternative is
    // a binary that segfaults during collection with no diagnostic.
    let arch_supported = target.starts_with("aarch64")
        || target.starts_with("arm64")
        || target.starts_with("x86_64");
    // No pointer-width refusal here on purpose. Since v6 the function field is
    // a 32-bit offset on every target, so watchOS `arm64_32` (ILP32) emits the
    // same blob as LP64 — a narrow pointer is not a separate case at all.
    if !arch_supported {
        return Err(anyhow!(
            "perry: statepoint GC roots are not supported for target \
             `{target}` — its roots are recorded against frame bases this \
             runtime cannot resolve, and the collector would segfault rather \
             than report anything. Tracked for #7173."
        ));
    }
    // Windows x86-64 is enabled (#7354): the runtime walks native frames there
    // with `RtlVirtualUnwind` (`gc/roots/stack_maps.rs`), verified on a real
    // Windows host against the pinned oracle with non-zero walk telemetry.
    //
    // ARM64 Windows stays refused. It passes the `arch_supported` check above
    // (aarch64) and it is COFF, but the runtime's Windows walker is x86-64
    // only — the `CONTEXT` layout and the unwinder's register model differ on
    // ARM64 — so that combination still has NO walker and falls to the stub
    // that visits nothing. Emitting the map anyway would produce exactly the
    // failure this backend exists to prevent: a binary whose roots the
    // collector cannot find, with no diagnostic.
    if matches!(format_for(target), ObjectFormat::Coff) && !target.starts_with("x86_64") {
        return Err(anyhow!(
            "perry: statepoint GC roots are not enabled for target \
             `{target}` yet — the COFF section and its PE lookup exist, but the \
             runtime's Windows stack walker is x86-64 only, so no frame would \
             ever be visited and the collector would free live objects. \
             Tracked for #7173."
        ));
    }

    let (asm, chains) = take_inline_chains(&asm)
        .map_err(|reason| anyhow!("perry: inline chain table: {reason}"))?;
    let compacted = compact_stack_map_asm_with_chains(&asm, target, &chains).map_err(|reason| {
        anyhow!(
            "perry: this module emits an LLVM stack map that the compact-map \
             rewriter could not parse, so its GC roots would be invisible to \
             the collector (the runtime reads only the compact section). \
             Refusing to emit a binary that would lose roots silently.\n\
             \n\
             reason: {reason}\n\
             target: {target}\n\
             assembly left at: {}",
            asm_path.display()
        )
    })?;
    let mut text = None;
    if let Some((rewritten, stats)) = compacted {
        text = Some(rewritten);
        log::debug!(
            "perry-codegen: gc map {} -> {} bytes ({} functions, {} records, {} roots)",
            stats.original_bytes,
            stats.compact_bytes,
            stats.functions,
            stats.records,
            stats.roots,
        );
        // The statepoint report's safepoint counts come from here and nowhere
        // else. Perry does not choose which calls become safepoints — RS4GC
        // does, inside LLVM — so this parse of the emitted assembly is the
        // only place the real numbers exist.
        crate::statepoint_report::note_gc_map(stats.functions, stats.records, stats.roots);
    }
    if let Some(text) = &text {
        fs::write(asm_path, text).with_context(|| {
            format!(
                "Failed to write compacted assembly at {}",
                asm_path.display()
            )
        })?;
    }

    let Some(clang) = clang else {
        let text = text.as_deref().unwrap_or(&asm);
        let object = assemble_with_bundled_llvm(text, target, codegen_args).map_err(|e| {
            anyhow!(
                "assembling the compacted stack map failed.\n\
                 assembly left at: {}\n\
                 \n\
                 {e:#}",
                asm_path.display()
            )
        })?;
        fs::write(obj_path, object)
            .with_context(|| format!("Failed to write {}", obj_path.display()))?;
        let _ = fs::remove_file(asm_path);
        return Ok(());
    };

    assemble(clang, target, asm_path, obj_path, codegen_args)
}

#[cfg(feature = "llvm-inprocess")]
fn assemble_with_bundled_llvm(
    text: &str,
    target: &str,
    codegen_args: &[String],
) -> Result<Vec<u8>> {
    crate::inprocess::assemble_text(text, target, &cpu_selection_flags(codegen_args))
}

#[cfg(not(feature = "llvm-inprocess"))]
fn assemble_with_bundled_llvm(_: &str, _: &str, _: &[String]) -> Result<Vec<u8>> {
    Err(anyhow!(
        "this perry was built without the `llvm-inprocess` cargo feature"
    ))
}

/// The subset of the codegen's clang argv that selects the target MACHINE.
///
/// The assembler must be told the same machine the code generator was told, or
/// it rejects instructions the generator legitimately emitted. Optimisation and
/// output flags are excluded: they mean nothing to an assembler, and forwarding
/// them wholesale would be a second way for the two invocations to disagree.
fn cpu_selection_flags(codegen_args: &[String]) -> Vec<&String> {
    codegen_args
        .iter()
        .filter(|a| a.starts_with("-mcpu=") || a.starts_with("-march=") || a.starts_with("-mtune="))
        .collect()
}

/// CPU flags for the stack-map assembler: the codegen's own CPU selection, or,
/// when it named none, the CPU the code generator defaulted to.
///
/// With no explicit CPU the code generator picks its per-triple default
/// (`inprocess::default_cpu_for_triple`: `apple-m1` for every arm64 Apple
/// triple), but clang's own default differs per OS: `apple-a7` for
/// `arm64-apple-ios`. The assembler then rejects legitimately generated
/// ARMv8.3 instructions (`instruction requires: rcpc`), failing every iOS
/// device build that doesn't pass `--march`. Name the same CPU.
fn assembler_cpu_flags(codegen_args: &[String], target: &str) -> Vec<String> {
    let mut flags: Vec<String> = cpu_selection_flags(codegen_args)
        .into_iter()
        .cloned()
        .collect();
    if flags.is_empty() {
        let is_aarch64 = target.starts_with("arm64") || target.starts_with("aarch64");
        if is_aarch64 && target.contains("apple") {
            flags.push("-mcpu=apple-m1".to_string());
        }
    }
    flags
}

fn assemble(
    clang: &Path,
    target: &str,
    asm_path: &Path,
    obj_path: &Path,
    codegen_args: &[String],
) -> Result<()> {
    // Mirror the codegen's CPU selection onto the assembler.
    //
    // With `--march native` (or a CPU name such as `neoverse-n2`) on a host
    // with SVE (Graviton, and any aarch64 server part) LLVM emits SVE
    // instructions -- `mov z1.d, #…`.
    // Assembling that text with a clang that was given no `-mcpu` fails with
    // `instruction requires: sve or sme`, because the assembler defaults to the
    // portable baseline while the code generator did not.
    //
    // The two invocations describe the SAME machine and must agree. Forwarding
    // only the CPU-selection flags keeps that contract without dragging along
    // optimisation or output flags, which mean nothing to an assembler.
    let cpu_flags = assembler_cpu_flags(codegen_args, target);
    let output = Command::new(clang)
        .arg("-c")
        .arg(asm_path)
        .arg("-o")
        .arg(obj_path)
        .args(&cpu_flags)
        .arg("-target")
        .arg(target)
        .output()
        .with_context(|| format!("Failed to invoke {}", clang.display()))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(anyhow!(
            "assembling the compacted stack map failed (status={}).\n\
             assembly left at: {}\n\
             \n\
             stderr:\n{}{}",
            output.status,
            asm_path.display(),
            stderr,
            assembler_skew_hint(&stderr, clang)
        ));
    }
    let _ = fs::remove_file(asm_path);
    Ok(())
}

/// The text was printed by Perry's bundled LLVM; an assembler that does not
/// know one of its directives is older than that LLVM.
fn assembler_skew_hint(stderr: &str, clang: &Path) -> String {
    if !stderr.contains("unknown directive") {
        return String::new();
    }
    format!(
        "\nhint: {} is older than the LLVM that printed this assembly. Set \
         PERRY_LLVM_CLANG to a clang at least as new as Perry's bundled LLVM.\n",
        clang.display()
    )
}

#[cfg(test)]
#[path = "gc_map_tests.rs"]
mod tests;
