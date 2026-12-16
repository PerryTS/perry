use super::*;
use object::{
    write::{Object as Writer, Relocation},
    Architecture, BinaryFormat, Endianness, RelocationFlags, SectionKind,
};

// One section, distinct function addends. The immediate in the leaf looks
// like a call. The other range ends with a call whose return PC is pc_end.
fn fixture(code: &[u8], ops: &[u8]) -> Vec<u8> {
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
    obj.write().unwrap()
}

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
