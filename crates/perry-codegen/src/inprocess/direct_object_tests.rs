//! The object of the direct path against the object of the assembly path,
//! for the same unit: every map entry, every function's code, and the whole
//! object section by section (`whole_elf`).

use super::super::{optimize_and_emit_module, parse_ir_text};
use super::ASSEMBLY_PATH;
use inkwell::context::Context;
use object::read::{Object, ObjectSection, ObjectSymbol, RelocationFlags, RelocationTarget};
use std::collections::BTreeMap;

#[path = "whole_elf_tests.rs"]
mod whole_elf;

const UNIT: &str = r#"
declare ptr addrspace(1) @alloc(i64)
declare void @use(ptr addrspace(1))
declare i32 @personality(...)
define ptr addrspace(1) @two(ptr addrspace(1) %a, i64 %n) gc "statepoint-example" {
entry:
  %b = call ptr addrspace(1) @alloc(i64 %n)
  call void @use(ptr addrspace(1) %a)
  %c = call ptr addrspace(1) @alloc(i64 8)
  call void @use(ptr addrspace(1) %b)
  ret ptr addrspace(1) %c
}
define internal ptr addrspace(1) @local_one(ptr addrspace(1) %a) noinline gc "statepoint-example" {
entry:
  call void @use(ptr addrspace(1) %a)
  ret ptr addrspace(1) %a
}
define ptr addrspace(1) @calls_local(ptr addrspace(1) %a) gc "statepoint-example" {
entry:
  %r = call ptr addrspace(1) @local_one(ptr addrspace(1) %a)
  call void @use(ptr addrspace(1) %a)
  ret ptr addrspace(1) %r
}
define ptr addrspace(1) @invokes(ptr addrspace(1) %a) gc "statepoint-example" personality ptr @personality {
entry:
  invoke void @use(ptr addrspace(1) %a) to label %ok unwind label %pad
ok:
  ret ptr addrspace(1) %a
pad:
  %lp = landingpad token cleanup
  call void @use(ptr addrspace(1) %a)
  ret ptr addrspace(1) %a
}
define i64 @no_safepoint(i64 %x) {
entry:
  %y = add i64 %x, 1
  ret i64 %y
}
"#;

/// One function's map entry: stack size, record count with the version,
/// the instruction offset of each record, the encoded root stream.
type Entry = (u32, u32, Vec<u32>, Vec<u8>);

struct Decoded {
    entries: BTreeMap<String, Entry>,
    /// Map sections other than entries and records (the inline-chain table).
    other: BTreeMap<String, Vec<u8>>,
    code: BTreeMap<String, Vec<u8>>,
    llvm_map: bool,
}

/// An assembler label or an AArch64 mapping symbol, not a function's name.
fn is_label(name: &str, macho: bool) -> bool {
    if macho {
        name.starts_with(['L', 'l'])
    } else {
        name.starts_with(".L") || name.starts_with('$')
    }
}

fn word(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().expect("a word"))
}

fn decode(bytes: &[u8]) -> Decoded {
    let file = object::File::parse(bytes).expect("an object");
    let macho = file.format() == object::BinaryFormat::MachO;
    let mut decoded = Decoded {
        entries: BTreeMap::new(),
        other: BTreeMap::new(),
        code: BTreeMap::new(),
        llvm_map: false,
    };
    for (index, section) in file.sections().enumerate() {
        let name = section.name().expect("a section name").to_string();
        let data = section.data().expect("section data");
        if name.contains("llvm_stackmaps") {
            decoded.llvm_map = true;
        } else if name.starts_with(".text") || name == "__text" {
            decoded
                .code
                .insert(format!("{name}#{index}"), data.to_vec());
        } else if name.contains("perry_gc")
            && !name.contains("perry_gcmap")
            && !name.contains("perry_gcrec")
            && !name.starts_with(".rel")
        {
            decoded
                .other
                .insert(format!("{name}#{index}"), data.to_vec());
        }
        if !name.contains("perry_gcmap") || name.starts_with(".rel") {
            continue;
        }
        assert_eq!(data.len() % 20, 0, "{name} holds whole entries");
        // What each relocated word names: (section, offset in it).
        let mut named: BTreeMap<u64, (object::SectionIndex, u64)> = BTreeMap::new();
        let mut named_symbol: BTreeMap<u64, String> = BTreeMap::new();
        for (offset, relocation) in section.relocations() {
            if let RelocationFlags::MachO { r_type, .. } = relocation.flags() {
                // The subtrahend of the pair is the entry itself.
                if r_type.0 != 0 {
                    continue;
                }
            }
            let RelocationTarget::Symbol(symbol) = relocation.target() else {
                panic!("{name}: a relocation without a symbol");
            };
            let symbol = file.symbol_by_index(symbol).expect("the symbol");
            let home = symbol.section_index().expect("a defined symbol");
            let base = file.section_by_index(home).expect("its section").address();
            let position = if macho {
                symbol.address() - base
            } else {
                // PC-relative from the word: the addend holds the word's
                // offset in its entry.
                (symbol.address() as i64 + relocation.addend() - (offset % 20) as i64) as u64
            };
            named.insert(offset, (home, position));
            named_symbol.insert(offset, symbol.name().unwrap_or_default().to_string());
        }
        for entry in (0..data.len()).step_by(20) {
            let (code_section, code_offset) = named[&(entry as u64)];
            let function = file
                .symbols()
                .filter(|s| {
                    s.section_index() == Some(code_section)
                        && s.kind() == object::SymbolKind::Text
                        && !is_label(s.name().unwrap_or_default(), macho)
                })
                .find(|s| {
                    let base = file.section_by_index(code_section).expect("code").address();
                    s.address() - base == code_offset
                })
                .map(|s| s.name().expect("a name").to_string())
                .unwrap_or_else(|| panic!("no function at {}", named_symbol[&(entry as u64)]));
            let (records_section, records_offset) = named[&(entry as u64 + 12)];
            let records = file
                .section_by_index(records_section)
                .expect("records")
                .data()
                .expect("records data");
            let count = (word(data, entry + 8) & 0x00ff_ffff) as usize;
            let length = word(data, entry + 16) as usize;
            let blob = &records[records_offset as usize..records_offset as usize + length];
            let offsets = (0..count).map(|i| word(blob, 4 * i)).collect();
            let previous = decoded.entries.insert(
                function.clone(),
                (
                    word(data, entry + 4),
                    word(data, entry + 8),
                    offsets,
                    blob[4 * count..].to_vec(),
                ),
            );
            assert!(previous.is_none(), "{function} has two entries");
        }
    }
    decoded
}

fn plain_args() -> Vec<String> {
    vec!["-O0".to_string(), "-S".to_string()]
}

/// The arguments a debug build plans for `target` (CPU, sections, unwind
/// tables, `-mllvm` options), whatever level this process would plan.
fn plan_args(target: &str) -> Vec<String> {
    let (_, args) = crate::linker::native_plan_args(Some(target), true);
    let mut args: Vec<String> = args.into_iter().filter(|a| !a.starts_with("-O")).collect();
    args.insert(0, "-O0".to_string());
    assert!(
        args.iter().any(|a| a == "-S"),
        "{args:?}: a unit with roots is planned as text"
    );
    args
}

/// The unit's object, and whether it was emitted directly.
fn emit(ir: &str, target: &str, args: &[String], assembly: bool) -> (bool, Vec<u8>) {
    let context = Context::create();
    let module = parse_ir_text(&context, ir, "direct_object").expect("the unit parses");
    ASSEMBLY_PATH.with(|forced| forced.set(assembly));
    let pieces = optimize_and_emit_module(&module, target, args, true);
    ASSEMBLY_PATH.with(|forced| forced.set(false));
    let mut pieces = pieces.expect("the unit emits");
    assert_eq!(pieces.len(), 1);
    let piece = pieces.pop().expect("one piece");
    let direct = super::is_object(&piece);
    let object = crate::linker::finish_native_emission(piece, target, args).expect("an object");
    (direct, object)
}

/// The unit's objects: (direct path, assembly path).
fn both(ir: &str, target: &str, args: &[String]) -> (Vec<u8>, Vec<u8>) {
    let (direct, object) = emit(ir, target, args, false);
    assert!(direct, "the direct path emits an object");
    let (direct, assembled) = emit(ir, target, args, true);
    assert!(!direct, "the assembly path emits text");
    (object, assembled)
}

/// (functions, records) compared; panics on any difference.
fn compare(direct: &[u8], assembly: &[u8], what: &str) -> (usize, usize) {
    let (direct, assembly) = (decode(direct), decode(assembly));
    assert!(
        !direct.llvm_map,
        "{what}: LLVM's stack map is in the direct object"
    );
    assert!(
        !assembly.llvm_map,
        "{what}: LLVM's stack map is in the assembled object"
    );
    assert_eq!(
        direct.entries.keys().collect::<Vec<_>>(),
        assembly.entries.keys().collect::<Vec<_>>(),
        "{what}: functions with a map entry"
    );
    for (function, entry) in &direct.entries {
        assert_eq!(
            entry, &assembly.entries[function],
            "{what}: map entry of {function}"
        );
    }
    assert_eq!(
        direct.other, assembly.other,
        "{what}: inline-chain sections"
    );
    assert_eq!(
        direct.code.values().collect::<Vec<_>>(),
        assembly.code.values().collect::<Vec<_>>(),
        "{what}: code bytes"
    );
    let records = direct.entries.values().map(|e| e.2.len()).sum();
    (direct.entries.len(), records)
}

/// The object as a release build links it: `linker::finish_object` rewrites
/// the unwind table there and is a no-op with debug assertions. `None` when
/// it leaves the object alone.
fn finished(object: &[u8], target: &str) -> Option<Vec<u8>> {
    let mut object = object.to_vec();
    (perry_gc_effects::callsite_cfi::applies_to(target)
        && perry_gc_effects::callsite_cfi::compact_object(&mut object))
    .then_some(object)
}

/// What differs between the unit's two objects, as emitted and as linked.
fn whole_differences(direct: &[u8], assembly: &[u8], target: &str) -> Vec<whole_elf::Difference> {
    let mut found = whole_elf::differences(direct, assembly);
    match (finished(direct, target), finished(assembly, target)) {
        (Some(direct), Some(assembly)) => {
            found.extend(whole_elf::differences(&direct, &assembly));
        }
        (None, None) => {}
        (direct, _) => found.push((
            "rewritten in one object only",
            ".eh_frame".to_string(),
            format!("direct: {}", direct.is_some()),
        )),
    }
    found
}

#[test]
fn direct_object_is_the_assembly_paths_object() {
    for target in ["x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu"] {
        for args in [plain_args(), plan_args(target)] {
            let (direct, assembly) = both(UNIT, target, &args);
            let (functions, records) = compare(&direct, &assembly, target);
            // No function has a map entry: both objects carry none.
            assert_eq!((functions, records), (0, 0), "{target}");
            assert_eq!(
                finished(&direct, target).is_some(),
                target.starts_with("x86_64")
            );
            let whole = whole_differences(&direct, &assembly, target);
            assert!(whole.is_empty(), "{target} {args:?}: {whole:#?}");
        }
    }
}

/// The comparison sees one changed byte of an unwind table, of a relocation
/// and of a section header.
#[test]
fn whole_object_comparison_sees_each_change() {
    let target = "x86_64-unknown-linux-gnu";
    let (_, object) = emit(UNIT, target, &plan_args(target), false);
    assert!(whole_elf::differences(&object, &object).is_empty());
    let word =
        |at: usize| u64::from_le_bytes(object[at..at + 8].try_into().expect("8 bytes")) as usize;
    let index = |name: &str| {
        let file = object::File::parse(&*object).expect("an object");
        let section = file
            .section_by_name(name)
            .unwrap_or_else(|| panic!("{name}"));
        word(40) + 64 * section.index().0
    };
    let changed = |at: usize, aspect: &str, class: &str| {
        let mut other = object.clone();
        other[at] ^= 1;
        let found = whole_elf::differences(&other, &object);
        assert!(
            found.iter().any(|(a, c, _)| *a == aspect && c == class),
            "{aspect}: {found:#?}"
        );
    };
    let (frame, relocations) = (index(".eh_frame"), index(".rela.eh_frame"));
    let last = word(frame + 24) + word(frame + 32) - 1;
    changed(last, "bytes", ".eh_frame");
    // r_offset, r_info's symbol, r_addend of the first relocation.
    for field in [0, 12, 16] {
        changed(word(relocations + 24) + field, "relocation", ".eh_frame");
    }
    changed(frame + 8, "flags", ".eh_frame");
    changed(frame + 48, "alignment", ".eh_frame");
    let text = index(".text.two");
    changed(text + 8, "flags", ".text");
}

/// A caller with an inlined JS frame: the unit carries an inline chain.
const CHAINS: &str = r#"
declare void @may_collect()
define double @perry_method_C_put(double %x) gc "statepoint-example" {
  call void @may_collect()
  ret double %x
}
define internal double @"perry_method_C_put$pshape"(double %x) alwaysinline "perry-js-frame" gc "statepoint-example" {
  call void @may_collect()
  ret double %x
}
define double @caller(double %x) gc "statepoint-example" {
  %v = call double @"perry_method_C_put$pshape"(double %x)
  call void @may_collect()
  ret double %v
}
"#;

#[test]
#[ignore = "4b: inline-frame section"]
fn elf_inline_chains_ride_in_the_direct_object() {
    for target in ["x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu"] {
        let (direct, assembly) = both(CHAINS, target, &plan_args(target));
        let chains = decode(&direct).other;
        assert!(
            chains.values().any(|section| !section.is_empty()),
            "{target}: the unit has an inline-chain table"
        );
        // The caller keeps the chain's function alive through a no-op
        // relocation at its entry, on both paths.
        let keeps = |bytes: &[u8]| {
            let file = object::File::parse(bytes).expect("an object");
            let mut named = Vec::new();
            for section in file.sections() {
                for (offset, relocation) in section.relocations() {
                    let RelocationFlags::Elf { r_type } = relocation.flags() else {
                        continue;
                    };
                    if r_type.0 != 0 {
                        continue;
                    }
                    let RelocationTarget::Symbol(index) = relocation.target() else {
                        continue;
                    };
                    let symbol = file.symbol_by_index(index).expect("a symbol");
                    let home = symbol.section_index().expect("a defined symbol");
                    let home = file.section_by_index(home).expect("its section");
                    named.push((
                        section.name().expect("a name").to_string(),
                        offset,
                        home.name().expect("a name").to_string(),
                        symbol.address() as i64 + relocation.addend() - home.address() as i64,
                    ));
                }
            }
            named.sort();
            named
        };
        // From the caller's entry to the entry of the function that names
        // the inlined frame.
        let kept = keeps(&direct);
        let entry_of = |name: &str| {
            let file = object::File::parse(&*direct).expect("an object");
            let symbol = file.symbol_by_name(name).expect("the function");
            let home = file
                .section_by_index(symbol.section_index().expect("defined"))
                .expect("its section");
            (
                home.name().expect("a name").to_string(),
                (symbol.address() - home.address()) as i64,
            )
        };
        let (caller, at) = entry_of("caller");
        let (callee, to) = entry_of("perry_method_C_put");
        assert_eq!(kept, vec![(caller, at as u64, callee, to)], "{target}");
        assert_eq!(kept, keeps(&assembly), "{target}: keep-alive relocations");
        let (functions, records) = compare(&direct, &assembly, target);
        assert_eq!(functions, 2, "{target}: perry_method_C_put, caller");
        assert!(records >= 3, "{target}: {records} records");
        let whole = whole_differences(&direct, &assembly, target);
        assert!(whole.is_empty(), "{target}: {whole:#?}");
    }
}

#[test]
#[ignore = "4b: inline-frame section"]
fn macho_units_keep_the_assembly_path() {
    for target in [
        "arm64-apple-macosx14.0.0",
        "x86_64-apple-macosx14.0.0",
        "arm64_32-apple-watchos10.0",
    ] {
        let (direct, _) = emit(UNIT, target, &plain_args(), false);
        assert!(!direct, "{target}: assembly text");
    }
    for target in ["arm64-apple-macosx14.0.0", "x86_64-apple-macosx14.0.0"] {
        let context = Context::create();
        let module = parse_ir_text(&context, CHAINS, "direct_object").expect("the unit parses");
        let args = ["-O0".to_string(), "-S".to_string()];
        let mut pieces = optimize_and_emit_module(&module, target, &args, true).expect("emits");
        let piece = pieces.pop().expect("one piece");
        assert!(!super::is_object(&piece), "{target}: assembly text");
        let object =
            crate::linker::finish_native_emission(piece, target, &args).expect("an object");
        let chains = decode(&object).other;
        assert!(
            chains.values().any(|section| !section.is_empty()),
            "{target}"
        );
    }
}

/// A unit that only carries another unit's body for inlining does not name
/// what that body uses. LLVM writes a symbol for a hidden declaration even
/// when nothing uses it, and without a relocation that symbol is not TLS, so
/// `ld -r` rejected the units of a split module with a Worker.
#[test]
fn a_dropped_inline_copy_leaves_no_symbol_behind() {
    const COPY: &str = r#"
@slot = external hidden thread_local global i64
@used_slot = external hidden thread_local global i64
declare void @sink(ptr)
define available_externally void @copied() {
entry:
  call void @sink(ptr @slot)
  ret void
}
define void @caller() {
entry:
  call void @copied() noinline
  call void @sink(ptr @used_slot)
  ret void
}
"#;
    // Unused from the start: whatever pass leaves it so.
    const UNUSED: &str = r#"
@slot = external hidden thread_local global i64
@used_slot = external hidden thread_local global i64
define ptr @caller() {
entry:
  ret ptr @used_slot
}
"#;
    for target in ["x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu"] {
        for (what, ir) in [("copy", COPY), ("unused", UNUSED)] {
            for level in ["-O0", "-O2"] {
                let args = [level.to_string(), "-S".to_string()];
                let (_, object) = emit(ir, target, &args, false);
                let file = object::File::parse(&*object).expect("an ELF object");
                let kind = |name: &str| {
                    file.symbols()
                        .find(|s| s.name() == Ok(name))
                        .map(|s| s.kind())
                };
                assert_eq!(kind("slot"), None, "{target} {level} {what}");
                assert_eq!(
                    kind("used_slot"),
                    Some(object::SymbolKind::Tls),
                    "{target} {level} {what}"
                );
            }
        }
    }
}

#[test]
fn other_levels_and_coff_keep_the_assembly_path() {
    let emit = |target: &str, level: &str| {
        let context = Context::create();
        let module = parse_ir_text(&context, UNIT, "direct_object").expect("the unit parses");
        let args = [level.to_string(), "-S".to_string()];
        let mut pieces = optimize_and_emit_module(&module, target, &args, true).expect("emits");
        super::is_object(&pieces.pop().expect("one piece"))
    };
    assert!(emit("x86_64-unknown-linux-gnu", "-O0"));
    assert!(!emit("x86_64-unknown-linux-gnu", "-O2"));
    assert!(!emit("x86_64-pc-windows-msvc", "-O0"));
}

/// Every kept unit (`*.ll`) under `PERRY_DIRECT_OBJECT_UNITS`, for the target
/// in `PERRY_DIRECT_OBJECT_TARGET`: prints one summary line.
#[test]
#[ignore = "needs a directory of kept units"]
fn kept_units_carry_the_assembly_paths_map() {
    let directory = std::env::var("PERRY_DIRECT_OBJECT_UNITS").expect("PERRY_DIRECT_OBJECT_UNITS");
    let target = std::env::var("PERRY_DIRECT_OBJECT_TARGET").expect("PERRY_DIRECT_OBJECT_TARGET");
    let mut paths: Vec<_> = std::fs::read_dir(&directory)
        .expect("the directory")
        .map(|entry| entry.expect("an entry").path())
        .filter(|path| path.extension().is_some_and(|e| e == "ll"))
        .collect();
    paths.sort();
    let (mut units, mut with_map, mut functions, mut records) = (0, 0, 0, 0);
    // Units the direct path leaves to the assembly path (Mach-O), and code
    // bytes: theirs, and every unit's.
    let (mut assembly_units, mut assembly_code, mut code) = (0, 0usize, 0usize);
    let mut differing = Vec::new();
    // Whole-object differences: count and first example of each kind.
    let mut whole: BTreeMap<(&str, String), (usize, String)> = BTreeMap::new();
    let mut whole_units = 0;
    let mut finished_units = 0;
    let args = plan_args(&target);
    println!("DIRECT-OBJECT-ARGS {target}: {args:?}");
    for path in &paths {
        let ir = std::fs::read_to_string(path).expect("a unit");
        let what = path.display().to_string();
        units += 1;
        let (direct, object) = emit(&ir, &target, &args, false);
        let unit_code: usize = decode(&object).code.values().map(Vec::len).sum();
        code += unit_code;
        if !direct {
            assembly_units += 1;
            assembly_code += unit_code;
            continue;
        }
        let (_, assembled) = emit(&ir, &target, &args, true);
        let found = whole_differences(&object, &assembled, &target);
        whole_units += usize::from(!found.is_empty());
        finished_units += usize::from(finished(&object, &target).is_some());
        for (aspect, class, detail) in found {
            whole
                .entry((aspect, class))
                .or_insert_with(|| (0, format!("{what}: {detail}")))
                .0 += 1;
        }
        match std::panic::catch_unwind(|| compare(&object, &assembled, &what)) {
            Ok((unit_functions, unit_records)) => {
                with_map += usize::from(unit_records > 0);
                functions += unit_functions;
                records += unit_records;
            }
            Err(_) => differing.push(what),
        }
    }
    println!(
        "DIRECT-OBJECT {target}: units={units} direct={} assembly_path={assembly_units} \
         code_bytes={code} assembly_path_code_bytes={assembly_code} with_map={with_map} \
         functions={functions} records={records} differing={} whole_differing={whole_units} \
         finished={finished_units}",
        units - assembly_units,
        differing.len()
    );
    for ((aspect, class), (count, example)) in &whole {
        println!("DIRECT-OBJECT-WHOLE {aspect} | {class} | {count} | {example}");
    }
    assert!(differing.is_empty() && whole.is_empty(), "{differing:#?}");
}

/// The ELF objects one compiler wrote on each path (`PERRY_DEBUG_ASM_MAP`),
/// same file names in the two directories of `PERRY_DIRECT_OBJECT_PAIRS`
/// (`direct:assembly`). Covers what no unit text exists for: the units of a
/// split module, and their partial link.
#[test]
#[ignore = "needs two directories of objects"]
fn written_objects_are_equal_on_both_paths() {
    let pairs = std::env::var("PERRY_DIRECT_OBJECT_PAIRS").expect("PERRY_DIRECT_OBJECT_PAIRS");
    let (direct, assembly) = pairs.split_once(':').expect("two directories");
    let names = |directory: &str| -> Vec<_> {
        let mut names: Vec<_> = std::fs::read_dir(directory)
            .expect("the directory")
            .map(|entry| entry.expect("an entry").file_name())
            .collect();
        names.sort();
        names
    };
    let files = names(direct);
    assert!(!files.is_empty());
    assert_eq!(files, names(assembly));
    let (mut identical, mut found) = (0, Vec::new());
    for name in &files {
        let read = |directory: &str| {
            std::fs::read(std::path::Path::new(directory).join(name)).expect("an object")
        };
        let (a, b) = (read(direct), read(assembly));
        identical += usize::from(a == b);
        found.extend(
            whole_elf::differences(&a, &b)
                .into_iter()
                .map(|d| (name, d)),
        );
    }
    println!(
        "OBJECT-PAIRS objects={} byte_identical={identical} differences={}",
        files.len(),
        found.len()
    );
    assert!(found.is_empty(), "{:#?}", &found[..found.len().min(20)]);
}
