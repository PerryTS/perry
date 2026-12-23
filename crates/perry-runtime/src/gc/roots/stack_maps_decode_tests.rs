//! Decoder and record-matching tests for `stack_maps.rs`.
//!
//! Its own file for the same reason `stack_maps_unwind_contract.rs` is: the
//! parent is at the 2000-line cap, and a test that cannot be added without
//! deleting production commentary is a test that does not get added.

#[cfg(test)]
mod tests {
    use super::super::decode::FUNCTION_ENTRY_BYTES;
    use super::super::*;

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

    fn push_slots(stream: &mut Vec<u8>, slots: &[(u16, i32)]) {
        let mut last: Option<i32> = None;
        for (reg, offset) in slots {
            let tag = match *reg {
                DWARF_REG_FP_AARCH64 => 0u64,
                DWARF_REG_SP_AARCH64 => 1,
                _ => 2,
            };
            let delta = match last {
                None => *offset,
                Some(previous) => offset.wrapping_sub(previous),
            };
            push_varint(stream, (zigzag(delta) << 2) | tag);
            if tag == 2 {
                push_varint(stream, u64::from(*reg));
            }
            last = Some(*offset);
        }
    }

    /// Build one compact blob, mirroring `perry-codegen/src/gc_map.rs` (v4).
    /// `records` is `(instruction_offset, roots, derived, repeat)` — roots as
    /// `(dwarf_reg, offset)`, derived as `(base_index, dwarf_reg, offset)`;
    /// empty lists with `repeat` set encode the repeat flag.
    #[allow(clippy::type_complexity)]
    fn one_map_with_derived(
        function: u64,
        records: &[(u32, Vec<(u16, i32)>, Vec<(u32, u16, i32)>, bool)],
    ) -> &'static [u8] {
        let mut offsets = Vec::new();
        let mut stream = Vec::new();
        for (instruction_offset, roots, derived, repeat) in records {
            offsets.extend_from_slice(&instruction_offset.to_le_bytes());
            if *repeat {
                push_varint(&mut stream, 1);
                continue;
            }
            let has_derived = u64::from(!derived.is_empty());
            push_varint(
                &mut stream,
                ((roots.len() as u64) << 2) | (has_derived << 1),
            );
            push_slots(&mut stream, roots);
            if !derived.is_empty() {
                push_varint(&mut stream, derived.len() as u64);
                for &(base_index, _, _) in derived {
                    push_varint(&mut stream, u64::from(base_index));
                }
                let slots: Vec<(u16, i32)> =
                    derived.iter().map(|&(_, reg, off)| (reg, off)).collect();
                push_slots(&mut stream, &slots);
            }
        }

        // v9: one entry, its records after it in the same allocation (see
        // `lazy::test_section_at`). Every test here decodes at origin 0 with
        // this entry first, so the function field is the address itself.
        let offsets = offsets
            .chunks(4)
            .map(|word| u32::from_le_bytes(word.try_into().unwrap()))
            .collect();
        super::super::lazy::test_section_at(0, &[(function, 32, offsets, stream)])
    }

    /// The v3-shaped builder every existing test uses: roots only.
    fn one_map(function: u64, records: &[(u32, Vec<(u16, i32)>, bool)]) -> &'static [u8] {
        let with_derived: Vec<(u32, Vec<(u16, i32)>, Vec<(u32, u16, i32)>, bool)> = records
            .iter()
            .map(|(off, roots, repeat)| (*off, roots.clone(), Vec::new(), *repeat))
            .collect();
        one_map_with_derived(function, &with_derived)
    }

    fn simple(function: u64, offset: u32, frame_offset: i32) -> &'static [u8] {
        one_map(function, &[(offset, vec![(29, frame_offset)], false)])
    }

    #[test]
    fn decodes_frame_location() {
        let bytes = simple(0x1000, 0x10, -8);
        let (records, roots, _) = parse_gc_map(&bytes, 0).expect("valid map");
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].pc, 0x1010);
        assert_eq!(records[0].function_address, 0x1000);
        assert_eq!(records[0].stack_size, 32);
        assert_eq!(
            roots,
            vec![StackMapLocation {
                dwarf_reg: 29,
                offset: -8,
            }]
        );
    }

    #[test]
    fn decodes_linker_concatenated_input_sections() {
        // Each entry anchors its function field to ITSELF, so the second
        // entry's field is relative to where it lands in the concatenated
        // section — which is what the linker computes for `.long fn-entry`.
        let bytes = super::super::lazy::test_blob_multi(&[
            (0x1000, 32, vec![(0x10, vec![(29, -8)])]),
            (0x2000, 32, vec![(0x20, vec![(29, -16)])]),
        ]);
        let second = i32::from_le_bytes(bytes[FUNCTION_ENTRY_BYTES..][..4].try_into().unwrap());
        assert_eq!(second as usize, 0x2000 - FUNCTION_ENTRY_BYTES);
        let (records, _, _) = parse_gc_map(bytes, 0).expect("concatenated maps");
        assert_eq!(records.len(), 2);
        assert_eq!(records[0].pc, 0x1010);
        assert_eq!(records[1].pc, 0x2020);
        // And the origin the section is mapped at shifts every entry alike.
        let (moved, _, _) = parse_gc_map(bytes, 0x7000_0000).expect("concatenated maps");
        assert_eq!(moved[0].function_address, 0x7000_1000);
        assert_eq!(moved[1].function_address, 0x7000_2000);
    }

    /// v6 (#11508): a function the linker placed BEFORE the map is a negative
    /// field. Reading it as unsigned would put the function ~4 GiB past the
    /// map, and every lookup for it would miss — roots lost silently.
    #[test]
    #[cfg(target_pointer_width = "64")]
    fn a_function_below_the_map_decodes_from_a_negative_offset() {
        let origin = 0x5555_0000_0000usize;
        let blob = super::super::lazy::test_blob_multi_at(
            origin as u64,
            &[
                ((origin - 0x3000) as u64, 32, vec![(0x10, vec![(29, -8)])]),
                ((origin + 0x40) as u64, 32, vec![(0x10, vec![(29, -16)])]),
            ],
        );
        let (records, _, _) = parse_gc_map(&blob, origin).expect("valid map");
        let starts: Vec<usize> = records.iter().map(|r| r.function_address).collect();
        assert_eq!(starts, [origin - 0x3000, origin + 0x40]);

        let mut functions = Vec::new();
        super::super::lazy::parse_function_table(blob, origin, &mut functions)
            .expect("the lazy table agrees");
        let lazy: Vec<usize> = functions.iter().map(|f| f.address).collect();
        assert_eq!(lazy, starts);
    }

    #[test]
    fn merges_gc_maps_from_separate_loaded_images() {
        let first = simple(0x1000, 0x10, -8);
        let second = simple(0x2000, 0x20, -16);
        let mut records = Vec::new();
        let mut roots = Vec::new();
        let mut derived = Vec::new();
        append_gc_map_section(&mut records, &mut roots, &mut derived, &first, 0)
            .expect("first image map");
        append_gc_map_section(&mut records, &mut roots, &mut derived, &second, 0)
            .expect("second image map");

        assert_eq!(records.len(), 2);
        assert_eq!(roots.len(), 2);
        assert_eq!(records[0].roots_start, 0);
        assert_eq!(records[1].roots_start, 1);
        assert_eq!(roots[records[0].roots_start as usize].offset, -8);
        assert_eq!(roots[records[1].roots_start as usize].offset, -16);
    }

    #[test]
    fn an_older_initializer_finishing_last_cannot_replace_a_newer_snapshot() {
        use std::sync::{mpsc, Arc};

        fn index_for(function: u64) -> StackMapIndex {
            let mut records = Vec::new();
            let mut roots = Vec::new();
            let mut derived = Vec::new();
            append_gc_map_section(
                &mut records,
                &mut roots,
                &mut derived,
                &simple(function, 0x20, -8),
                0,
            )
            .expect("valid test map");
            records.sort_unstable_by_key(|record| record.pc);
            let _ = index_records(records, roots, derived);
            // The published index is the LAZY one; build it the way the
            // collector does, from section bytes.
            super::super::build_index_from_sections_lazy(vec![simple(function, 0x20, -8)])
        }

        fn force_reversed_publication(store: Arc<StackMapIndexStore>, expected_generation: u64) {
            let (older_snapshotted, wait_for_older) = mpsc::channel();
            let (release_older, older_may_finish) = mpsc::channel();
            let older_store = Arc::clone(&store);
            let older = std::thread::spawn(move || {
                older_store.rebuild_with(|| {
                    let stale = index_for(0x1000);
                    older_snapshotted.send(()).expect("announce older snapshot");
                    older_may_finish.recv().expect("release older snapshot");
                    stale
                });
            });

            wait_for_older
                .recv()
                .expect("older initializer took its snapshot");
            let newer_store = Arc::clone(&store);
            let newer = std::thread::spawn(move || {
                newer_store.rebuild_with(|| index_for(0x2000));
            });
            newer.join().expect("newer initializer completed");
            release_older.send(()).expect("resume older initializer");
            older.join().expect("older initializer completed last");

            let published = store.read();
            assert_eq!(published.generation, expected_generation);
            assert_eq!(published.index.functions.len(), 1);
            assert_eq!(published.index.functions[0].address, 0x2000);
        }

        // Cover both races from the review: the newer initializer wins the
        // OnceLock installation while the older one is stalled, and two
        // replacements finish in reverse order after an index already exists.
        force_reversed_publication(Arc::new(StackMapIndexStore::new()), 2);
        let seeded = Arc::new(StackMapIndexStore::new());
        seeded.rebuild_with(|| index_for(0x0800));
        force_reversed_publication(seeded, 3);
    }

    #[test]
    fn reading_an_uninitialized_store_does_not_inspect_loaded_images() {
        let store = StackMapIndexStore::new();
        let published = store.read();

        assert_eq!(published.generation, 0);
        assert!(published.index.functions.is_empty());
        assert_eq!(
            store
                .next_generation
                .load(std::sync::atomic::Ordering::Relaxed),
            0,
            "root scanning must not start a loader snapshot"
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn discovers_a_map_from_a_later_loaded_shared_object() {
        crate::test_support::isolated_test(discovers_later_loaded_map_body);
    }

    #[cfg(target_os = "linux")]
    fn discovers_later_loaded_map_body() {
        use std::ffi::CString;
        use std::fmt::Write as _;
        use std::os::unix::ffi::OsStrExt;
        use std::process::Command;

        struct TempDir(std::path::PathBuf);
        impl Drop for TempDir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }

        // The entry's two offsets (bytes 0..4 and 12..16) are written as
        // label differences here: the assembler and linker fill them in,
        // exactly as they do for a compiled module.
        let map = simple(0, 0x20, -8);
        let records_at = i32::from_le_bytes(map[12..16].try_into().unwrap()) as isize;
        let records_len = u32::from_le_bytes(map[16..20].try_into().unwrap()) as usize;
        // SAFETY: the test section's records follow its entries in one
        // allocation (`lazy::test_section_at`).
        let records =
            unsafe { std::slice::from_raw_parts(map.as_ptr().offset(records_at), records_len) };
        let unique = format!(
            "perry-stack-map-dylib-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        );
        let temp = TempDir(std::env::temp_dir().join(unique));
        std::fs::create_dir(&temp.0).expect("create temporary dylib directory");
        let source = temp.0.join("map.s");
        let library = temp.0.join("libmap.so");
        let byte_line = |range: &[u8]| {
            let mut line = String::from("\t.byte\t");
            for (index, byte) in range.iter().enumerate() {
                if index != 0 {
                    line.push(',');
                }
                write!(line, "0x{byte:02x}").expect("format map byte");
            }
            line.push('\n');
            line
        };
        // v9, in the shape `perry-codegen/src/gc_map.rs` emits for ELF: the
        // entry and its records in read-only sections tied to the function's
        // own section (`SHF_LINK_ORDER`), and the function field as a
        // link-time difference from a LOCAL label at the function's entry.
        // The function itself is exported, i.e. preemptible in this `-shared`
        // link — the case that rules out naming the global symbol.
        let asm = format!(
            "\t.section\t.text.perry_test_anchor,\"ax\",@progbits\n\
             \t.globl\tperry_test_anchor\n\
             \t.type\tperry_test_anchor,%function\n\
             perry_test_anchor:\n\
             .Lperry_test_entry:\n\
             \tret\n\
             \t.section\t.perry_gcrec,\"ao\",@progbits,perry_test_anchor,unique,1\n\
             .Lperry_test_rec:\n\
             {records}\
             \t.section\t.perry_gcmap,\"ao\",@progbits,perry_test_anchor,unique,2\n\
             \t.p2align\t2\n\
             perry_test_map:\n\
             \t.long\t.Lperry_test_entry-perry_test_map\n\
             {middle}\
             \t.long\t.Lperry_test_rec-perry_test_map\n\
             {tail}\
             \t.section\t.note.GNU-stack,\"\",%progbits\n",
            records = byte_line(records),
            middle = byte_line(&map[4..12]),
            tail = byte_line(&map[16..20]),
        );
        std::fs::write(&source, asm).expect("write dylib source");
        let compiler = std::env::var_os("CC").unwrap_or_else(|| "cc".into());
        let output = Command::new(compiler)
            .args(["-shared", "-fPIC", "-o"])
            .arg(&library)
            .arg(&source)
            .output()
            .expect("run C compiler");
        assert!(
            output.status.success(),
            "C compiler failed:\n{}",
            String::from_utf8_lossy(&output.stderr)
        );

        let path = CString::new(library.as_os_str().as_bytes()).expect("NUL-free dylib path");
        let _loader = crate::test_support::loaded_objects_test_lock();
        let handle = unsafe { libc::dlopen(path.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
        assert!(!handle.is_null(), "dlopen failed");

        // The old Linux loader inspected /proc/self/exe alone, so this exact
        // map was invisible even though the generated frame was live in the
        // process. Discovering and decoding it pins both the dl_iterate_phdr
        // image walk and the per-image load-bias calculation.
        let sections = loaded_stack_map_sections().expect("inspect every loaded image");
        assert!(
            sections.iter().any(|section| section.len() >= 20
                && section[4..12] == map[4..12]
                && section[16..20] == map[16..20]),
            "the later-loaded shared object's GC map was not discovered"
        );
        // v6: the decoded address is the section's mapped address plus the
        // linker-resolved offset, so it must be where the loader actually put
        // the function — not a constant baked into the bytes.
        let symbol = CString::new("perry_test_anchor").expect("NUL-free symbol");
        let anchor = unsafe { libc::dlsym(handle, symbol.as_ptr()) } as usize;
        assert_ne!(anchor, 0, "dlsym failed");
        let index = build_stack_map_index();
        assert!(
            index.functions.iter().any(|entry| entry.address == anchor),
            "the later-loaded shared object's GC map did not resolve to {anchor:#x}"
        );
        drop(index);
        drop(sections);
        unsafe { libc::dlclose(handle) };
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn rejects_an_unreadable_loaded_shared_object() {
        // This fixture deliberately poisons the process's loaded-image set.
        // Isolate the writer too, so no sibling stack-map scan can observe it.
        crate::test_support::isolated_test(rejects_unreadable_loaded_object_body);
    }

    #[cfg(target_os = "linux")]
    fn rejects_unreadable_loaded_object_body() {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;
        use std::process::Command;

        struct TempDir(std::path::PathBuf);
        impl Drop for TempDir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }

        let unique = format!(
            "perry-unreadable-dylib-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        );
        let temp = TempDir(std::env::temp_dir().join(unique));
        std::fs::create_dir(&temp.0).expect("create temporary dylib directory");
        let source = temp.0.join("unreadable.c");
        let library = temp.0.join("libunreadable.so");
        std::fs::write(
            &source,
            "int perry_unreadable_anchor(void) { return 8075; }\n",
        )
        .expect("write dylib source");
        let compiler = std::env::var_os("CC").unwrap_or_else(|| "cc".into());
        let output = Command::new(compiler)
            .args(["-shared", "-fPIC", "-o"])
            .arg(&library)
            .arg(&source)
            .output()
            .expect("run C compiler");
        assert!(
            output.status.success(),
            "C compiler failed:\n{}",
            String::from_utf8_lossy(&output.stderr)
        );

        let path = CString::new(library.as_os_str().as_bytes()).expect("NUL-free dylib path");
        let _loader = crate::test_support::loaded_objects_test_lock();
        let handle = unsafe { libc::dlopen(path.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
        assert!(!handle.is_null(), "dlopen failed");
        std::fs::remove_file(&library).expect("unlink loaded dylib");

        let error = loaded_stack_map_sections().expect_err("unreadable image must fail closed");
        assert!(
            error.contains("libunreadable.so"),
            "diagnostic did not identify the unreadable image: {error}"
        );

        unsafe { libc::dlclose(handle) };
    }

    #[test]
    fn repeated_live_sets_share_one_copy() {
        // Three safepoints, the last two repeating the first's live set: the
        // whole point of the format, and the reason the in-memory index does
        // not hold 154k duplicated entries on a real application.
        let bytes = one_map(
            0x1000,
            &[
                (0x10, vec![(29, -8), (29, -16)], false),
                (0x20, vec![], true),
                (0x30, vec![], true),
            ],
        );
        let (records, roots, _) = parse_gc_map(&bytes, 0).expect("valid map");
        assert_eq!(records.len(), 3);
        assert_eq!(roots.len(), 2, "the repeats must not append new roots");
        for record in &records {
            assert_eq!(record.roots_start, 0);
            assert_eq!(record.roots_len, 2);
        }
    }

    #[test]
    fn decodes_derived_interior_slots_with_their_bases() {
        // #7803: a for-of element cursor is a DERIVED pointer — the v3 format
        // collapsed the (base, derived) pair, so the walker chased the
        // interior address as an object start and never rewrote the cursor
        // as base'+delta after a move. v4 keeps the pairing; the repeat flag
        // must carry it too.
        let bytes = one_map_with_derived(
            0x1000,
            &[
                (0x10, vec![(29, -16), (29, -8)], vec![(1, 31, 24)], false),
                (0x20, vec![], vec![], true),
            ],
        );
        let (records, roots, derived) = parse_gc_map(&bytes, 0).expect("valid map");
        assert_eq!(records.len(), 2);
        assert_eq!(roots.len(), 2);
        assert_eq!(
            derived,
            vec![StackMapDerived {
                base_index: 1,
                slot: StackMapLocation {
                    dwarf_reg: 31,
                    offset: 24,
                },
            }]
        );
        for record in &records {
            assert_eq!(record.derived_start, 0);
            assert_eq!(
                record.derived_len, 1,
                "the repeat must carry the derived set"
            );
        }
    }

    #[test]
    fn rejects_a_derived_base_index_out_of_range() {
        // Fail closed, like every other malformed map: a base index past the
        // record's roots would make the walker read a base word from another
        // record's slot.
        let bytes =
            one_map_with_derived(0x1000, &[(0x10, vec![(29, -8)], vec![(1, 31, 24)], false)]);
        assert!(
            parse_gc_map(&bytes, 0).is_none(),
            "base index 1 of 1 roots must not decode"
        );
    }

    #[test]
    fn decodes_negative_and_ascending_root_offsets() {
        let bytes = one_map(0x1000, &[(0, vec![(29, -64), (29, -8), (31, 24)], false)]);
        let (_, roots, _) = parse_gc_map(&bytes, 0).expect("valid map");
        assert_eq!(
            roots,
            vec![
                StackMapLocation {
                    dwarf_reg: 29,
                    offset: -64
                },
                StackMapLocation {
                    dwarf_reg: 29,
                    offset: -8
                },
                StackMapLocation {
                    dwarf_reg: 31,
                    offset: 24
                },
            ]
        );
    }

    #[test]
    fn decodes_an_explicit_base_register() {
        // LLVM uses x19 as a frame base pointer in functions with dynamic
        // stack allocation — 66 root slots in one real module. A single FP/SP
        // bit cannot express that, which is what forced the 2-bit base tag.
        let bytes = one_map(0x1000, &[(0x10, vec![(19, -40), (29, -8)], false)]);
        let (_, roots, _) = parse_gc_map(&bytes, 0).expect("valid map");
        assert_eq!(
            roots,
            vec![
                StackMapLocation {
                    dwarf_reg: 19,
                    offset: -40
                },
                StackMapLocation {
                    dwarf_reg: 29,
                    offset: -8
                },
            ]
        );
    }

    /// x19 is a real base: LLVM uses it as a frame base pointer in functions
    /// with dynamic stack allocation. The format must carry it, and on aarch64
    /// the fast walk must still be willing to resolve the record.
    #[test]
    fn an_x19_base_round_trips_and_stays_fast_walkable() {
        let blob = super::super::lazy::test_blob(0x1000, 64, &[(0x10, vec![(19, -40)])]);
        let index = super::super::build_index_from_sections_lazy(vec![blob]);
        let matched = index.match_records(0x1010).expect("the record matches");
        let decoded = index.materialise(Some(&matched));
        assert_eq!(decoded.len(), 1);
        assert_eq!(decoded[0].1.len(), 1);
        assert_eq!(decoded[0].1[0].dwarf_reg, 19);
        assert_eq!(decoded[0].1[0].offset, -40);
        #[cfg(target_arch = "aarch64")]
        {
            let mut records = index.matched(&matched);
            let record = records.next().expect("one record");
            let registers =
                super::super::record_slot_registers(&record).expect("well-formed stream");
            assert!(
                registers.chain_walkable,
                "x19 is chain-walkable (== body SP)"
            );
            assert!(registers.uses_x19);
        }
    }

    /// Any OTHER base register the x29 chain cannot derive from the frame, so
    /// such a record must send the walk to the platform unwinder.
    ///
    /// v4 answered this once for the whole image; it is now answered per
    /// record, which is strictly narrower — one exotic function no longer
    /// disables the fast walk everywhere — and fails closed the same way.
    #[test]
    fn an_unsupported_base_register_is_not_fast_walkable() {
        let blob = super::super::lazy::test_blob(0x1000, 64, &[(0x10, vec![(5, -40)])]);
        let index = super::super::build_index_from_sections_lazy(vec![blob]);
        let matched = index.match_records(0x1010).expect("the record matches");
        let decoded = index.materialise(Some(&matched));
        assert_eq!(decoded[0].1[0].dwarf_reg, 5);
        #[cfg(target_arch = "aarch64")]
        {
            let mut records = index.matched(&matched);
            let record = records.next().expect("one record");
            let registers =
                super::super::record_slot_registers(&record).expect("well-formed stream");
            assert!(
                !registers.chain_walkable,
                "a base outside FP/SP/x19 must send this frame to the unwinder"
            );
        }
    }

    /// A copy of a test section's entries, for tests that corrupt one: the
    /// copy's records offsets are rebased so they still name the original
    /// records.
    fn corruptible(section: &'static [u8]) -> &'static mut [u8] {
        let copy: &'static mut [u8] = Box::leak(section.to_vec().into_boxed_slice());
        let shift = copy.as_ptr() as isize - section.as_ptr() as isize;
        for at in (0..copy.len()).step_by(FUNCTION_ENTRY_BYTES) {
            let old = i32::from_le_bytes(copy[at + 12..at + 16].try_into().unwrap());
            let new = i32::try_from(old as isize - shift).expect("test allocations are close");
            copy[at + 12..at + 16].copy_from_slice(&new.to_le_bytes());
        }
        copy
    }

    #[test]
    fn a_rebased_copy_still_decodes() {
        // The negative control for every corruption below.
        let bytes = corruptible(simple(0x1000, 0x10, -8));
        let (records, _, _) = parse_gc_map(bytes, 0).expect("the copy decodes");
        assert_eq!(records[0].pc, 0x1010);
    }

    #[test]
    fn rejects_truncated_or_wrong_version_sections() {
        assert!(parse_gc_map(&[], 0).unwrap().0.is_empty());
        let bytes = corruptible(simple(0x1000, 0x10, -8));
        bytes[11] = GC_MAP_VERSION + 1;
        assert!(
            parse_gc_map(bytes, 0).is_none(),
            "an unknown version must not be guessed at"
        );
        let bytes = corruptible(simple(0x1000, 0x10, -8));
        bytes[11] = 8;
        assert!(parse_gc_map(bytes, 0).is_none(), "a v8 entry is refused");
        let mut functions = Vec::new();
        assert!(super::super::lazy::parse_function_table(bytes, 0, &mut functions).is_none());
        // A section cut inside an entry must fail rather than read on.
        let bytes = simple(0x1000, 0x10, -8);
        assert!(parse_gc_map(&bytes[..FUNCTION_ENTRY_BYTES - 4], 0).is_none());
    }

    /// Linkers may pad between input sections; a zero slot is padding, not a
    /// function, and the entries around it still decode.
    #[test]
    fn zero_padding_between_entries_is_skipped() {
        let one = simple(0x1000, 0x10, -8);
        let padded: &'static mut [u8] =
            Box::leak(vec![0u8; 2 * FUNCTION_ENTRY_BYTES].into_boxed_slice());
        padded[FUNCTION_ENTRY_BYTES..].copy_from_slice(one);
        let shift =
            padded.as_ptr() as isize + FUNCTION_ENTRY_BYTES as isize - one.as_ptr() as isize;
        let at = FUNCTION_ENTRY_BYTES;
        let old = i32::from_le_bytes(padded[at + 12..at + 16].try_into().unwrap());
        padded[at + 12..at + 16]
            .copy_from_slice(&i32::try_from(old as isize - shift).unwrap().to_le_bytes());
        let old = i32::from_le_bytes(padded[at..at + 4].try_into().unwrap());
        padded[at..at + 4].copy_from_slice(&(old - FUNCTION_ENTRY_BYTES as i32).to_le_bytes());
        let (records, _, _) = parse_gc_map(padded, 0).expect("padding is skipped");
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].pc, 0x1010);
    }

    /// The record count sizes the fixed-width offset array; a blob too short
    /// for it must not be rounded down, or every later varint is decoded from
    /// the wrong offset.
    #[test]
    fn rejects_a_record_count_the_blob_cannot_hold() {
        let bytes = corruptible(simple(0x1000, 0x10, -8));
        bytes[16..20].copy_from_slice(&3u32.to_le_bytes());
        assert!(parse_gc_map(bytes, 0).is_none());
        let mut functions = Vec::new();
        assert!(super::super::lazy::parse_function_table(bytes, 0, &mut functions).is_none());
    }

    /// A safepoint at the end of A must not be matched for an `ip` early in B
    /// just because it is close: the walker would use A's frame offsets
    /// against B's frame and rewrite unrelated words.
    #[test]
    fn rejects_a_record_from_an_adjacent_function() {
        let blob = super::super::lazy::test_blob_multi(&[
            (0x1000, 32, vec![(0xffc, vec![(29, -8)])]),
            (0x2000, 32, vec![(0x40, vec![(29, -8)])]),
        ]);
        let index = super::super::build_index_from_sections_lazy(vec![blob]);
        // 0x2004 is 8 bytes past A's last safepoint but lives in B.
        assert!(
            index.match_records(0x2004).is_none(),
            "a record from the previous function must not match"
        );
        // Close to a record of its own function is not a match either: that
        // record describes another call.
        for ip in [0x2038usize, 0x203f, 0x2041, 0x2048] {
            assert!(index.match_records(ip).is_none(), "ip {ip:#x}");
        }
        let matched = index.match_records(0x2040).expect("the record's own pc");
        assert_eq!(index.materialise(Some(&matched)).len(), 1);
        // Below every mapped function there is nothing to match.
        assert!(index.match_records(0x800).is_none());
    }

    /// A function without records is absent from the map, so an `ip` in it is
    /// looked up in the mapped function before it. That function's last call
    /// does not return, so its record sits at its end address, the unmapped
    /// function's first byte. A wrapper's first call returns 9 bytes in on
    /// x86-64 (`push rbp; mov rbp, rsp; call`) and 12 on aarch64 (`stp; mov;
    /// bl`): a different call, and no record. Both indexes answer the same.
    #[test]
    fn a_function_without_records_borrows_none_from_the_one_before_it() {
        let blob = super::super::lazy::test_blob_multi(&[
            (0x1000, 32, vec![(0x100, vec![(29, -8)])]),
            (0x2000, 32, vec![(0x40, vec![(29, -8)])]),
        ]);
        let index = super::super::build_index_from_sections(
            vec![blob],
            &[0],
            super::super::IndexMode::CrossCheck,
        );
        // The mapped function's own trailing call still has its record.
        assert!(index.match_records(0x1100).is_some());
        for ip in [0x1109usize, 0x110c] {
            assert!(
                index.match_records(ip).is_none(),
                "ip {ip:#x} is a call of the unmapped function"
            );
        }
    }

    /// TWO function-table entries can carry the SAME relocated address — one
    /// symbol emitted by more than one object file, or code the linker folded
    /// — and each brings its own records. The lookup must resolve the whole
    /// run of equal addresses: taking only one would drop the other's roots
    /// silently, which is the failure this file exists to prevent.
    ///
    /// Not "not present in claude-code": the next bundle is not claude-code.
    #[test]
    fn duplicate_function_addresses_contribute_all_of_their_roots() {
        let blob = super::super::lazy::test_blob_multi(&[
            (0x3000, 32, vec![(0x10, vec![(29, -8)])]),
            (0x3000, 32, vec![(0x10, vec![(29, -16)])]),
        ]);
        let index = super::super::build_index_from_sections_lazy(vec![blob]);
        let matched = index.match_records(0x3010).expect("both entries match");
        let mut offsets: Vec<i32> = index
            .materialise(Some(&matched))
            .into_iter()
            .flat_map(|(_, roots, _)| roots.into_iter().map(|slot| slot.offset))
            .collect();
        offsets.sort_unstable();
        assert_eq!(
            offsets,
            vec![-16, -8],
            "both entries at this address must contribute their roots"
        );
    }

    /// A function with no records must not enter the table.
    ///
    /// It would sit between two real functions and shadow the containing one
    /// for every `ip` inside it — an EMPTY live set for a frame that has
    /// roots, which is exactly "the collector finds no roots and frees live
    /// objects". v4 derived its function list from records and so excluded
    /// these by construction; the lazy table has to exclude them on purpose.
    #[test]
    fn a_function_with_no_records_does_not_shadow_the_one_before_it() {
        let blob = super::super::lazy::test_blob_multi(&[
            (0x4000, 32, vec![(0x100, vec![(29, -8)])]),
            (0x4080, 32, Vec::new()),
        ]);
        let index = super::super::build_index_from_sections_lazy(vec![blob]);
        assert_eq!(
            index.functions.len(),
            1,
            "a record-less function must not enter the table"
        );
        let matched = index
            .match_records(0x4100)
            .expect("the ip still resolves to the function that has records");
        assert_eq!(index.materialise(Some(&matched))[0].1[0].offset, -8);
    }

    /// The per-function decode must reproduce the whole-section decode, for
    /// every function and every record — the property the whole v5 format
    /// change rests on. Checked here on a multi-function blob whose repeat
    /// flags and multi-root records make the stream positions non-trivial.
    #[test]
    fn the_lazy_index_and_the_whole_section_index_agree() {
        let blob = super::super::lazy::test_blob_multi(&[
            (
                0x5000,
                48,
                vec![
                    (0x08, vec![(29, -8), (31, 16)]),
                    (0x18, vec![(29, -8), (31, 16)]),
                    (0x28, vec![(19, -24)]),
                ],
            ),
            (0x6000, 64, vec![(0x08, vec![(31, 8), (31, 24), (29, -40)])]),
            (0x7000, 16, vec![(0x05, Vec::new())]),
        ]);
        let leaked: &'static [u8] = blob;
        let index = super::super::build_index_from_sections_lazy(vec![leaked]);
        let (records, roots, derived) = parse_gc_map(leaked, 0).expect("the eager parse succeeds");
        let eager = super::super::index_records(records, roots, derived);
        for record in &eager.records {
            let matched = index
                .match_records(record.pc)
                .expect("every eager record is reachable through the lazy index");
            let lazy: Vec<StackMapLocation> = index
                .materialise(Some(&matched))
                .into_iter()
                .flat_map(|(_, roots, _)| roots)
                .collect();
            assert_eq!(
                lazy,
                eager.locations(record).to_vec(),
                "pc {:#x} decodes differently through the two indexes",
                record.pc
            );
        }
        assert_eq!(eager.records.len(), 5);
    }

    /// v9: a function's blob is exactly its offsets and its own stream. A
    /// length that runs past the stream (into whatever follows) or stops
    /// inside it describes another layout; the eager parse refuses both.
    #[test]
    fn rejects_a_records_length_that_does_not_end_the_stream() {
        let good = super::super::lazy::test_blob_multi(&[
            (0x1000, 32, vec![(0x00, vec![(29, -8)])]),
            (0x2000, 32, vec![(0x00, vec![(29, -8)])]),
        ]);
        assert!(
            parse_gc_map(good, 0).is_some(),
            "the unmodified section must parse"
        );
        let len = u32::from_le_bytes(good[16..20].try_into().unwrap());
        for wrong in [len + 1, len - 1] {
            let bytes = corruptible(good);
            bytes[16..20].copy_from_slice(&wrong.to_le_bytes());
            assert!(
                parse_gc_map(bytes, 0).is_none(),
                "records_len {wrong} (true {len})"
            );
        }
    }

    /// A records blob that overlaps the entries is an entry that lies about
    /// where its records are; both decoders refuse it.
    #[test]
    fn rejects_records_that_overlap_the_entries() {
        let bytes = corruptible(simple(0x1000, 0x10, -8));
        bytes[12..16].copy_from_slice(&8i32.to_le_bytes());
        assert!(parse_gc_map(bytes, 0).is_none());
        assert!(super::super::lazy::parse_function_table(bytes, 0, &mut Vec::new()).is_none());
    }

    /// v9: the lazy build reads entries and nothing else. Records that live
    /// outside the section slice the index was built from — as the compiler
    /// emits them, in a section of their own — are found through the entry's
    /// self-relative offset (`test_section_at` returns only the entries).
    #[test]
    fn records_outside_the_entry_section_are_found_by_offset() {
        let section =
            super::super::lazy::test_blob_multi(&[(0x1000, 32, vec![(0x10, vec![(29, -8)])])]);
        assert_eq!(section.len(), FUNCTION_ENTRY_BYTES);
        let index = super::super::build_index_from_sections_lazy(vec![section]);
        let matched = index.match_records(0x1010).expect("the record is found");
        let roots: Vec<_> = index
            .materialise(Some(&matched))
            .into_iter()
            .flat_map(|(_, r, _)| r)
            .collect();
        assert_eq!(
            roots,
            vec![StackMapLocation {
                dwarf_reg: 29,
                offset: -8
            }]
        );
    }
}

#[cfg(all(test, target_arch = "aarch64"))]
mod fp_offset_trailing_sub_tests {
    use super::super::fp_to_sp_offset;

    /// Assemble a prologue into executable-ish memory and decode it. The
    /// decoder only reads words, so a plain aligned buffer is enough.
    fn decode(words: &[u32]) -> Option<usize> {
        let buf = words.to_vec().into_boxed_slice();
        let addr = buf.as_ptr() as usize;
        let out = fp_to_sp_offset(addr);
        drop(buf);
        out
    }

    const ADD_X29_SP_0X90: u32 = 0x9102_43FD; // add x29, sp, #0x90
    const SUB_SP_SP_0X170: u32 = 0xD105_C3FF; // sub sp, sp, #0x170
    const RET: u32 = 0xD65F_03C0;
    const NOP: u32 = 0xD503_201F;

    // The three prologue words #7394 was measured on, read out of
    // `perry_fn_test_gap_gc_call_argument_rooting_ts__run` at +0x20:
    //
    //     9101c3fd   add x29, sp, #0x70
    //     d14007ff   sub sp, sp, #0x1, lsl #12
    //     d12103ff   sub sp, sp, #0x840
    const ADD_X29_SP_0X70: u32 = 0x9101_C3FD;
    const SUB_SP_SP_1_LSL12: u32 = 0xD140_07FF;
    const SUB_SP_SP_0X840: u32 = 0xD121_03FF;
    const ADD_X29_SP_2_LSL12: u32 = 0x9140_0BFD; // add x29, sp, #0x2, lsl #12

    /// #7328: `add x29, sp, #imm` is not always the last stack adjustment.
    /// LLVM emits a further `sub sp, sp, #N` after establishing the frame
    /// pointer, and reading only the `add` left the fast walker N bytes high
    /// on every slot in that frame — a silent wrong answer, since the walker
    /// then enumerated addresses the collector treated as roots.
    #[test]
    fn a_sub_after_the_fp_setup_is_included() {
        assert_eq!(
            decode(&[ADD_X29_SP_0X90, SUB_SP_SP_0X170, NOP, RET]),
            Some(0x90 + 0x170),
            "the trailing `sub sp, sp, #0x170` must be added to the fp offset"
        );
    }

    /// The common shape — fp established last — must be unchanged.
    #[test]
    fn a_prologue_with_no_trailing_sub_is_unchanged() {
        assert_eq!(decode(&[ADD_X29_SP_0X90, NOP, RET]), Some(0x90));
    }

    /// Only a contiguous run of `sub sp` immediately after the `add` counts.
    /// A later `sub sp` is a body operation (dynamic alloca, call-argument
    /// area) already accounted for by the stack map's own slot offsets.
    #[test]
    fn a_sub_after_the_prologue_run_is_not_counted() {
        assert_eq!(
            decode(&[ADD_X29_SP_0X90, NOP, SUB_SP_SP_0X170, RET]),
            Some(0x90),
            "a `sub sp` separated from the prologue run must not be folded in"
        );
    }

    /// A leaf that never sets up fp still fails closed, so the caller falls
    /// back to the platform unwinder rather than inventing an offset.
    #[test]
    fn a_leaf_without_fp_setup_still_fails_closed() {
        assert_eq!(decode(&[NOP, RET]), None);
    }

    /// #7394: a trailing `sub sp, sp, #imm, lsl #12` must contribute
    /// `imm << 12`. #7328's decoder masked the `sh` bit into the opcode
    /// comparison, so a shifted `sub` did not match at all.
    #[test]
    fn a_shifted_trailing_sub_is_included() {
        assert_eq!(
            decode(&[ADD_X29_SP_0X70, SUB_SP_SP_1_LSL12, NOP, RET]),
            Some(0x70 + 0x1000),
            "`sub sp, sp, #0x1, lsl #12` must contribute 4096, not 1"
        );
    }

    /// The measured shape. The shifted `sub` is not the last one, so failing
    /// to match it also **ended the accumulation run** and dropped the
    /// `sub sp, sp, #0x840` behind it: the decoder reported 0x70 for a frame
    /// whose body SP is 0x18B0 below the frame pointer, and the walker
    /// enumerated — and the collector wrote through — addresses 6208 bytes
    /// off. That is CLAUDE.md's fourth gate-failure mode: a live walker
    /// visiting the wrong stack.
    #[test]
    fn a_shifted_sub_does_not_end_the_accumulation_run() {
        assert_eq!(
            decode(&[
                ADD_X29_SP_0X70,
                SUB_SP_SP_1_LSL12,
                SUB_SP_SP_0X840,
                NOP,
                RET
            ]),
            Some(0x70 + 0x1000 + 0x840),
            "every `sub sp` in the contiguous prologue run must be folded in"
        );
    }

    /// The `sh` bit is decoded on the `add` that establishes the frame
    /// pointer too — the same masking bug applied there, where it would have
    /// made the decoder skip the fp setup entirely and report a later
    /// instruction's offset (or `None`).
    #[test]
    fn a_shifted_fp_setup_is_decoded() {
        assert_eq!(
            decode(&[ADD_X29_SP_2_LSL12, NOP, RET]),
            Some(0x2000),
            "`add x29, sp, #0x2, lsl #12` establishes fp 8192 above sp"
        );
    }
}

/// #7984: the prologue shape LLVM emits when SVE is on.
///
/// Every word here was read out of a real aarch64-Linux binary with
/// `objdump -d` — `benchmarks/gc_ratchet/probes/01_nursery_churn.ts` built by
/// this compiler with `PERRY_TARGET_CPU=neoverse-n2`, function `main`, which is
/// the module body and carries 100 stack-map records. The same probe built
/// `-mcpu=neoverse-n1` produces neither the interleaved stores nor the `addvl`,
/// which is why this was an ARM-Linux-runner-only failure.
#[cfg(all(test, target_arch = "aarch64"))]
mod sve_prologue_tests {
    use super::super::fp_to_sp_offset;

    fn decode(words: &[u32]) -> Option<usize> {
        let buf = words.to_vec().into_boxed_slice();
        let out = fp_to_sp_offset(buf.as_ptr() as usize);
        drop(buf);
        out
    }

    /// What `addvl sp, sp, #-2` costs on THIS host, and `None` where the
    /// vector length cannot be read — which is every core without SVE,
    /// including all Apple ones. Deriving the expectation instead of writing a
    /// constant is what makes these tests pin the SCALING rather than one
    /// machine's answer.
    fn two_vector_lengths() -> Option<usize> {
        super::super::sve_vector_length_bytes().map(|vl| 2 * vl)
    }

    //     124790: str   d10, [sp, #-128]!
    //     124794: stp   d9, d8, [sp, #16]
    //     124798: stp   x29, x30, [sp, #32]
    //     12479c: add   x29, sp, #0x20
    //     1247a0: stp   x28, x27, [sp, #48]
    //     1247a4: stp   x26, x25, [sp, #64]
    //     1247a8: stp   x24, x23, [sp, #80]
    //     1247ac: stp   x22, x21, [sp, #96]
    //     1247b0: stp   x20, x19, [sp, #112]
    //     1247b4: sub   sp, sp, #0x50
    //     1247b8: addvl sp, sp, #-2
    //     1247bc: bl    js_inline_arena_state
    const STR_D10_SP_M128_PRE: u32 = 0xFC18_0FEA;
    const STP_D9_D8_SP_16: u32 = 0x6D01_23E9;
    const STP_X29_X30_SP_32: u32 = 0xA902_7BFD;
    const ADD_X29_SP_0X20: u32 = 0x9100_83FD;
    const STP_X28_X27_SP_48: u32 = 0xA903_6FFC;
    const STP_X26_X25_SP_64: u32 = 0xA904_67FA;
    const STP_X24_X23_SP_80: u32 = 0xA905_5FF8;
    const STP_X22_X21_SP_96: u32 = 0xA906_57F6;
    const STP_X20_X19_SP_112: u32 = 0xA907_4FF4;
    const SUB_SP_SP_0X50: u32 = 0xD101_43FF;
    const ADDVL_SP_SP_M2: u32 = 0x043F_57DF;
    const BL: u32 = 0x9418_FFE3;

    /// A callee-save store does not move sp, so it cannot end the prologue's
    /// run of stack adjustments.
    ///
    /// Stopping at the first `stp` after the frame-pointer setup would decode this frame
    /// as 0x20 when its body SP is 0x50 further down (#7984).
    #[test]
    fn callee_save_stores_do_not_end_the_stack_adjustment_run() {
        assert_eq!(
            decode(&[
                STR_D10_SP_M128_PRE,
                STP_D9_D8_SP_16,
                STP_X29_X30_SP_32,
                ADD_X29_SP_0X20,
                STP_X28_X27_SP_48,
                STP_X26_X25_SP_64,
                STP_X24_X23_SP_80,
                STP_X22_X21_SP_96,
                STP_X20_X19_SP_112,
                SUB_SP_SP_0X50,
                BL,
            ]),
            Some(0x20 + 0x50),
            "the `sub sp, sp, #0x50` behind five callee-save pairs must still \
             be folded into the frame base"
        );
    }

    /// An SVE stack adjustment is in units of the runtime vector length, so
    /// there is no correct byte count to return. Fail closed and let the
    /// platform unwinder — which reads DWARF CFI, and needs no VG for an
    /// fp-based frame — answer for this frame.
    ///
    /// Returning the un-scaled value instead is #7984: `main` decoded as 0x20
    /// against a real `x29 - body_sp` of 0x90, and `PERRY_STACKMAP_WALKER=verify`
    /// caught the fp-chain walker and the unwinder 96 bytes apart on
    /// `ubuntu-24.04-arm`.
    #[test]
    fn an_sve_stack_adjustment_is_scaled_by_the_vector_length_or_fails_closed() {
        assert_eq!(
            decode(&[
                ADD_X29_SP_0X20,
                STP_X28_X27_SP_48,
                SUB_SP_SP_0X50,
                ADDVL_SP_SP_M2,
                BL,
            ]),
            two_vector_lengths().map(|bytes| 0x20 + 0x50 + bytes),
            "`addvl sp, sp, #-2` allocates two vector lengths; where the \
             length cannot be read the whole decode must fail so the frame \
             goes to the unwinder, never report the 0x70 it could read"
        );
    }

    /// The multiplier is read from the instruction and the unit from the
    /// kernel, so the two must be pinned separately — a decoder that ignored
    /// `imm6` would still pass the test above on a host with VL = 16 and one
    /// `addvl`.
    #[test]
    fn the_sve_multiplier_comes_from_the_instruction() {
        let Some(vl) = super::super::sve_vector_length_bytes() else {
            return; // no SVE on this host; the fail-closed arm covers it
        };
        assert_eq!(
            super::super::sve_sp_allocation_bytes(ADDVL_SP_SP_M2),
            Some(2 * vl)
        );
        // `addvl sp, sp, #-1`: imm6 = -1 in bits [10:5].
        let addvl_m1 = (ADDVL_SP_SP_M2 & !(0x3F << 5)) | (0x3F << 5);
        assert_eq!(super::super::sve_sp_allocation_bytes(addvl_m1), Some(vl));
        // A POSITIVE multiplier is a deallocation, not a prologue allocation.
        let addvl_p2 = (ADDVL_SP_SP_M2 & !(0x3F << 5)) | (2 << 5);
        assert_eq!(super::super::sve_sp_allocation_bytes(addvl_p2), None);
    }

    /// The whole measured prologue, verbatim: the two defects compose, and the
    /// answer is still `None` rather than a partially-correct number.
    #[test]
    fn the_measured_neoverse_n2_prologue_decodes_or_fails_closed() {
        assert_eq!(
            decode(&[
                STR_D10_SP_M128_PRE,
                STP_D9_D8_SP_16,
                STP_X29_X30_SP_32,
                ADD_X29_SP_0X20,
                STP_X28_X27_SP_48,
                STP_X26_X25_SP_64,
                STP_X24_X23_SP_80,
                STP_X22_X21_SP_96,
                STP_X20_X19_SP_112,
                SUB_SP_SP_0X50,
                ADDVL_SP_SP_M2,
                BL,
            ]),
            two_vector_lengths().map(|bytes| 0x20 + 0x50 + bytes),
            "the whole measured prologue: 0x20 from the `add`, 0x50 from the \
             `sub` behind five callee-save pairs, and two vector lengths"
        );
    }

    /// `addvl` into a scratch register is not a stack adjustment and must not
    /// disable the frame. LLVM emits `addvl x8, sp, #2` all over an SVE
    /// function body to address spill slots; only a write to SP moves the
    /// frame. (`043f57df` is `addvl sp,…`; clearing the destination field to
    /// x8 gives the body form.)
    #[test]
    fn addvl_into_a_scratch_register_is_not_a_stack_adjustment() {
        let addvl_x8 = (ADDVL_SP_SP_M2 & !0x1F) | 8;
        assert_eq!(
            decode(&[ADD_X29_SP_0X20, SUB_SP_SP_0X50, addvl_x8, BL]),
            Some(0x20 + 0x50),
            "only `addvl` writing SP is undecodable; one writing x8 is a body \
             address computation"
        );
    }
}

/// The cross-check must be able to FAIL.
///
/// `PERRY_GC_STACK_MAP_CROSSCHECK=1` is the safety net under the whole v5
/// change: it builds the whole-section index alongside the lazy one and
/// asserts, for every frame the collector walks, that they name the same
/// roots. A net that only ever agrees with itself is CLAUDE.md's fourth
/// gate-failure mode — the gate runs, its subject never did — so plant the
/// exact fault it exists to catch and assert it aborts.
///
/// Planted here rather than only in a live binary because a live probe depends
/// on which frames happen to carry records: a first attempt at this used a
/// small program whose ten walked frames turned out to carry none, and the
/// deliberately corrupted index passed. That is precisely the shape of a test
/// that cannot fail.
#[cfg(test)]
mod cross_check_tests {
    use super::super::{
        build_index_from_sections, lazy, IndexMode, StackMapIndex, StackMapLocation,
    };

    fn two_function_index() -> StackMapIndex {
        let blob = lazy::test_blob_multi(&[
            (0x1000, 32, vec![(0x10, vec![(29, -8)])]),
            (0x2000, 48, vec![(0x10, vec![(31, 40), (31, 56)])]),
        ]);
        build_index_from_sections(vec![blob], &[0], IndexMode::CrossCheck)
    }

    /// The oracle agrees with the lazy index on an unmodified map — otherwise
    /// the failing case below would prove nothing.
    #[test]
    fn an_unmodified_index_cross_checks_clean() {
        let index = two_function_index();
        for ip in [0x1010usize, 0x2010] {
            let matched = index.match_records(ip);
            assert!(matched.is_some(), "ip {ip:#x} must match a record");
            index.cross_check(ip, matched.as_ref());
        }
    }

    /// A per-function stream offset pointing at another function's records:
    /// the map still decodes, the roots are simply the wrong ones. This is the
    /// failure the whole v5 format change could introduce, and the one thing
    /// standing between it and a silently-freed live object.
    #[test]
    #[should_panic(expected = "disagrees with the whole-section index")]
    fn a_stream_offset_naming_another_functions_records_is_caught() {
        let mut index = two_function_index();
        let first = index.functions[0];
        index.functions[1].records = first.records;
        index.functions[1].records_len = first.records_len;
        let matched = index.match_records(0x2010);
        index.cross_check(0x2010, matched.as_ref());
    }

    /// The same fault the other way round, so the check is not merely
    /// sensitive to one direction of the swap.
    #[test]
    #[should_panic(expected = "disagrees with the whole-section index")]
    fn the_reverse_swap_is_caught_too() {
        let mut index = two_function_index();
        let second = index.functions[1];
        index.functions[0].records = second.records;
        index.functions[0].records_len = second.records_len;
        let matched = index.match_records(0x1010);
        index.cross_check(0x1010, matched.as_ref());
    }

    /// A function that ends in a call which does not return (a throw, the
    /// stack-limit check's slow path) has a record whose pc is its return
    /// address: the NEXT function's first byte. Seen in a live binary (the
    /// merged-root fixture): A at 0xa9d250 ends with a call returning to
    /// 0xa9d907, B's start. The whole-section index started B's run at A's
    /// trailing record and found nothing for every ip in B; the lazy index
    /// attributed A's trailing frame to B.
    ///
    /// Here B has a record 8 bytes in. A
    /// lookup of A's trailing return address by "the function containing ip"
    /// gets B's live set — B's slots read and rewritten in A's frame.
    fn trailing_call_index() -> StackMapIndex {
        let blob = lazy::test_blob_multi(&[
            (
                0x1000,
                32,
                vec![(0x10, vec![(29, -8)]), (0x100, vec![(29, -16)])],
            ),
            (
                0x1100,
                48,
                vec![(0x08, vec![(31, 40)]), (0x80, vec![(31, 56)])],
            ),
        ]);
        build_index_from_sections(vec![blob], &[0], IndexMode::CrossCheck)
    }

    /// The trailing call's return address is A's frame, with A's roots.
    #[test]
    fn a_trailing_calls_return_address_is_the_ending_functions_frame() {
        let index = trailing_call_index();
        let matched = index.match_records(0x1100).expect("A's trailing record");
        assert_eq!(
            index.materialise(Some(&matched)),
            vec![(
                0x1000,
                vec![StackMapLocation {
                    dwarf_reg: 29,
                    offset: -16
                }],
                Vec::new()
            )]
        );
        let matched = index.match_records(0x1108).expect("B's first record");
        assert_eq!(
            index.materialise(Some(&matched)),
            vec![(
                0x1100,
                vec![StackMapLocation {
                    dwarf_reg: 31,
                    offset: 40
                }],
                Vec::new()
            )]
        );
    }

    /// Both indexes agree at every record pc of both functions, including B's
    /// records after A's trailing one (the shape the live abort was at).
    #[test]
    fn the_indexes_agree_around_a_trailing_call() {
        let index = trailing_call_index();
        for ip in [0x1010usize, 0x1100, 0x1108, 0x1180] {
            let matched = index.match_records(ip);
            assert!(matched.is_some(), "ip {ip:#x} must match a record");
            index.cross_check(ip, matched.as_ref());
        }
    }
}
