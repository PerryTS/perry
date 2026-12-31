//! What wasmi does not tell about a module: the external index of each export,
//! and the module's own `externref` tables and globals.
//!
//! The host must reach every place that can hold an `externref` (see
//! `externrefs`), and wasmi gives access to exports only. So a module with
//! such a place is compiled with an extra export for each one it does not
//! export itself, and its start function is an export that the host calls
//! once it knows the places. The extra exports are in no list that JS sees.

use std::collections::BTreeSet;

use super::*;
use wasmparser::{BinaryReader, BinaryReaderError, ExternalKind, Payload, TypeRef};

#[derive(Default)]
pub(super) struct ModuleScan {
    /// External indices and names of the export section, in its order.
    pub(super) indices: Box<[usize]>,
    pub(super) names: Box<[Box<str>]>,
    /// The export names of the module's `externref` places, one for each.
    pub(super) externref_places: Box<[Box<str>]>,
    /// The export name of the start function in `exposed`.
    pub(super) start: Option<Box<str>>,
    /// The module to compile instead, when it needs extra exports.
    pub(super) exposed: Option<Vec<u8>>,
}

const EXPORT_SECTION: u8 = 7;
const START_SECTION: u8 = 8;
const TAG_SECTION: u8 = 13;

/// Scan a module that wasmi has validated.
pub(super) fn scan(bytes: &[u8]) -> Result<ModuleScan, WasmHostError> {
    let error = |error: BinaryReaderError| WasmHostError::Compile(error.to_string());
    let (mut tables, mut globals) = (0u32, 0u32);
    // The module's own places that no export has named yet: kind and index.
    let mut places = BTreeSet::new();
    let mut start = None;
    let (mut indices, mut names, mut exposed_names) = (Vec::new(), Vec::new(), Vec::new());
    for payload in wasmparser::Parser::new(0).parse_all(bytes) {
        match payload.map_err(error)? {
            Payload::ImportSection(imports) => {
                for import in imports {
                    match import.map_err(error)?.ty {
                        TypeRef::Table(_) => tables += 1,
                        TypeRef::Global(_) => globals += 1,
                        _ => {}
                    }
                }
            }
            Payload::TableSection(section) => {
                for table in section {
                    if table.map_err(error)?.ty.element_type.is_extern_ref() {
                        places.insert((WASM_EXTERN_KIND_TABLE, tables));
                    }
                    tables += 1;
                }
            }
            Payload::GlobalSection(section) => {
                for global in section {
                    let ty = global.map_err(error)?.ty.content_type;
                    if matches!(ty, wasmparser::ValType::Ref(ty) if ty.is_extern_ref()) {
                        places.insert((WASM_EXTERN_KIND_GLOBAL, globals));
                    }
                    globals += 1;
                }
            }
            Payload::ExportSection(exports) => {
                for export in exports {
                    let export = export.map_err(error)?;
                    let place = match export.kind {
                        ExternalKind::Table => (WASM_EXTERN_KIND_TABLE, export.index),
                        ExternalKind::Global => (WASM_EXTERN_KIND_GLOBAL, export.index),
                        _ => (WASM_EXTERN_KIND_FUNCTION, export.index),
                    };
                    if places.remove(&place) {
                        exposed_names.push(Box::<str>::from(export.name));
                    }
                    indices.push(export.index as usize);
                    names.push(Box::<str>::from(export.name));
                }
            }
            Payload::StartSection { func, .. } => start = Some(func),
            Payload::CodeSectionStart { .. } => break,
            _ => {}
        }
    }
    let mut scan = ModuleScan {
        indices: indices.into(),
        names: names.into(),
        ..ModuleScan::default()
    };
    let has_places = !places.is_empty() || !exposed_names.is_empty();
    start = start.filter(|_| has_places);
    if !places.is_empty() || start.is_some() {
        let mut prefix = String::from("perry:");
        while scan.names.iter().any(|name| name.starts_with(&prefix)) {
            prefix.push(':');
        }
        let mut extra = Vec::new();
        for (kind, index) in places {
            let name = format!("{prefix}{kind}:{index}");
            exposed_names.push(name.clone().into());
            extra.push((name, kind, index));
        }
        if let Some(func) = start {
            let name = format!("{prefix}start");
            scan.start = Some(name.clone().into());
            extra.push((name, WASM_EXTERN_KIND_FUNCTION, func));
        }
        scan.exposed = Some(expose(bytes, scan.names.len(), &extra).map_err(error)?);
    }
    scan.externref_places = exposed_names.into();
    Ok(scan)
}

/// `bytes` with the `extra` exports after its own `count`, and no start
/// function. The export kinds of the binary format are `WASM_EXTERN_KIND_*`.
fn expose(
    bytes: &[u8],
    count: usize,
    extra: &[(String, u8, u32)],
) -> Result<Vec<u8>, BinaryReaderError> {
    let mut added = Vec::new();
    for (name, kind, index) in extra {
        write_u32(&mut added, name.len() as u32);
        added.extend_from_slice(name.as_bytes());
        added.push(*kind);
        write_u32(&mut added, *index);
    }
    let mut own: &[u8] = &[];
    let mut written = false;
    let mut out = bytes[..8].to_vec();
    let write_exports = |out: &mut Vec<u8>, own: &[u8]| {
        let mut body = Vec::new();
        write_u32(&mut body, (count + extra.len()) as u32);
        body.extend_from_slice(own);
        body.extend_from_slice(&added);
        write_section(out, EXPORT_SECTION, &body);
    };
    let mut reader = BinaryReader::new(&bytes[8..], 8);
    while !reader.eof() {
        let id = reader.read_u8()?;
        let len = reader.read_var_u32()? as usize;
        let body = reader.read_bytes(len)?;
        if id == EXPORT_SECTION {
            let mut entries = BinaryReader::new(body, 0);
            entries.read_var_u32()?;
            own = entries.read_bytes(entries.bytes_remaining())?;
        }
        // The sections before the exports are 1 to 6 and the tags; custom
        // sections (0) can be anywhere.
        if !written && id >= EXPORT_SECTION && id != TAG_SECTION {
            write_exports(&mut out, own);
            written = true;
        }
        if id != EXPORT_SECTION && id != START_SECTION {
            write_section(&mut out, id, body);
        }
    }
    if !written {
        write_exports(&mut out, own);
    }
    Ok(out)
}

fn write_section(out: &mut Vec<u8>, id: u8, body: &[u8]) {
    out.push(id);
    write_u32(out, body.len() as u32);
    out.extend_from_slice(body);
}

/// LEB128, as the binary format writes a `u32`.
fn write_u32(out: &mut Vec<u8>, mut value: u32) {
    while value >= 0x80 {
        out.push(value as u8 | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}
