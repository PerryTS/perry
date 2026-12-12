//! The static shape seed object the entry's layout image names.

use super::super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn write_object(
    args: &CompileArgs,
    format: OutputFormat,
    object_output_dir: &PathBuf,
    program_layout_ordinals: &std::sync::Arc<perry_codegen::ProgramLayoutOrdinals>,
    program_layouts: &std::sync::Arc<perry_codegen::ProgramLayouts>,
    program_static_seeds: std::sync::Mutex<BTreeMap<u32, perry_codegen::BirthShape>>,
    target: &Option<String>,
    verbose: u8,
) -> Result<Option<PathBuf>> {
    let program_static_seeds: Vec<(u32, perry_codegen::BirthShape)> = program_static_seeds
        .into_inner()
        .unwrap_or_else(|e| e.into_inner())
        .into_iter()
        .collect();
    // A dynamic-layout native image owns no static identities: its layout
    // image names no seed table (`ProgramLayoutOrdinals::seed_table`), so it
    // emits no seed unit and several such images link next to the one image
    // that owns the program rows and `perry_static_seeds`.
    let seed_path = if program_layout_ordinals.dynamic_layouts {
        if !program_static_seeds.is_empty() {
            return Err(anyhow!(
                "--native-dynamic-layouts: this image still has {} static shape seed(s)",
                program_static_seeds.len()
            ));
        }
        None
    } else {
        if matches!(format, OutputFormat::Text) && verbose > 0 {
            eprintln!("  static shape seeds: {}", program_static_seeds.len());
        }
        let seed_bytes = perry_codegen::stubs::generate_static_shape_seed_object_with_plan(
            &program_static_seeds,
            &program_layout_ordinals,
            target.as_deref(),
            perry_codegen::CompileOptions::image_is_permanent(
                &args.output_type,
                args.unloadable_image,
            ),
            &program_layouts,
            seed_image(args, target),
        )?;
        let seed_path = object_output_dir.join("_perry_static_shape_seeds.o");
        fs::write(&seed_path, &seed_bytes)?;
        Some(seed_path)
    };

    // Standalone WASI (#11379): link the wasm32 objects against the runtime
    // built for wasm32-wasip2 (`wasi`) or wasm32-wasip1 (`wasip1`) and stop;
    // none of the native link machinery below (auto-optimize, stdlib, stubs,
    // link cache) applies.
    Ok(seed_path)
}

/// R-SEED-IMAGE P3: emit the seed image (`perry_abi::PerrySeedImageV1`) in
/// the seed unit, `Some(verify)`, only for a native executable with a
/// permanent image: a dylib's weak image symbol could resolve to another
/// image's in its host, and a wasm runtime keeps the computed link. A
/// dynamic-layout image has no seed unit at all.
fn seed_image(args: &CompileArgs, target: &Option<String>) -> Option<bool> {
    let wasm = target
        .as_deref()
        .is_some_and(|t| t.starts_with("wasm") || t.contains("wasi"));
    if wasm
        || args.output_type != "executable"
        || !perry_codegen::CompileOptions::image_is_permanent(
            &args.output_type,
            args.unloadable_image,
        )
    {
        return None;
    }
    Some(seed_image_verify())
}

/// `PERRY_SEED_IMAGE_VERIFY` at compile time: birth checks the images.
fn seed_image_verify() -> bool {
    std::env::var("PERRY_SEED_IMAGE_VERIFY")
        .is_ok_and(|v| matches!(v.trim(), "1" | "true" | "on" | "yes"))
}

/// R-SEED-IMAGE P2: the program's atom image object (`perry_codegen::stubs::
/// atom_image_ll`), from the key records the program's objects define: every
/// object here is in the link, so the image covers exactly those records. Only
/// for an executable with a permanent image: a dylib's weak image symbol could
/// resolve to another image's in its host. Any object the scan cannot read
/// leaves the program without an image (the runtime then computes its table).
///
/// SEEDLINK S1: the image also carries the first agent's atom slot array,
/// sized for the runtime atoms birth adds: the `perry_atoms` records of the
/// program's objects plus those of `runtime_archives` (the archives the link
/// resolves the runtime from), counted from their section headers
/// ([`atom_record_bound`]). Without a readable archive there is no slot array
/// (birth places the image into a table of its own, as before).
pub(super) fn write_atom_image(
    args: &CompileArgs,
    obj_paths: &[PathBuf],
    object_output_dir: &PathBuf,
    dynamic_layouts: bool,
    target: &Option<String>,
    runtime_archives: &[PathBuf],
) -> Result<Option<PathBuf>> {
    use object::{Object, ObjectSymbol};
    if dynamic_layouts
        || args.output_type != "executable"
        || !perry_codegen::CompileOptions::image_is_permanent(
            &args.output_type,
            args.unloadable_image,
        )
    {
        return Ok(None);
    }
    let mut keys = std::collections::BTreeSet::new();
    let mut program_atom_records = 0u64;
    for path in obj_paths {
        let Ok(bytes) = fs::read(path) else {
            return Ok(None);
        };
        let Ok(file) = object::File::parse(&*bytes) else {
            return Ok(None);
        };
        program_atom_records += atom_section_records(&file);
        for symbol in file.symbols().filter(|s| s.is_definition()) {
            if let Some(key) = symbol
                .name()
                .ok()
                .and_then(perry_codegen::stubs::key_record_spelling)
            {
                keys.insert(key);
            }
        }
    }
    if keys.is_empty() {
        return Ok(None);
    }
    let verify = seed_image_verify();
    let bound = atom_record_bound(runtime_archives).map(|archive| (archive + program_atom_records) as usize);
    let bytes =
        perry_codegen::stubs::generate_atom_image_object(&keys, verify, bound, target.as_deref())?;
    let path = object_output_dir.join("_perry_atom_image.o");
    fs::write(&path, &bytes)?;
    Ok(Some(path))
}

/// The `perry_atoms` records of one object: its atoms sections' bytes over
/// the record size (ELF `perry_atoms`, Mach-O `__perry_atoms`, COFF
/// `.perryatm$m`).
fn atom_section_records<'d, R: object::ReadRef<'d>>(file: &object::File<'d, R>) -> u64 {
    use object::{Object, ObjectSection};
    file.sections()
        .filter(|s| matches!(s.name(), Ok("perry_atoms" | "__perry_atoms" | ".perryatm$m")))
        .map(|s| s.size())
        .sum::<u64>()
        / perry_abi::STATIC_ATOM_RECORD_BYTES
}

/// SEEDLINK S1: the most `perry_atoms` records the link can pull from the
/// runtime `archives`: every record of every member, a member that two
/// archives both hold (the stdlib archive embeds the runtime crate's objects
/// under the same member names) counted once, since the linker takes one
/// definition of its symbols. Derived from the link's own inputs, never a
/// tuning number. Reads section headers only. `None` without a readable
/// archive.
fn atom_record_bound(archives: &[PathBuf]) -> Option<u64> {
    let mut seen = std::collections::HashSet::new();
    let mut records = 0u64;
    let mut read_any = false;
    for archive in archives {
        let Ok(file) = fs::File::open(archive) else {
            continue;
        };
        let data = object::ReadCache::new(file);
        let Ok(members) = object::read::archive::ArchiveFile::parse(&data) else {
            continue;
        };
        read_any = true;
        for member in members.members().flatten() {
            let (offset, size) = member.file_range();
            if !seen.insert((member.name().to_vec(), size)) {
                continue;
            }
            if let Ok(object) = object::File::parse(data.range(offset, size)) {
                records += atom_section_records(&object);
            }
        }
    }
    read_any.then_some(records)
}
