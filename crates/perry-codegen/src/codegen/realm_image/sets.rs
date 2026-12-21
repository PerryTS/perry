//! A Set's entries are GC storage; its readonly scalar index is the same
//! owner-local index heap births build, borrowed until the first mutation.
use perry_hir::realm_manifest::{RealmDeclaration, RealmStorageFacts, RealmValue};

use super::atoms::RealmAtoms;
use super::*;

fn index(entries: &[RealmValue]) -> Result<Option<perry_abi::OwnedSetIndex>, String> {
    let hashes = entries
        .iter()
        .map(|value| {
            let RealmValue::String(text) = value else {
                return Err(
                    "realm Set requires source-derived stable key hashes for this key kind".into(),
                );
            };
            // The runtime hashes a string entry by the same content digest.
            Ok(perry_abi::set_string_index_hash(
                perry_abi::string_content_hash(text.as_bytes()),
            ))
        })
        .collect::<Result<Vec<_>, String>>()?;
    // The runtime's threshold crossing builds a heap Set's index through the
    // same function, so the image buckets are the ones a birth would have.
    let insertions = hashes
        .into_iter()
        .enumerate()
        .map(|(slot, hash)| {
            Ok((
                hash,
                u32::try_from(slot).map_err(|_| "realm Set too large")?,
            ))
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(perry_abi::OwnedSetIndex::from_insertions(insertions))
}

pub(crate) fn emit_set(
    module: &mut LlModule,
    cell: &RealmDeclaration,
    atoms: &RealmAtoms,
) -> Result<Vec<TagFixup>, String> {
    let Some(RealmStorageFacts::Set { entries }) = &cell.storage else {
        return Err(format!(
            "realm Set {} lacks internal storage facts",
            cell.name
        ));
    };
    let header = cell
        .header
        .as_ref()
        .filter(|h| h.gc_type == 12)
        .ok_or_else(|| format!("realm {} is not a Set cell", cell.name))?;
    if !cell.properties.is_empty() {
        return Err(format!(
            "realm Set {} requires own-property storage facts",
            cell.name
        ));
    }
    // A Set born with its own prototype object (`NodeEnvironmentFlagsSet`)
    // names it in its metadata record, as an ordinary realm receiver does.
    let prototype = match cell.prototype.as_deref() {
        Some("Set.prototype") => Slot::Bits(0),
        Some(prototype) => Slot::Cell(crate::realm_plan::cell_symbol(prototype), POINTER_TAG),
        None => return Err(format!("realm Set {} has no prototype", cell.name)),
    };
    let size = u32::try_from(entries.len()).map_err(|_| "realm Set too large")?;
    if size >= 1 << 31 {
        return Err("realm Set exceeds receiver-word capacity".into());
    }
    let capacity = if size == 0 { 4 } else { size };
    let name = crate::realm_plan::cell_symbol(&cell.name);
    let store = format!("{name}_store");
    let meta = format!("{name}_meta");
    let index_name = format!("{name}_index");
    let ilp32 = crate::target_layout::target_is_ilp32(&module.target_triple);
    let integer = if ilp32 { "i32" } else { "i64" };
    let store_header = if ilp32 { 32 } else { 48 };
    let elements_offset = GC_HEADER_SIZE + store_header;
    let elements = format!("getelementptr (i8, ptr @{store}, i64 {elements_offset})");
    let mut fixups = Vec::new();
    let index = index(entries)?;
    let custom_prototype = !matches!(prototype, Slot::Bits(0));
    if let Some(index) = &index {
        let count = index.buckets().len();
        let buckets = index
            .buckets()
            .iter()
            .map(|b| {
                format!(
                    "{{ i32, i32 }} {{ i32 {}, i32 {} }}",
                    b.hash as i32, b.index as i32
                )
            })
            .collect::<Vec<_>>()
            .join(", ");
        module.add_raw_global(format!("@{index_name}_buckets = private constant [{count} x {{ i32, i32 }}] [{buckets}], align 4"));
        module.add_raw_global(format!("@{index_name} = private constant {{ ptr, {integer}, {integer}, {integer} }} {{ ptr @{index_name}_buckets, {integer} {count}, {integer} {}, {integer} {} }}, align {}", index.live_len(), index.occupied_len(), if ilp32 { 4 } else { 8 }));
        fixups.extend(records::emit_metadata_record(
            module,
            &meta,
            prototype,
            0,
            0,
            Slot::Bits(0),
            Slot::Address {
                symbol: index_name,
                offset: 0,
                tag: 0,
            },
        ));
    } else if custom_prototype {
        fixups.extend(records::emit_metadata_record(
            module,
            &meta,
            prototype,
            0,
            0,
            Slot::Bits(0),
            Slot::Bits(0),
        ));
    }
    let mut types = Vec::new();
    let mut values = Vec::new();
    for slot in 0..capacity {
        let value = if let Some(value) = entries.get(slot as usize) {
            atoms.value(value)?
        } else {
            Slot::Bits(0)
        };
        let (ty, value, tag) = slot_init(&module.target_triple, &value);
        types.push(ty);
        values.push(format!("{ty} {value}"));
        if let Some(tag) = tag {
            fixups.push(TagFixup {
                cell: store.clone(),
                offset: elements_offset + u64::from(slot) * 8,
                tag,
            });
        }
    }
    let (pad_type, pad_value) = if ilp32 {
        ("i32, ", "i32 0, ")
    } else {
        ("", "")
    };
    let payload = types.join(", ");
    let store_size = elements_offset + u64::from(capacity) * 8;
    module.add_raw_global(format!(
        "@{store} = internal global {{ i8, i8, i16, i32, i64, ptr, {integer}, {integer}, ptr, ptr, {pad_type}{{ {payload} }} }} {{ i8 36, i8 {IMAGE_CELL_FLAGS}, i16 0, i32 {store_size}, i64 0, ptr {elements}, {integer} {capacity}, {integer} {size}, ptr null, ptr null, {pad_value}{{ {payload} }} {{ {} }} }}, section \"{}\", align 8",
        values.join(", "), section(&module.target_triple),
    ));
    let (tail_type, tail_value, header_size) = if ilp32 {
        (", i32", ", i32 0", 40)
    } else {
        ("", "", 48)
    };
    let meta = if index.is_some() || custom_prototype {
        user_address(&meta)
    } else {
        "null".into()
    };
    module.add_raw_global(format!(
        "@{name} = global {{ i8, i8, i16, i32, i32, i32, ptr, ptr, i32, i32, ptr{tail_type} }} {{ i8 12, i8 {IMAGE_CELL_FLAGS}, i16 {}, i32 {header_size}, i32 {size}, i32 {capacity}, ptr {elements}, ptr {meta}, i32 {size}, i32 0, ptr {}{tail_value} }}, section \"{}\", align 8",
        header.reserved, user_address(&store), section(&module.target_triple),
    ));
    Ok(fixups)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_realm_sets_have_entries_and_readonly_indexes_on_each_target() {
        let hir = perry_parser::parse_typescript("with ({}) {}", "realm.cjs").unwrap();
        let reach = perry_hir::realm_reach::scan(&hir, crate::realm_manifest::REALM);
        let plan = crate::realm_plan::RealmPlan::from_reach(&reach).unwrap();
        for target in [
            "x86_64-unknown-linux-gnu",
            "aarch64-apple-darwin",
            "x86_64-pc-windows-msvc",
            "wasm32-wasip2",
        ] {
            let mut module = LlModule::new(target);
            let atoms = RealmAtoms::emit(&mut module, &plan).unwrap();
            let (mut count, mut custom) = (0, 0);
            let mut declared = std::collections::BTreeSet::new();
            for cell in plan
                .cells
                .values()
                .filter(|c| matches!(c.storage, Some(RealmStorageFacts::Set { .. })))
            {
                let entries = cell.storage.as_ref().unwrap().values();
                // A Set born with its own prototype names that cell in its metadata
                // record; the prototype is an ordinary object cell, emitted by
                // `objects`, so here it is only declared.
                let own_proto = cell.prototype.as_deref().filter(|p| *p != "Set.prototype");
                if let Some(proto) = own_proto {
                    let symbol = crate::realm_plan::cell_symbol(proto);
                    if declared.insert(symbol.clone()) {
                        module.add_raw_global(format!("@{symbol} = external global i8"));
                    }
                    custom += 1;
                }
                let tags = emit_set(&mut module, cell, &atoms).unwrap();
                assert_eq!(
                    tags.len(),
                    if target.contains("apple") {
                        // Each entry's tag, and the prototype cell's in the metadata.
                        entries.len() + usize::from(own_proto.is_some())
                    } else {
                        0
                    }
                );
                if own_proto.is_some() {
                    assert!(entries.is_empty());
                    assert!(index(entries).unwrap().is_none());
                    continue;
                }
                assert!(entries.len() > 200);
                let index = index(entries).unwrap().unwrap();
                assert_eq!(index.live_len(), entries.len());
                // The image hash of an entry is the runtime's string hash:
                // the ABI content digest of its bytes, mixed by the index ABI.
                let runtime = perry_abi::OwnedSetIndex::from_insertions(
                    entries.iter().enumerate().map(|(slot, value)| {
                        let RealmValue::String(text) = value else {
                            unreachable!("realm Set entries are strings")
                        };
                        let digest = perry_abi::string_content_hash(text.as_bytes());
                        (perry_abi::set_string_index_hash(digest), slot as u32)
                    }),
                )
                .unwrap();
                let pairs = |i: &perry_abi::OwnedSetIndex| {
                    i.buckets()
                        .iter()
                        .map(|b| (b.hash, b.index))
                        .collect::<Vec<_>>()
                };
                assert_eq!(pairs(&index), pairs(&runtime));
                count += 1;
            }
            assert_eq!(count, 1); // The private iteration Set.
                                  // `process.allowedNodeEnvironmentFlags` and its `node:` alias.
            assert_eq!(custom, 2);
            let ir = module.to_ir();
            assert!(ir.contains("_index = private constant"));
            let context = inkwell::context::Context::create();
            let parsed = crate::inprocess::parse_ir_text(&context, &ir, "realm_sets").unwrap();
            parsed.verify().unwrap();
            // LLVM syntax alone does not prove the ILP32 padding or that the
            // elements relocation addresses the actual inline payload.
            let ilp32 = crate::target_layout::target_is_ilp32(target);
            let data = inkwell::targets::TargetData::create(if ilp32 {
                "e-p:32:32-i64:64"
            } else {
                "e-p:64:64-i64:64"
            });
            for cell in plan
                .cells
                .values()
                .filter(|c| matches!(c.storage, Some(RealmStorageFacts::Set { .. })))
            {
                let name = crate::realm_plan::cell_symbol(&cell.name);
                let ty = parsed
                    .get_global(&name)
                    .unwrap()
                    .get_initializer()
                    .unwrap()
                    .into_struct_value()
                    .get_type();
                assert_eq!(data.get_abi_size(&ty), if ilp32 { 40 } else { 48 });
                assert_eq!(data.offset_of_element(&ty, 6), Some(16)); // elements
                assert_eq!(
                    data.offset_of_element(&ty, 7),
                    Some(if ilp32 { 20 } else { 24 })
                ); // meta
                assert_eq!(
                    data.offset_of_element(&ty, 10),
                    Some(if ilp32 { 32 } else { 40 })
                ); // store
                let store = parsed
                    .get_global(&format!("{name}_store"))
                    .unwrap()
                    .get_initializer()
                    .unwrap()
                    .into_struct_value()
                    .get_type();
                let payload = if ilp32 { 11 } else { 10 };
                let offset = if ilp32 { 40 } else { 56 };
                assert_eq!(data.offset_of_element(&store, payload), Some(offset));
                let count = cell.storage.as_ref().unwrap().values().len() as u64;
                assert_eq!(
                    data.get_abi_size(&store),
                    offset + (if count == 0 { 4 } else { count }) * 8
                );
            }
        }
    }
}
