//! CTEVAL image cells: a cell a module init left when the compiler ran it at
//! build time (`codegen::cteval`), emitted exactly as the runtime laid it out.
//!
//! The cell is the captured bytes with an image header: the GC type, layout
//! bits (`reserved`) and size the runtime wrote, and the image flags
//! (`IMAGE_CELL_FLAGS`: marked and pinned) in place of the allocator's. Its
//! traced words are link-time constants through [`slot_init`], so they follow
//! the same per-target rules as every other image cell (relocation, split
//! halves, startup tagging). It lives in the `perry_program` section, not in
//! `perry_realm`: the realm holds static cells shared by every agent, while a
//! program cell is the primary agent's module value, written and grown after
//! the image. The collector treats both as image cells (`gc/image_cells.rs`):
//! never moved or swept, a later heap store into it remembered.

use super::{program_section, slot_init, Slot, TagFixup, GC_HEADER_SIZE, IMAGE_CELL_FLAGS};
use crate::module::LlModule;

pub(crate) struct CapturedCell<'a> {
    pub(crate) exported: bool,
    pub(crate) obj_type: u8,
    pub(crate) reserved: u16,
    /// The whole cell, header included. Slot words are replaced.
    pub(crate) bytes: &'a [u8],
    /// (byte offset from the header, value), sorted by offset, 8-aligned.
    pub(crate) slots: &'a [(u32, Slot)],
    /// The global the cell lives and dies with on ELF (see
    /// [`super::ArrayCell::owner`]); it must be defined before the cell.
    pub(crate) owner: Option<&'a str>,
}

fn bytes_ll(b: &[u8]) -> String {
    let mut s = String::new();
    for &c in b {
        if (0x20..0x7f).contains(&c) && c != b'"' && c != b'\\' {
            s.push(char::from(c));
        } else {
            s.push_str(&format!("\\{c:02X}"));
        }
    }
    s
}

pub(crate) fn emit_captured_cell(
    llmod: &mut LlModule,
    name: &str,
    cell: &CapturedCell<'_>,
) -> Vec<TagFixup> {
    let triple = llmod.target_triple.clone();
    let header = GC_HEADER_SIZE as usize;
    let size = cell.bytes.len();
    assert!(size >= header, "an image cell holds its header");
    let size32 = u32::try_from(size).expect("image cell size fits u32");
    let mut types: Vec<String> = vec!["i8".into(), "i8".into(), "i16".into(), "i32".into()];
    let mut inits: Vec<String> = vec![
        format!("i8 {}", cell.obj_type),
        format!("i8 {IMAGE_CELL_FLAGS}"),
        format!("i16 {}", cell.reserved as i16),
        format!("i32 {}", size32 as i32),
    ];
    let mut fixups = Vec::new();
    let mut at = header;
    let raw = |types: &mut Vec<String>, inits: &mut Vec<String>, from: usize, to: usize| {
        if to > from {
            let ty = format!("[{} x i8]", to - from);
            inits.push(format!("{ty} c\"{}\"", bytes_ll(&cell.bytes[from..to])));
            types.push(ty);
        }
    };
    for (off, slot) in cell.slots {
        let off = *off as usize;
        assert!(
            off >= at && off % 8 == 0 && off + 8 <= size,
            "slot {off} of a {size}-byte cell"
        );
        raw(&mut types, &mut inits, at, off);
        let (ty, init, tag) = slot_init(&triple, slot);
        types.push(ty.into());
        inits.push(format!("{ty} {init}"));
        if let Some(tag) = tag {
            fixups.push(TagFixup {
                cell: name.to_string(),
                offset: off as u64,
                tag,
            });
        }
        at = off + 8;
    }
    raw(&mut types, &mut inits, at, size);
    let associated = match cell.owner {
        Some(owner)
            if crate::fn_record::RecordFormat::of(&triple)
                == crate::fn_record::RecordFormat::Elf =>
        {
            format!(", !associated !{{ptr @{owner}}}")
        }
        _ => String::new(),
    };
    let linkage = if cell.exported { "" } else { "internal " };
    llmod.add_raw_global(format!(
        "@{name} = {linkage}global <{{ {} }}> <{{ {} }}>, section \"{}\", align 8{associated}",
        types.join(", "),
        inits.join(", "),
        program_section(&triple)
    ));
    fixups
}
