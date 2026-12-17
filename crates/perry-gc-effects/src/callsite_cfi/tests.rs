use super::*;
use object::{
    write::{Object as Writer, Relocation},
    Architecture, BinaryFormat, Endianness, RelocationFlags, SectionKind,
};

// One section, distinct function addends. The immediate in the leaf looks
// like a call. The other range ends with a call whose return PC is pc_end.
fn fixture(code: &[u8], ops: &[u8]) -> Vec<u8> {
    patched_fixture(code, ops, &[])
}

// `relocs`: (offset in `code`, type), against an undefined function, or the
// code section itself for a PC32.
fn patched_fixture(code: &[u8], ops: &[u8], relocs: &[(u64, elf::RelocationType)]) -> Vec<u8> {
    let mut obj = Writer::new(BinaryFormat::Elf, Architecture::X86_64, Endianness::Little);
    let text = obj.add_section(vec![], b".text".to_vec(), SectionKind::Text);
    let frames = obj.add_section(vec![], b".eh_frame".to_vec(), SectionKind::ReadOnlyData);
    let symbol = obj.section_symbol(text);
    let leaf = [0xb8, 0xe8, 0, 0, 0, 0xc3];
    let mut bytes = vec![
        20, 0, 0, 0, 0, 0, 0, 0, 1, b'z', b'R', 0, 1, 0x78, 16, 1, 0x1b, 0x0c, 7, 8, 0x90, 1, 0, 0,
    ];
    for (body, program) in [(&leaf[..], &[][..]), (code, ops)] {
        let start = bytes.len();
        let addend = obj.append_section_data(text, body, 1);
        bytes.extend([0; 4]);
        bytes.extend(((start + 4) as u32).to_le_bytes());
        bytes.extend([0; 4]);
        bytes.extend((body.len() as u32).to_le_bytes());
        bytes.push(0);
        bytes.extend(program);
        bytes.resize(bytes.len().next_multiple_of(8), 0);
        let len = (bytes.len() - start - 4) as u32;
        bytes[start..start + 4].copy_from_slice(&len.to_le_bytes());
        obj.add_relocation(
            frames,
            Relocation {
                offset: (start + 8) as u64,
                symbol,
                addend: addend as i64,
                flags: RelocationFlags::Elf {
                    r_type: elf::R_X86_64_PC32,
                },
            },
        )
        .unwrap();
    }
    obj.append_section_data(frames, &bytes, 8);
    let callee = obj.add_symbol(object::write::Symbol {
        name: b"callee".to_vec(),
        value: 0,
        size: 0,
        kind: object::SymbolKind::Text,
        scope: object::SymbolScope::Dynamic,
        weak: false,
        section: object::write::SymbolSection::Undefined,
        flags: object::SymbolFlags::None,
    });
    for &(at, r_type) in relocs {
        obj.add_relocation(
            text,
            Relocation {
                offset: leaf.len() as u64 + at,
                symbol: if r_type == elf::R_X86_64_PC32 {
                    symbol
                } else {
                    callee
                },
                addend: -4,
                flags: RelocationFlags::Elf { r_type },
            },
        )
        .unwrap();
    }
    obj.write().unwrap()
}

/// The second FDE's instructions, or `None` when it was dropped, and what
/// kept original records.
fn second_fde(mut obj: Vec<u8>) -> (Option<Vec<u8>>, Kept) {
    let mut kept = Kept::default();
    assert!(compact_counted(&mut obj, &mut kept), "the leaf goes");
    let file = File::parse(&*obj).unwrap();
    let frame = file.section_by_name(".eh_frame").unwrap();
    let data = frame.data().unwrap();
    ((data.len() > 24).then(|| data[41..].to_vec()), kept)
}

const PUSHED: &[u8] = &[0x41, 0x0e, 16, 0x83, 2];

fn rewritten(code: &[u8], ops: &[u8]) -> Vec<u8> {
    let mut bytes = fixture(code, ops);
    assert!(compact_object(&mut bytes));
    assert!(!compact_object(&mut bytes));
    let file = File::parse(&*bytes).unwrap();
    let frame = file.section_by_name(".eh_frame").unwrap();
    let relocs: Vec<_> = frame
        .relocations()
        .map(|(off, r)| (off, r.addend()))
        .collect();
    assert_eq!(relocs, [(32, 6)]);
    let data = frame.data().unwrap();
    assert_eq!(&data[28..32], &28u32.to_le_bytes());
    data[41..].to_vec()
}

#[test]
fn final_direct_call_keeps_its_frame_and_leaf_does_not() {
    let ops = rewritten(&[0x53, 0xe8, 0, 0, 0, 0], &[0x41, 0x0e, 16, 0x83, 2]);
    assert_eq!(&ops[..4], &[0x0e, 16, 0x83, 2]);
    assert!(ops[4..].iter().all(|&b| b == 0));
}

#[test]
fn indirect_calls_keep_only_changes_in_sampled_rules() {
    // push rbx, call rax, pop rbx, nop, call rax
    let ops = rewritten(
        &[0x53, 0xff, 0xd0, 0x5b, 0x90, 0xff, 0xd0],
        &[0x41, 0x0e, 16, 0x83, 2, 0x43, 0x0e, 8, 0xc3],
    );
    assert_eq!(&ops[..8], &[0x0e, 16, 0x83, 2, 0x45, 0x0e, 8, 0xc3]);
}

#[test]
fn undecodable_range_is_never_treated_as_a_leaf() {
    let ops = rewritten(&[0xe8], &[0x0e, 16]);
    assert_eq!(&ops[..2], &[0x0e, 16]);
}

#[test]
fn moving_a_second_cie_preserves_personality_and_lsda_relocations() {
    // zR leaf followed by a zPLR frame, as emitted by clang.
    let mut obj = Writer::new(BinaryFormat::Elf, Architecture::X86_64, Endianness::Little);
    let mut section = |name: &[u8], kind, data: &[u8]| {
        let id = obj.add_section(vec![], name.to_vec(), kind);
        obj.append_section_data(id, data, 8);
        id
    };
    let text = section(
        b".text",
        SectionKind::Text,
        &[
            0xb8, 0xe8, 0, 0, 0, 0xc3, 0x53, 0xe8, 0, 0, 0, 0, 0x5b, 0xc3,
        ],
    );
    let lsda = section(
        b".gcc_except_table",
        SectionKind::ReadOnlyData,
        &[255, 255, 1, 0],
    );
    let personality = section(b".data", SectionKind::Data, &[0; 8]);
    let frame = section(
        b".eh_frame",
        SectionKind::ReadOnlyData,
        &[
            20, 0, 0, 0, 0, 0, 0, 0, 1, b'z', b'R', 0, 1, 0x78, 16, 1, 0x1b, 0x0c, 7, 8, 0x90, 1,
            0, 0, 16, 0, 0, 0, 28, 0, 0, 0, 0, 0, 0, 0, 6, 0, 0, 0, 0, 0, 0, 0, 28, 0, 0, 0, 0, 0,
            0, 0, 1, b'z', b'P', b'L', b'R', 0, 1, 0x78, 16, 7, 0x9b, 0, 0, 0, 0, 0x1b, 0x1b, 0x0c,
            7, 8, 0x90, 1, 0, 0, 32, 0, 0, 0, 36, 0, 0, 0, 0, 0, 0, 0, 8, 0, 0, 0, 4, 0, 0, 0, 0,
            0x41, 0x0e, 16, 0x83, 2, 0x46, 0x0e, 8, 0xc3, 0, 0, 0, 0, 0, 0,
        ],
    );
    for (offset, section, addend) in [
        (32, text, 0),
        (63, personality, 0),
        (84, text, 6),
        (93, lsda, 0),
    ] {
        let symbol = obj.section_symbol(section);
        obj.add_relocation(
            frame,
            Relocation {
                offset,
                symbol,
                addend,
                flags: RelocationFlags::Elf {
                    r_type: elf::R_X86_64_PC32,
                },
            },
        )
        .unwrap();
    }
    let mut bytes = obj.write().unwrap();
    let relocations = |b: &[u8]| {
        let file = File::parse(b).unwrap();
        file.section_by_name(".eh_frame")
            .unwrap()
            .relocations()
            .map(|(off, r)| (off, r.target(), r.addend()))
            .collect::<Vec<_>>()
    };
    let mut expected = relocations(&bytes);
    expected.remove(0);
    for r in &mut expected {
        r.0 -= 20
    }
    assert!(compact_object(&mut bytes));
    assert_eq!(relocations(&bytes), expected);
    assert!(!compact_object(&mut bytes));
}

/// `b8` in front of a call makes the sweep read `mov eax, imm32` across its
/// opcode. The call's own relocation is then inside the immediate.
#[test]
fn a_call_the_sweep_swallowed_keeps_the_original_record() {
    let code = [0x53, 0xb8, 0xe8, 0, 0, 0, 0, 0xc3];
    for r_type in [elf::R_X86_64_PLT32, elf::R_X86_64_GOTPCRELX] {
        let (ops, kept) = second_fde(patched_fixture(&code, PUSHED, &[(3, r_type)]));
        assert_eq!(&ops.expect("kept, not a leaf")[..5], PUSHED);
        assert_eq!((kept.relocation, kept.readback), (1, 0));
    }
    // Sabotage: without the relocation nothing contradicts the sweep, and the
    // function that calls loses its record.
    let (ops, kept) = second_fde(patched_fixture(&code, PUSHED, &[]));
    assert_eq!((ops, kept), (None, Kept::default()));
}

#[test]
fn a_reference_to_code_is_a_branch_or_an_address() {
    // push rbx; call; then lea rdi,[rip+x] / mov edi,imm32, and ret.
    let call = [0x53, 0xe8, 0, 0, 0, 0];
    let lea = [&call[..], &[0x48, 0x8d, 0x3d, 0, 0, 0, 0, 0xc3]].concat();
    let mov = [&call[..], &[0xbf, 0, 0, 0, 0, 0xc3]].concat();
    let tail = [&call[..], &[0xe9, 0, 0, 0, 0]].concat();
    use elf::{R_X86_64_PC32 as PC32, R_X86_64_PLT32 as PLT32};
    for (code, at, r_type, kept) in [
        (&lea, 9, PC32, 0),
        (&lea, 9, PLT32, 1),
        (&mov, 7, PC32, 1),
        (&mov, 7, PLT32, 1),
        (&mov, 7, elf::R_X86_64_32, 0),
        (&tail, 7, PC32, 0),
        (&tail, 7, PLT32, 0),
    ] {
        let obj = patched_fixture(code, PUSHED, &[(2, PLT32), (at, r_type)]);
        let (ops, found) = second_fde(obj);
        assert_eq!(found.relocation, kept, "{code:x?} {r_type:?}");
        // A rewritten record starts with the state at its first call.
        assert_eq!(ops.unwrap()[0] == 0x0e, kept == 0);
    }
}

/// Every record is read back before it replaces the original.
#[test]
fn a_record_that_reads_back_differently_is_not_used() {
    // push rbx, call rax, pop rbx, nop, call rax
    let code = [0x53, 0xff, 0xd0, 0x5b, 0x90, 0xff, 0xd0];
    let original = [0x41, 0x0e, 16, 0x83, 2, 0x43, 0x0e, 8, 0xc3];
    rows::LOSE_LAST_CHANGE.set(true);
    let (ops, kept) = second_fde(fixture(&code, &original));
    rows::LOSE_LAST_CHANGE.set(false);
    assert_eq!((kept.relocation, kept.readback), (0, 1));
    assert_eq!(&ops.unwrap()[..original.len()], original);
    let (ops, kept) = second_fde(fixture(&code, &original));
    assert_eq!(kept, Kept::default());
    assert_ne!(&ops.unwrap()[..original.len()], original);
}

#[test]
fn only_targets_whose_walk_aborts_on_a_hole_are_compacted() {
    assert!(applies_to("x86_64-unknown-linux-gnu"));
    for target in [
        "x86_64-unknown-linux-musl",
        "x86_64-linux-android",
        "x86_64-unknown-linux-ohos",
        "x86_64-unknown-freebsd",
        "aarch64-unknown-linux-gnu",
    ] {
        assert!(!applies_to(target), "{target}");
    }
}

/// A sidecar written for the compacted archive does not speak for the
/// uncompacted one a later `cargo build` puts back, nor the other way round.
#[cfg(feature = "analyzer")]
#[test]
fn a_sidecar_key_tells_the_compacted_archive_from_the_original() {
    use crate::sidecar::{archive_key, Combination, Mismatch, Sidecar};
    let obj = fixture(&[0x53, 0xe8, 0, 0, 0, 0], PUSHED);
    let mut original = b"!<arch>\n".to_vec();
    original.extend(
        format!(
            "{:<16}{:<12}{:<6}{:<6}{:<8}{:<10}`\n",
            "m.o/",
            0,
            0,
            0,
            644,
            obj.len()
        )
        .bytes(),
    );
    original.extend(&obj);
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("x86_64-unknown-linux-gnu/release");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("libperry_runtime.a");
    std::fs::write(&path, &original).unwrap();
    let before = archive_key(&path).unwrap();
    compact_archives(&dir).unwrap();
    let after = archive_key(&path).unwrap();
    assert_eq!(before.size, after.size, "members never move");
    let sidecar = |key: &crate::sidecar::ArchiveKey| Sidecar {
        analyzer: String::new(),
        target: String::new(),
        combinations: vec![Combination {
            name: "runtime".into(),
            archives: vec![key.clone()],
            table: Default::default(),
        }],
    };
    let check = |for_, found| {
        sidecar(for_)
            .verified_table("runtime", &[(&path, found)])
            .map(|_| ())
    };
    assert!(check(&after, &after).is_ok());
    assert!(matches!(
        check(&after, &before),
        Err(Mismatch::Bytes { .. })
    ));
    assert!(matches!(
        check(&before, &after),
        Err(Mismatch::Bytes { .. })
    ));
    // Another target's archives stay as cargo wrote them.
    let musl = root.path().join("x86_64-unknown-linux-musl/release");
    std::fs::create_dir_all(&musl).unwrap();
    std::fs::write(musl.join("libperry_runtime.a"), &original).unwrap();
    compact_archives(&musl).unwrap();
    assert_eq!(
        std::fs::read(musl.join("libperry_runtime.a")).unwrap(),
        original
    );
}
