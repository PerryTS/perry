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
    desc_rows: &[perry_codegen::layout_ordinals::DescBandRow],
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
            desc_rows,
            seed_image(args, program_layout_ordinals.dynamic_layouts, target),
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
/// the seed unit, `Some(verify)`, only for a native executable or staticlib
/// with a permanent image: a dylib's weak image symbol could resolve to
/// another image's in its host, and a wasm runtime keeps the computed link. A
/// dynamic-layout image has no seed unit at all. SEEDSHAPE1: a staticlib host
/// links the seed unit already (it defines the `perry_static_seeds` the
/// layout image names, so even as an archive member it is pulled), and its
/// image then replaces the runtime's weak fallback; no extra object.
fn seed_image(args: &CompileArgs, dynamic_layouts: bool, target: &Option<String>) -> Option<bool> {
    perry_codegen::CompileOptions::seed_image_emitted(
        &args.output_type,
        perry_codegen::CompileOptions::image_is_permanent(&args.output_type, args.unloadable_image),
        dynamic_layouts,
        target.as_deref().unwrap_or(""),
    )
    .then(seed_image_verify)
}

/// `PERRY_SEED_IMAGE_VERIFY` at compile time: birth checks the images.
fn seed_image_verify() -> bool {
    std::env::var("PERRY_SEED_IMAGE_VERIFY")
        .is_ok_and(|v| matches!(v.trim(), "1" | "true" | "on" | "yes"))
}

/// R-SEED-IMAGE P2: the program's atom image object (`perry_codegen::stubs::
/// atom_image_ll`), from the key records the program's objects define: every
/// object here is in the link, so the image covers exactly those records. Only
/// for an executable or a staticlib with a permanent image (SEEDEXT1: the host
/// links a staticlib's image as an object of its own): a dylib's weak
/// image symbol could resolve to another image's in its host. Any object the
/// scan cannot read leaves the program without an image (the runtime then
/// computes its table).
///
/// SEEDLINK S1: the image also carries the first agent's atom slot array,
/// sized for every atom birth tables: the one-character strings, the entries,
/// and every other atom spelling the `perry_atoms` records of the program's
/// objects and of `runtime_archives` (the archives the link resolves the
/// runtime from) define, each spelling once ([`AtomCensus`]). Its rows are
/// the runtime's atom table entries, laid out as those archives say
/// (SEEDEXT1). Without a readable archive that says it there is no slot array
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
        || !matches!(args.output_type.as_str(), "executable" | "staticlib")
        || !perry_codegen::CompileOptions::image_is_permanent(
            &args.output_type,
            args.unloadable_image,
        )
    {
        return Ok(None);
    }
    let mut keys = std::collections::BTreeSet::new();
    let mut census = AtomCensus::default();
    for path in obj_paths {
        let Ok(bytes) = fs::read(path) else {
            return Ok(None);
        };
        let Ok(file) = object::File::parse(&*bytes) else {
            return Ok(None);
        };
        census.add_object(&file);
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
    let runtime_atoms = census
        .add_archives(runtime_archives)
        .then(|| census.entry_layout())
        .flatten()
        .map(
            |(entry_bytes, entry_align)| perry_codegen::stubs::RuntimeAtoms {
                bound: census.atoms_beyond(&keys),
                entry_bytes,
                entry_align,
            },
        );
    let bytes = perry_codegen::stubs::generate_atom_image_object(
        &keys,
        verify,
        runtime_atoms,
        target.as_deref(),
    )?;
    let path = object_output_dir.join("_perry_atom_image.o");
    fs::write(&path, &bytes)?;
    Ok(Some(path))
}

/// SEEDLINK S1: the distinct atoms the `perry_atoms` records of the link's
/// inputs define. A record codegen or the runtime names `perry_atom_<hex of
/// the spelling>` (weak: the linker keeps one per spelling) counts its
/// spelling once; a spelling of one byte is a one-character string, which
/// birth tables anyway. Any other named record counts once per name, a record
/// without a name once. Derived from the link's own inputs, never a tuning
/// number.
#[derive(Default)]
struct AtomCensus {
    /// Spellings, and `\u{1}` + the name of a record named otherwise.
    spellings: std::collections::HashSet<Vec<u8>>,
    unnamed: usize,
    /// SEEDEXT1: each distinct atom table entry layout (size, alignment) a
    /// runtime archive exports (`perry_abi::ATOM_ENTRY_LAYOUT_SYMBOL`).
    entry_layouts: std::collections::BTreeSet<(u32, u32)>,
}

impl AtomCensus {
    /// The records of one object's atoms sections (ELF `perry_atoms`, Mach-O
    /// `__perry_atoms`, COFF `.perryatm$m`).
    fn add_object<'d, R: object::ReadRef<'d>>(&mut self, file: &object::File<'d, R>) {
        use object::{Object, ObjectSection, ObjectSymbol, SymbolKind};
        let mut records = std::collections::HashMap::new();
        for section in file.sections().filter(|s| {
            matches!(
                s.name(),
                Ok("perry_atoms" | "__perry_atoms" | ".perryatm$m")
            )
        }) {
            records.insert(
                section.index(),
                (section.size() / perry_abi::STATIC_ATOM_RECORD_BYTES, 0u64),
            );
        }
        if records.is_empty() {
            return;
        }
        for symbol in file.symbols() {
            let Some(index) = symbol.section_index() else {
                continue;
            };
            let Some((_, named)) = records.get_mut(&index) else {
                continue;
            };
            let Ok(name) = symbol.name() else {
                continue;
            };
            if name.is_empty() || symbol.kind() == SymbolKind::Section {
                continue;
            }
            *named += 1;
            let bare = name
                .strip_prefix('_')
                .filter(|n| n.starts_with("perry_atom_"))
                .unwrap_or(name);
            match bare.strip_prefix("perry_atom_").and_then(hex_spelling) {
                Some(spelling) if spelling.len() > 1 => {
                    self.spellings.insert(spelling);
                }
                Some(_) => {}
                None => {
                    let mut marked = vec![1u8];
                    marked.extend_from_slice(bare.as_bytes());
                    self.spellings.insert(marked);
                }
            }
        }
        for (records, named) in records.values() {
            self.unnamed += records.saturating_sub(*named) as usize;
        }
    }

    /// Every member of the runtime `archives`; a member that two archives
    /// both hold (the stdlib archive embeds the runtime crate's objects under
    /// the same member names) is read once. False without a readable archive.
    fn add_archives(&mut self, archives: &[PathBuf]) -> bool {
        let mut seen = std::collections::HashSet::new();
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
            if let Some(layout) = entry_layout_in(&data, &members) {
                self.entry_layouts.insert(layout);
            }
            for member in members.members().flatten() {
                let (offset, size) = member.file_range();
                if !seen.insert((member.name().to_vec(), size)) {
                    continue;
                }
                if let Ok(object) = object::File::parse(data.range(offset, size)) {
                    self.add_object(&object);
                }
            }
        }
        read_any
    }

    /// The runtime's atom table entry layout: the one every archive that
    /// exports one agrees on. None without one, or when two disagree (the link
    /// would hold two runtimes: no slot array then).
    fn entry_layout(&self) -> Option<(u32, u32)> {
        let mut layouts = self.entry_layouts.iter();
        match (layouts.next(), layouts.next()) {
            (Some(&layout), None) => Some(layout),
            _ => None,
        }
    }

    /// The atoms counted here that are not among the image's entries (the
    /// spellings of `keys` longer than one byte).
    fn atoms_beyond(&self, keys: &std::collections::BTreeSet<(bool, Vec<u8>)>) -> usize {
        let covered = keys
            .iter()
            .filter(|(_, bytes)| bytes.len() > 1 && self.spellings.contains(bytes))
            .map(|(_, bytes)| bytes)
            .collect::<std::collections::HashSet<_>>()
            .len();
        self.spellings.len() - covered + self.unnamed
    }
}

/// SEEDEXT1: the atom table entry layout an archive's runtime exports: the
/// two `u32` (size, alignment) of `perry_abi::ATOM_ENTRY_LAYOUT_SYMBOL`, read
/// from the member the archive's symbol index names (Mach-O and 32-bit COFF
/// spell it with a leading `_`). None when the archive does not define it.
fn entry_layout_in<'d>(
    data: &'d object::ReadCache<fs::File>,
    archive: &object::read::archive::ArchiveFile<'d, &'d object::ReadCache<fs::File>>,
) -> Option<(u32, u32)> {
    use object::{Object, ObjectSection, ObjectSymbol};
    let wanted = perry_abi::ATOM_ENTRY_LAYOUT_SYMBOL.as_bytes();
    let is_wanted = |name: &[u8]| name.strip_prefix(b"_").unwrap_or(name) == wanted;
    let symbol = archive
        .symbols()
        .ok()??
        .flatten()
        .find(|s| is_wanted(s.name()))?;
    let member = archive.member(symbol.offset()).ok()?;
    let (offset, size) = member.file_range();
    let object = object::File::parse(data.range(offset, size)).ok()?;
    let symbol = object
        .symbols()
        .find(|s| s.is_definition() && s.name_bytes().is_ok_and(is_wanted))?;
    let section = object.section_by_index(symbol.section_index()?).ok()?;
    let bytes = section.data_range(symbol.address(), 8).ok()??;
    let word = |at: usize| {
        let word: [u8; 4] = bytes[at..at + 4].try_into().unwrap();
        if object.is_little_endian() {
            u32::from_le_bytes(word)
        } else {
            u32::from_be_bytes(word)
        }
    };
    let (size, align) = (word(0), word(4));
    (size != 0 && align.is_power_of_two()).then_some((size, align))
}

/// The bytes a `perry_atom_<hex>` name spells, if the rest is hex pairs.
fn hex_spelling(hex: &str) -> Option<Vec<u8>> {
    if hex.is_empty() || hex.len() % 2 != 0 {
        return None;
    }
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok())
        .collect()
}

#[cfg(test)]
mod atom_census_tests {
    use super::*;

    #[test]
    fn hex_names_spell_their_bytes() {
        assert_eq!(hex_spelling("6c656e677468"), Some(b"length".to_vec()));
        assert_eq!(hex_spelling("61"), Some(b"a".to_vec()));
        assert_eq!(hex_spelling("well_known_iterator"), None);
        assert_eq!(hex_spelling("6"), None);
        assert_eq!(hex_spelling(""), None);
    }

    /// Spellings the keys already hold are the image's entries: only the
    /// rest, each once, and the unnamed records count beyond them.
    #[test]
    fn atoms_beyond_the_entries_count_each_spelling_once() {
        let mut census = AtomCensus::default();
        for s in [
            &b"length"[..],
            b"name",
            b"other",
            b"\x01well_known_iterator",
        ] {
            census.spellings.insert(s.to_vec());
        }
        census.unnamed = 2;
        let keys: std::collections::BTreeSet<(bool, Vec<u8>)> = [
            (false, b"length".to_vec()),
            (true, b"length".to_vec()),
            (false, b"name".to_vec()),
            (false, b"x".to_vec()),
        ]
        .into_iter()
        .collect();
        assert_eq!(census.atoms_beyond(&keys), 2 + 2);
    }

    /// SEEDEXT1: the slot array is laid out only for the one entry layout
    /// every runtime archive of the link agrees on.
    #[test]
    fn the_entry_layout_is_the_one_all_archives_agree_on() {
        let mut census = AtomCensus::default();
        assert_eq!(census.entry_layout(), None);
        census.entry_layouts.insert((16, 8));
        census.entry_layouts.insert((16, 8));
        assert_eq!(census.entry_layout(), Some((16, 8)));
        census.entry_layouts.insert((24, 8));
        assert_eq!(census.entry_layout(), None);
    }
}
