//! The static shape seed object the entry's layout image names.

use super::super::super::archive_answers;
use super::super::super::pass_results::{PassResult, PassResults};
use super::super::*;
use super::TailContext;

/// The program's layouts, as the seed unit names them.
pub(super) struct LayoutRows<'a> {
    pub(super) ordinals: &'a std::sync::Arc<perry_codegen::ProgramLayoutOrdinals>,
    pub(super) layouts: &'a std::sync::Arc<perry_codegen::ProgramLayouts>,
    pub(super) static_seeds: std::sync::Mutex<BTreeMap<u32, perry_codegen::BirthShape>>,
    pub(super) desc_rows: &'a [perry_codegen::layout_ordinals::DescBandRow],
}

pub(super) fn write_object(
    cx: &TailContext<'_>,
    rows: LayoutRows<'_>,
    link_plan: &super::plan::LinkPlan,
    census: &mut Option<CensusInputs<'_>>,
) -> Result<Option<PathBuf>> {
    let TailContext {
        args,
        format,
        object_output_dir,
        target,
        verbose,
        ..
    } = *cx;
    let LayoutRows {
        ordinals: program_layout_ordinals,
        layouts: program_layouts,
        static_seeds: program_static_seeds,
        desc_rows,
    } = rows;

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
        let image = seed_image(args, program_layout_ordinals.dynamic_layouts, target);
        let inputs = census.as_ref().map(CensusInputs::identity);
        let mut tables = String::new();
        if inputs.is_some() {
            tables = super::plan::Inputs::digest(|key| {
                key.debug("seeds", &program_static_seeds)
                    .field("ordinals", &program_layout_ordinals.cache_key())
                    .debug("layouts", &**program_layouts)
                    .debug("desc-rows", &desc_rows)
                    .debug("seed-image", &image);
            });
        }
        let seed_bytes = link_plan.product_of_read(
            "seeds",
            |key| {
                key.field("tables", &tables);
                inputs.is_some_and(|census| census.feed(key))
            },
            || {
                let census = match census.as_mut() {
                    Some(census) => census.read()?,
                    None => None,
                };
                Ok(census.and_then(|census| census.row_colours().cloned()))
            },
            Some(&|key, row_colours| {
                key.field("tables", &tables)
                    .debug("row-colours", row_colours);
            }),
            |row_colours| {
                perry_codegen::stubs::generate_static_shape_seed_object_with_plan(
                    &program_static_seeds,
                    program_layout_ordinals,
                    target.as_deref(),
                    perry_codegen::stubs::SeedObject {
                        permanent_image: perry_codegen::CompileOptions::image_is_permanent(
                            &args.output_type,
                            args.unloadable_image,
                        ),
                        layouts: program_layouts,
                        desc_rows,
                        seed_image: image,
                        row_colours: row_colours.as_ref(),
                    },
                )
            },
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
/// objects and of the runtime archives (the archives the link resolves the
/// runtime from) define, each spelling once ([`AtomCensus`]). Its rows are
/// the runtime's atom table entries, laid out as those archives say
/// (SEEDEXT1). Without a readable archive that says it there is no slot array
/// (birth places the image into a table of its own, as before).
///
/// R-STATIC-BAND S4.5: `census` is [`begin_atom_census`]'s, read before the
/// seed unit; this adds the objects the link took since (the seed unit,
/// installs).
pub(super) fn write_atom_image(
    args: &CompileArgs,
    link_plan: &super::plan::LinkPlan,
    census: Option<CensusInputs<'_>>,
    obj_paths: &[PathBuf],
    object_output_dir: &Path,
    target: &Option<String>,
) -> Result<Option<PathBuf>> {
    let Some(census) = census else {
        return Ok(None);
    };
    let inputs = census.identity();
    let since = &obj_paths[inputs.objects.len()..];
    // No bytes: this program has no atom image.
    let bytes = link_plan.product_of_read(
        "atoms",
        |key| inputs.feed(key) && key.files("since", since),
        || atom_image(args, census, since),
        Some(&|key, image| {
            key.debug("image", image);
        }),
        |image| {
            let Some(image) = image else {
                return Ok(Vec::new());
            };
            perry_codegen::stubs::generate_atom_image_object(
                &image.keys,
                &image.long_keys,
                seed_image_verify(),
                image.runtime_atoms,
                target.as_deref(),
            )
        },
    )?;
    if bytes.is_empty() {
        return Ok(None);
    }
    let path = object_output_dir.join("_perry_atom_image.o");
    fs::write(&path, &bytes)?;
    Ok(Some(path))
}

/// All the atom image object is made from.
#[derive(Debug)]
struct AtomImage {
    keys: BTreeSet<(bool, Vec<u8>)>,
    long_keys: BTreeSet<(String, u64)>,
    runtime_atoms: Option<perry_codegen::stubs::RuntimeAtoms>,
}

/// What [`write_atom_image`]'s object holds, `None` for a program without one.
fn atom_image(
    args: &CompileArgs,
    inputs: CensusInputs<'_>,
    since: &[PathBuf],
) -> Result<Option<AtomImage>> {
    let Some(mut census) = inputs.into_census()? else {
        return Ok(None);
    };
    if !census.add_objects(since, &[], None)?
        || census.objects.keys.is_empty() && census.objects.long_keys.is_empty()
    {
        return Ok(None);
    }
    let LinkCensus {
        objects:
            ObjectCensus {
                atoms,
                keys,
                long_keys,
            },
        entry_layout,
        row_colours,
        ..
    } = census;
    let colours = row_colours.as_ref().map(|_| {
        let colours = atoms.colours(&keys);
        (
            colours.iter().map(|row| row.bytes.clone()).collect(),
            colours,
        )
    });
    // R-ROW-COLOUR-FINAL: the seed unit's rows carry the colouring decided
    // before it; the objects since must not change it.
    if let (Some(kept), Some((linked, _))) = (&row_colours, &colours)
        && kept != linked
    {
        let linked: &std::collections::BTreeSet<Vec<u8>> = linked;
        return Err(anyhow!(
            "internal error: the link's colouring differs from the seed rows' ({} coloured keys kept before the seed unit, {} after)",
            kept.len(),
            linked.len()
        ));
    }
    let runtime_atoms = entry_layout.map(|(entry_bytes, entry_align)| {
        perry_codegen::stubs::RuntimeAtoms {
            bound: atoms.atoms_beyond(&keys),
            entry_bytes,
            entry_align,
            named: atoms.named.clone(),
            // R-ATOM-PLACED: only an executable's link is the whole link
            // the driver saw (a staticlib's host links objects of its own).
            complete: args.output_type == "executable" && atoms.places_every_atom(&keys),
            // R-COLOUR-CONST: likewise only an executable's colouring is
            // decided by the inputs the driver read.
            colours: colours.map(|(_, rows)| rows),
        }
    });
    Ok(Some(AtomImage {
        keys,
        long_keys,
        runtime_atoms,
    }))
}

/// What [`begin_atom_census`] reads, and the census once something asked for
/// it: a build whose link plan holds the seed unit and the atom image reads
/// no object.
pub(super) struct CensusInputs<'a> {
    inputs: CensusIdentity<'a>,
    args: &'a CompileArgs,
    dynamic_layouts: bool,
    /// What a `perry dev` session read in the objects of its last build.
    kept: Option<&'a AtomCensuses>,
    census: Option<Option<LinkCensus>>,
}

/// The census inputs as a link product names them.
#[derive(Clone)]
pub(super) struct CensusIdentity<'a> {
    objects: Vec<PathBuf>,
    fingerprints: Vec<Option<String>>,
    archives: &'a [PathBuf],
}

impl CensusIdentity<'_> {
    fn feed(&self, key: &mut super::plan::Inputs) -> bool {
        key.objects(&self.objects, &self.fingerprints) && key.files("archive", self.archives)
    }
}

impl<'a> CensusInputs<'a> {
    pub(super) fn new(
        args: &'a CompileArgs,
        objects: &[PathBuf],
        fingerprints: &[Option<String>],
        dynamic_layouts: bool,
        archives: &'a [PathBuf],
        kept: Option<&'a AtomCensuses>,
    ) -> Self {
        Self {
            inputs: CensusIdentity {
                objects: objects.to_vec(),
                fingerprints: fingerprints.to_vec(),
                archives,
            },
            args,
            dynamic_layouts,
            kept,
            census: None,
        }
    }

    fn identity(&self) -> CensusIdentity<'a> {
        self.inputs.clone()
    }

    fn read(&mut self) -> Result<Option<&LinkCensus>> {
        if self.census.is_none() {
            self.census = Some(begin_atom_census(
                self.args,
                &self.inputs,
                self.dynamic_layouts,
                self.kept,
            )?);
        }
        Ok(self.census.as_ref().and_then(Option::as_ref))
    }

    fn into_census(mut self) -> Result<Option<LinkCensus>> {
        self.read()?;
        Ok(self.census.flatten())
    }
}

/// R-STATIC-BAND S4.5 (R-ROW-COLOUR-FINAL): the atom census of the link as
/// far as it is known before the seed unit: the program's modules
/// (`obj_paths`) and the runtime `archives`. `None` where no atom image is
/// written (a dynamic-layout image, a dylib, an unloadable image) or an
/// object cannot be read. The modules decide every colour: the entry module
/// carries an atom record of every coloured key (and the colour record of a
/// declared global or prototype key, `perry-codegen` `layout_desc`), and
/// the runtime's strong records are the archives'.
///
/// Every census a session keeps is added here, so it keeps those of one
/// program: the inputs of its last build that read any.
fn begin_atom_census(
    args: &CompileArgs,
    inputs: &CensusIdentity<'_>,
    dynamic_layouts: bool,
    kept: Option<&AtomCensuses>,
) -> Result<Option<LinkCensus>> {
    let mut census = LinkCensus::default();
    let complete = read_census(&mut census, args, inputs, dynamic_layouts, kept);
    if let Some(kept) = kept {
        kept.finish("atom census", |input| census.used.contains(input));
    }
    Ok(complete?.then_some(census))
}

/// [`begin_atom_census`]'s reading; false where it finds none.
fn read_census(
    census: &mut LinkCensus,
    args: &CompileArgs,
    inputs: &CensusIdentity<'_>,
    dynamic_layouts: bool,
    kept: Option<&AtomCensuses>,
) -> Result<bool> {
    if dynamic_layouts
        || !matches!(args.output_type.as_str(), "executable" | "staticlib")
        || !perry_codegen::CompileOptions::image_is_permanent(
            &args.output_type,
            args.unloadable_image,
        )
    {
        return Ok(false);
    }
    if !census.add_objects(&inputs.objects, &inputs.fingerprints, kept)? {
        return Ok(false);
    }
    census.entry_layout = census
        .add_archives(inputs.archives, kept)?
        .then(|| census.objects.atoms.entry_layout())
        .flatten();
    // R-COLOUR-CONST: only an executable's colouring is the driver's (with
    // the runtime atoms it is emitted beside).
    if args.output_type == "executable" && census.entry_layout.is_some() {
        census.row_colours = Some(
            census
                .objects
                .atoms
                .colours(&census.objects.keys)
                .into_iter()
                .map(|row| row.bytes)
                .collect(),
        );
    }
    Ok(true)
}

/// The census of one object, of the runtime archives, or of all of them.
#[derive(Default, Debug, PartialEq)]
pub(crate) struct ObjectCensus {
    atoms: AtomCensus,
    /// Every key record the objects define (none of an archive's), by the
    /// spelling of its text.
    keys: BTreeSet<(bool, Vec<u8>)>,
    /// The key records of longer texts: the image string and its hash.
    long_keys: BTreeSet<(String, u64)>,
}

/// What each link input says, kept by a `perry dev` session under the input's
/// identity: an object's fingerprint, the archives' content.
pub(crate) type AtomCensuses = PassResults<(), (), std::sync::Arc<ObjectCensus>>;

impl ObjectCensus {
    /// The object at `path`; false when it cannot be read.
    fn add_file(&mut self, path: &Path) -> bool {
        use object::{Object, ObjectSymbol};
        let Ok(bytes) = fs::read(path) else {
            return false;
        };
        let Ok(file) = object::File::parse(&*bytes) else {
            return false;
        };
        self.atoms.add_object(&file);
        for symbol in file.symbols().filter(|s| s.is_definition()) {
            let Ok(name) = symbol.name() else {
                continue;
            };
            if let Some(key) = perry_codegen::stubs::key_record_spelling(name) {
                self.keys.insert(key);
            } else if let Some(key) = perry_codegen::stubs::long_key_record(name) {
                self.long_keys.insert(key);
            }
        }
        true
    }

    /// The inputs `next` counted, read after these.
    fn add(&mut self, next: &Self) {
        self.atoms.add(&next.atoms);
        for key in &next.keys {
            if !self.keys.contains(key) {
                self.keys.insert(key.clone());
            }
        }
        self.long_keys.extend(next.long_keys.iter().cloned());
    }
}

/// [`begin_atom_census`]'s census and what the runtime archives said.
#[derive(Default)]
pub(super) struct LinkCensus {
    /// Of all inputs read so far.
    objects: ObjectCensus,
    /// The identities of the inputs whose census is kept.
    used: HashSet<PathBuf>,
    /// SEEDEXT1: the runtime archives' atom table entry layout, `None`
    /// without a readable archive that says one.
    entry_layout: Option<(u32, u32)>,
    /// R-ROW-COLOUR-FINAL: the coloured keys whose colour reaches the linked
    /// image, when the driver decides the agent's colouring.
    row_colours: Option<std::collections::BTreeSet<Vec<u8>>>,
}

impl LinkCensus {
    /// The seed unit's rows' colouring (`perry_codegen::stubs::RowColours`).
    pub(super) fn row_colours(&self) -> perry_codegen::stubs::RowColours<'_> {
        self.row_colours.as_ref()
    }

    /// Read `paths` into the census; false when one cannot be read.
    fn add_objects(
        &mut self,
        paths: &[PathBuf],
        fingerprints: &[Option<String>],
        kept: Option<&AtomCensuses>,
    ) -> Result<bool> {
        for (index, path) in paths.iter().enumerate() {
            let fingerprint = fingerprints.get(index).and_then(Option::as_ref);
            let read = match (kept, fingerprint) {
                (Some(kept), Some(fingerprint)) => {
                    self.add_kept(kept, fingerprint.into(), |census| census.add_file(path))?
                }
                _ => self.objects.add_file(path),
            };
            if !read {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// [`AtomCensus::add_archives`].
    fn add_archives(&mut self, archives: &[PathBuf], kept: Option<&AtomCensuses>) -> Result<bool> {
        if let Some(kept) = kept {
            let mut readable = true;
            let content = super::plan::Inputs::digest(|key| {
                readable = key.files("archive", archives);
            });
            if readable {
                return self.add_kept(kept, content.into(), |census| {
                    census.atoms.add_archives(archives)
                });
            }
        }
        Ok(self.objects.atoms.add_archives(archives))
    }

    /// Add what `read` counts in the `input` of that identity, or what an
    /// earlier build of the session counted in it. An input `read` cannot read
    /// is not kept.
    fn add_kept(
        &mut self,
        kept: &AtomCensuses,
        input: PathBuf,
        read: impl FnOnce(&mut ObjectCensus) -> bool,
    ) -> Result<bool> {
        let mut unreadable = false;
        let census = kept.result(
            &input,
            (),
            |()| true,
            || {
                let mut census = ObjectCensus::default();
                unreadable = !read(&mut census);
                anyhow::ensure!(!unreadable, "cannot read a link input");
                Ok(PassResult {
                    questions: (),
                    result: std::sync::Arc::new(census),
                })
            },
        );
        if unreadable {
            return Ok(false);
        }
        self.objects.add(&*census?);
        self.used.insert(input);
        Ok(true)
    }
}

/// SEEDLINK S1: the distinct atoms the `perry_atoms` records of the link's
/// inputs define. A record codegen or the runtime names `perry_atom_<hex of
/// the spelling>` (weak: the linker keeps one per spelling) counts its
/// spelling once; a spelling of one byte is a one-character string, which
/// birth tables anyway. Any other named record counts once per name, a record
/// without a name once. Derived from the link's own inputs, never a tuning
/// number.
///
/// What the archives said is kept between runs: raise [`CENSUS_VERSION`] when
/// a field, its meaning or what is read for it changes.
#[derive(Default, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
struct AtomCensus {
    /// Spellings, and `\u{1}` + the name of a record named otherwise.
    spellings: std::collections::HashSet<Vec<u8>>,
    unnamed: usize,
    /// SEEDEXT1: each distinct atom table entry layout (size, alignment) a
    /// runtime archive exports (`perry_abi::ATOM_ENTRY_LAYOUT_SYMBOL`).
    entry_layouts: std::collections::BTreeSet<(u32, u32)>,
    /// R-ATOM-PLACED: the spellings of the string records named
    /// `perry_atom_<hex of the spelling>`: the image names each by that
    /// symbol, so the row is the record the link keeps for the spelling.
    named: std::collections::BTreeSet<Vec<u8>>,
    /// The spellings of codegen's colour records (`perry_colour_atom_<hex>`):
    /// the table holds a colour record's string only as a key's entry.
    coloured: std::collections::BTreeSet<Vec<u8>>,
    /// String records the image cannot name: without a symbol, or named
    /// otherwise. With one, birth still walks the atoms section.
    unnamed_strings: usize,
    /// R-COLOUR-CONST: the colour `(bit, slot)` of each spelling a coloured
    /// atom record names (codegen marks one with `_pad[0] = 1`, `index = bit |
    /// slot << 8`; `perry-codegen` `layout_desc::atom`, `colour_record`).
    #[serde(with = "as_list")]
    colour_of: std::collections::BTreeMap<Vec<u8>, (u32, u32)>,
    /// The spellings of string records `perry_atom_<hex>` defined strongly:
    /// such a record wins the link over codegen's weak coloured one.
    strong_named: std::collections::HashSet<Vec<u8>>,
    /// The colour bits (flags >> 16) each definition of the image string
    /// `perry_image_literal_0_<hex>` carries, by spelling (key-length
    /// spellings only); `u32::MAX` for a definition whose bytes the census
    /// cannot read.
    #[serde(with = "as_list")]
    image_colours: std::collections::HashMap<Vec<u8>, std::collections::BTreeSet<u32>>,
}

const CENSUS_VERSION: u32 = 1;

/// A map as a list of pairs: a JSON object has only text for keys.
mod as_list {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub(super) fn serialize<'a, M, K, V, S>(map: &'a M, to: S) -> Result<S::Ok, S::Error>
    where
        &'a M: IntoIterator<Item = (&'a K, &'a V)>,
        K: Serialize + 'a,
        V: Serialize + 'a,
        S: Serializer,
    {
        to.collect_seq(map)
    }

    pub(super) fn deserialize<'de, M, K, V, D>(from: D) -> Result<M, D::Error>
    where
        M: IntoIterator<Item = (K, V)> + FromIterator<(K, V)>,
        K: Deserialize<'de>,
        V: Deserialize<'de>,
        D: Deserializer<'de>,
    {
        Ok(Vec::<(K, V)>::deserialize(from)?.into_iter().collect())
    }
}

/// A file that notes when it could not be read: the readers of an object take
/// such a failure for a part the object does not have.
struct NotedFile<'a> {
    file: fs::File,
    failed: &'a std::cell::Cell<bool>,
}

impl std::io::Read for NotedFile<'_> {
    fn read(&mut self, to: &mut [u8]) -> std::io::Result<usize> {
        let read = self.file.read(to);
        self.failed.set(self.failed.get() || read.is_err());
        read
    }
}

impl std::io::Seek for NotedFile<'_> {
    fn seek(&mut self, to: std::io::SeekFrom) -> std::io::Result<u64> {
        let at = self.file.seek(to);
        self.failed.set(self.failed.get() || at.is_err());
        at
    }
}

impl AtomCensus {
    /// The inputs `next` counted, read after these.
    fn add(&mut self, next: &Self) {
        let Self {
            spellings,
            unnamed,
            entry_layouts,
            named,
            coloured,
            unnamed_strings,
            colour_of,
            strong_named,
            image_colours,
        } = next;
        self.unnamed += unnamed;
        self.unnamed_strings += unnamed_strings;
        self.entry_layouts.extend(entry_layouts);
        for (all, more) in [
            (&mut self.spellings, spellings),
            (&mut self.strong_named, strong_named),
        ] {
            for spelling in more {
                if !all.contains(spelling) {
                    all.insert(spelling.clone());
                }
            }
        }
        for (all, more) in [(&mut self.named, named), (&mut self.coloured, coloured)] {
            for spelling in more {
                if !all.contains(spelling) {
                    all.insert(spelling.clone());
                }
            }
        }
        for (spelling, colour) in colour_of {
            self.colour_of.insert(spelling.clone(), *colour);
        }
        for (spelling, colours) in image_colours {
            match self.image_colours.get_mut(spelling) {
                Some(all) => all.extend(colours),
                None => {
                    self.image_colours.insert(spelling.clone(), colours.clone());
                }
            }
        }
    }

    /// The records of one object's atoms sections (ELF `perry_atoms`, Mach-O
    /// `__perry_atoms`, COFF `.perryatm$m`).
    fn add_object<'d, R: object::ReadRef<'d>>(&mut self, file: &object::File<'d, R>) {
        use object::{Object, ObjectSection, ObjectSymbol, SymbolKind};
        self.add_image_colours(file);
        let mut records = std::collections::HashMap::new();
        let mut relocated: std::collections::HashMap<_, std::collections::HashSet<u64>> =
            std::collections::HashMap::new();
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
            // The string words a relocation fills (an object's addresses are
            // relocations; its bytes hold zero).
            relocated.insert(
                section.index(),
                section.relocations().map(|(at, _)| at).collect(),
            );
        }
        if records.is_empty() {
            return;
        }
        // R-ATOM-PLACED: the record offsets of each section a symbol names.
        let mut named_at: std::collections::HashMap<_, std::collections::HashSet<u64>> =
            std::collections::HashMap::new();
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
            let section = file.section_by_index(index).ok();
            let offset = section
                .as_ref()
                .map_or(0, |s| symbol.address().wrapping_sub(s.address()));
            named_at.entry(index).or_default().insert(offset);
            let is_string = section
                .as_ref()
                .is_some_and(|s| record_is_string(s, &relocated[&index], offset));
            let bare = name.strip_prefix('_').unwrap_or(name);
            let bare = if bare.starts_with("perry_atom_") || bare.starts_with("perry_colour_atom_")
            {
                bare
            } else {
                name
            };
            if is_string {
                let spelling = bare
                    .strip_prefix("perry_atom_")
                    .or_else(|| bare.strip_prefix("perry_colour_atom_"))
                    .and_then(hex_spelling);
                if let (Some(spelling), Some(section)) = (spelling, section.as_ref())
                    && let Some(colour) = record_colour(section, offset, file.is_little_endian())
                {
                    self.colour_of.insert(spelling, colour);
                }
            }
            match bare.strip_prefix("perry_atom_").and_then(hex_spelling) {
                Some(spelling) => {
                    if is_string {
                        self.named.insert(spelling.clone());
                        if !symbol.is_weak() {
                            self.strong_named.insert(spelling.clone());
                        }
                    }
                    if spelling.len() > 1 {
                        self.spellings.insert(spelling);
                    }
                }
                None => {
                    match bare
                        .strip_prefix("perry_colour_atom_")
                        .and_then(hex_spelling)
                    {
                        Some(spelling) if is_string => {
                            self.coloured.insert(spelling);
                        }
                        _ if is_string => self.unnamed_strings += 1,
                        _ => {}
                    }
                    let mut marked = vec![1u8];
                    marked.extend_from_slice(bare.as_bytes());
                    self.spellings.insert(marked);
                }
            }
        }
        for (&index, (count, named)) in &records {
            self.unnamed += count.saturating_sub(*named) as usize;
            if count > named {
                let Ok(section) = file.section_by_index(index) else {
                    self.unnamed_strings += 1;
                    continue;
                };
                let at = named_at.get(&index);
                let relocated = &relocated[&index];
                self.unnamed_strings += (0..*count)
                    .map(|i| i * perry_abi::STATIC_ATOM_RECORD_BYTES)
                    .filter(|offset| !at.is_some_and(|at| at.contains(offset)))
                    .filter(|&offset| record_is_string(&section, relocated, offset))
                    .count();
            }
        }
    }

    /// R-COLOUR-CONST: the colour bits of every definition of an image
    /// string of a key-length spelling in `file`'s strings section (ELF
    /// `perry_strings`, Mach-O `__perry_strings`, COFF `.perrystr$m`).
    fn add_image_colours<'d, R: object::ReadRef<'d>>(&mut self, file: &object::File<'d, R>) {
        use object::{Object, ObjectSection, ObjectSymbol};
        // The string header's flags word: after the GC header (8 bytes) and
        // four `u32` (utf16_len, byte_len, capacity, refcount).
        const FLAGS_AT: u64 = 24;
        for symbol in file.symbols().filter(|s| s.is_definition()) {
            let Ok(name) = symbol.name() else {
                continue;
            };
            let bare = name.strip_prefix('_').unwrap_or(name);
            let Some(spelling) = bare
                .strip_prefix("perry_image_literal_0_")
                .filter(|hex| hex.len() <= 2 * KEY_MAX_BYTES)
                .and_then(hex_spelling)
            else {
                continue;
            };
            let flags = symbol
                .section_index()
                .and_then(|index| file.section_by_index(index).ok())
                .and_then(|section| {
                    let word = section
                        .data_range(symbol.address() + FLAGS_AT, 4)
                        .ok()
                        .flatten()?;
                    let word: [u8; 4] = word.try_into().ok()?;
                    Some(if file.is_little_endian() {
                        u32::from_le_bytes(word)
                    } else {
                        u32::from_be_bytes(word)
                    })
                });
            self.image_colours
                .entry(spelling)
                .or_default()
                .insert(flags.map_or(u32::MAX, |flags| flags >> 16));
        }
    }

    /// R-COLOUR-CONST: the program's coloured keys as the linked image holds
    /// them, the colouring the agent's seed computed from the atoms section:
    /// - a coloured record's colour reaches the section unless a strong
    ///   `perry_atom_<hex>` record of the spelling wins over codegen's weak one
    ///   and no colour record (`perry_colour_atom_<hex>`, a name only codegen
    ///   defines) keeps it;
    /// - the key's atom is the string of its atom image entry (or, one byte,
    ///   the one-character string): a spelling neither has no atom with the
    ///   colour;
    /// - flagless unless every definition of the spelling's image string
    ///   carries exactly the colour in its flags (whichever the link keeps, a
    ///   flagged one then answers from its flags; an unread one counts as
    ///   flagless, which answers the same).
    fn colours(
        &self,
        keys: &std::collections::BTreeSet<(bool, Vec<u8>)>,
    ) -> Vec<perry_codegen::stubs::ColourRow> {
        self.colour_of
            .iter()
            .filter(|(bytes, _)| match bytes.len() {
                0 => false,
                1 => bytes[0] < 0x80,
                _ => keys.contains(&(false, bytes.to_vec())),
            })
            .filter(|(bytes, _)| {
                self.coloured.contains(*bytes) || !self.strong_named.contains(*bytes)
            })
            .map(|(bytes, &(bit, slot))| {
                let flags = (bit + 1) | (slot << 8);
                let flagged = self
                    .image_colours
                    .get(bytes)
                    .is_some_and(|seen| seen.len() == 1 && seen.contains(&flags));
                perry_codegen::stubs::ColourRow {
                    bit,
                    slot,
                    bytes: bytes.clone(),
                    flagless: !flagged,
                }
            })
            .collect()
    }

    /// R-ATOM-PLACED: the image's rows are every atom birth tables beyond
    /// the one-character strings and the entries of `keys`: every string
    /// record is named by its spelling, and every colour record's spelling
    /// is an entry's (the table's atom of it is the key's image string).
    fn places_every_atom(&self, keys: &std::collections::BTreeSet<(bool, Vec<u8>)>) -> bool {
        let entries: std::collections::HashSet<&[u8]> =
            keys.iter().map(|(_, bytes)| bytes.as_slice()).collect();
        self.unnamed_strings == 0
            && self
                .coloured
                .iter()
                .all(|bytes| bytes.len() <= 1 || entries.contains(bytes.as_slice()))
    }

    /// Every member of the runtime `archives`; a member that two archives
    /// both hold (the stdlib archive embeds the runtime crate's objects under
    /// the same member names) is read once, so the answer kept between runs is
    /// about the list. False without a readable archive.
    fn add_archives(&mut self, archives: &[PathBuf]) -> bool {
        let question = archive_answers::Question {
            name: "atoms",
            version: CENSUS_VERSION,
            given: String::new(),
            archives,
        };
        let (census, read_any) = archive_answers::kept(&question, || {
            let mut census = Self::default();
            let (read_any, whole) = census.read_archives(archives);
            ((census, read_any), whole)
        });
        self.add(&census);
        read_any
    }

    /// Whether an archive could be read, and whether all of all of them was.
    fn read_archives(&mut self, archives: &[PathBuf]) -> (bool, bool) {
        let mut seen = std::collections::HashSet::new();
        let mut read_any = false;
        let failed = std::cell::Cell::new(false);
        for archive in archives {
            let Ok(file) = fs::File::open(archive) else {
                failed.set(true);
                continue;
            };
            let data = object::ReadCache::new(NotedFile {
                file,
                failed: &failed,
            });
            let Ok(members) = object::read::archive::ArchiveFile::parse(&data) else {
                failed.set(true);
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
        (read_any, !failed.get())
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
    data: &'d object::ReadCache<NotedFile<'_>>,
    archive: &object::read::archive::ArchiveFile<'d, &'d object::ReadCache<NotedFile<'_>>>,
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

/// Whether the atom record at `offset` of `section` is a string atom (its
/// `kind` byte, after the hash and the string address, is
/// `ATOM_KIND_STRING`) naming a string: its string word is filled by a
/// relocation (in `relocated`) or holds an address. A string-kind record
/// whose word is null names no string (the section's sentinel record):
/// birth tables no atom for it. A record the section's bytes do not hold
/// counts as a string (the image cannot vouch for it).
fn record_is_string<'d, 'f, R: object::ReadRef<'d>>(
    section: &object::Section<'d, 'f, R>,
    relocated: &std::collections::HashSet<u64>,
    offset: u64,
) -> bool {
    use object::ObjectSection;
    const STRING_AT: u64 = 8;
    const KIND_AT: u64 = 16;
    let Ok(Some(record)) = section.data_range(section.address() + offset, KIND_AT + 1) else {
        return true;
    };
    record[KIND_AT as usize] == perry_abi::ATOM_KIND_STRING
        && (relocated.contains(&(offset + STRING_AT))
            || record[STRING_AT as usize..KIND_AT as usize]
                .iter()
                .any(|&b| b != 0))
}

/// The longest spelling the program colours (perry-codegen
/// `layout_families_colouring`).
const KEY_MAX_BYTES: usize = 64;

/// R-COLOUR-CONST: the colour `(bit, slot)` of the coloured atom record at
/// `offset` of `section` (`_pad[0]`, after the kind byte, is 1; `index`, the
/// `u32` after the padding, is `bit | slot << 8`). None for any other record.
fn record_colour<'d, 'f, R: object::ReadRef<'d>>(
    section: &object::Section<'d, 'f, R>,
    offset: u64,
    little_endian: bool,
) -> Option<(u32, u32)> {
    use object::ObjectSection;
    const MARK_AT: usize = 17;
    const INDEX_AT: usize = 20;
    let record = section
        .data_range(
            section.address() + offset,
            perry_abi::STATIC_ATOM_RECORD_BYTES,
        )
        .ok()
        .flatten()?;
    if record[MARK_AT] != 1 {
        return None;
    }
    let word: [u8; 4] = record[INDEX_AT..INDEX_AT + 4].try_into().ok()?;
    let index = if little_endian {
        u32::from_le_bytes(word)
    } else {
        u32::from_be_bytes(word)
    };
    Some((index & 0xFF, index >> 8))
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

    /// An object holding `records` (LLVM global definitions) in an ELF
    /// `perry_atoms` section, read by the census.
    fn census_of(records: &[&str]) -> AtomCensus {
        let mut ll = String::from("@text = private constant [4 x i8] c\"abc\\00\", align 8\n");
        for record in records {
            ll.push_str(record);
            ll.push_str(", section \"perry_atoms\", align 8\n");
        }
        // Kept like the runtime's `#[used]` records: an unreferenced private
        // or internal global is otherwise dropped before the object is written.
        let used: Vec<String> = records
            .iter()
            .map(|r| format!("ptr {}", r.split(' ').next().unwrap()))
            .collect();
        ll.push_str(&format!(
            "@llvm.used = appending global [{} x ptr] [{}], section \"llvm.metadata\"\n",
            used.len(),
            used.join(", ")
        ));
        let bytes =
            perry_codegen::linker::compile_ll_to_object(&ll, Some("x86_64-unknown-linux-gnu"))
                .expect("records compile");
        let file = object::File::parse(&*bytes).expect("an object");
        let mut census = AtomCensus::default();
        census.add_object(&file);
        census
    }

    const STRING: &str = "{ i64, ptr, i8, [3 x i8], i32 } { i64 1, ptr @text, i8 0, [3 x i8] zeroinitializer, i32 0 }";
    const NULL_STRING: &str = "{ i64, ptr, i8, [3 x i8], i32 } { i64 0, ptr null, i8 0, [3 x i8] zeroinitializer, i32 0 }";
    const WELL_KNOWN: &str = "{ i64, ptr, i8, [3 x i8], i32 } { i64 1, ptr null, i8 1, [3 x i8] zeroinitializer, i32 1 }";

    /// R-ATOM-PLACED: a string record named by its spelling is a row the
    /// image names; a string record without a name the image could refer to
    /// keeps the atoms section walk (not complete); a symbol record never
    /// counts. A colour record's spelling must be an entry's.
    #[test]
    fn the_image_places_every_atom_only_when_every_string_record_is_named() {
        let keys: std::collections::BTreeSet<(bool, Vec<u8>)> =
            [(false, b"name".to_vec())].into_iter().collect();
        let named = format!("@perry_atom_637764 = global {STRING}");
        let census = census_of(&[&named, &format!("@wk = private global {WELL_KNOWN}")]);
        assert!(census.named.contains(b"cwd".as_slice()));
        assert_eq!(census.unnamed_strings, 0);
        assert!(census.places_every_atom(&keys));

        let census = census_of(&[&named, &format!("@sentinel = private global {NULL_STRING}")]);
        assert_eq!(
            census.unnamed_strings, 0,
            "a string-kind record naming no string"
        );
        assert!(census.places_every_atom(&keys));

        let census = census_of(&[&named, &format!("@anon = private global {STRING}")]);
        assert_eq!(census.unnamed_strings, 1, "an unnamed string record");
        assert!(!census.places_every_atom(&keys));

        let census = census_of(&[&named, &format!("@other = internal global {STRING}")]);
        assert_eq!(census.unnamed_strings, 1, "a string record named otherwise");
        assert!(!census.places_every_atom(&keys));

        let coloured = format!("@perry_colour_atom_6e616d65 = global {STRING}");
        let census = census_of(&[&named, &coloured]);
        assert!(census.places_every_atom(&keys), "a key's colour record");
        let stray = format!("@perry_colour_atom_6f74686572 = global {STRING}");
        let census = census_of(&[&named, &stray]);
        assert!(
            !census.places_every_atom(&keys),
            "a colour record of no key"
        );
    }

    /// Add one object of `globals` (LLVM global definitions, each with its
    /// section) to `census`.
    fn add_globals(census: &mut AtomCensus, globals: &[(&str, &str)]) {
        let mut ll = String::from("@text = private constant [4 x i8] c\"abc\\00\", align 8\n");
        for (global, section) in globals {
            ll.push_str(&format!("{global}, section \"{section}\", align 8\n"));
        }
        let used: Vec<String> = globals
            .iter()
            .map(|(g, _)| format!("ptr {}", g.split(' ').next().unwrap()))
            .collect();
        ll.push_str(&format!(
            "@llvm.used = appending global [{} x ptr] [{}], section \"llvm.metadata\"\n",
            used.len(),
            used.join(", ")
        ));
        let bytes =
            perry_codegen::linker::compile_ll_to_object(&ll, Some("x86_64-unknown-linux-gnu"))
                .expect("globals compile");
        census.add_object(&object::File::parse(&*bytes).expect("an object"));
    }

    /// A coloured atom record of colour `(bit, slot)`.
    fn coloured_record(name: &str, linkage: &str, bit: u32, slot: u32) -> String {
        format!(
            "@{name} = {linkage} global {{ i64, ptr, i8, [3 x i8], i32 }} {{ i64 1, ptr @text, i8 0, [3 x i8] [i8 1, i8 0, i8 0], i32 {} }}",
            bit | (slot << 8)
        )
    }

    /// An image string of `text` (4 bytes) with string flags `flags`.
    fn image_string(hex: &str, text: &str, linkage: &str, flags: u32) -> String {
        format!(
            "@perry_image_literal_0_{hex} = {linkage} constant {{ i8, i8, i16, i32, i32, i32, i32, i32, i32, [5 x i8], i64 }} {{ i8 3, i8 21, i16 18765, i32 48, i32 4, i32 4, i32 4, i32 0, i32 {flags}, [5 x i8] c\"{text}\\00\", i64 0 }}"
        )
    }

    /// R-COLOUR-CONST: a coloured record's key is a row with its colour; it
    /// is flagged only while every definition of its image string carries the
    /// colour; a strong record of the spelling (the runtime's) takes the
    /// colour out of the section unless a colour record keeps it; a key with
    /// no entry has no row, a one-byte key has one.
    #[test]
    fn the_colour_rows_are_the_coloured_keys_the_linked_section_keeps() {
        let keys: std::collections::BTreeSet<(bool, Vec<u8>)> =
            [(false, b"name".to_vec()), (false, b"cwds".to_vec())]
                .into_iter()
                .collect();
        let flagged = 28 | (4 << 16) | (1 << 24);
        let program = [
            (
                coloured_record("perry_atom_6e616d65", "weak_odr", 3, 1),
                "perry_atoms",
            ),
            (
                coloured_record("perry_atom_78", "weak_odr", 5, 2),
                "perry_atoms",
            ),
            (
                coloured_record("perry_atom_6f746872", "weak_odr", 6, 0),
                "perry_atoms",
            ),
            (
                image_string("6e616d65", "name", "weak_odr", flagged),
                "perry_strings",
            ),
        ];
        let program: Vec<(&str, &str)> = program.iter().map(|(g, s)| (g.as_str(), *s)).collect();
        let mut census = AtomCensus::default();
        add_globals(&mut census, &program);
        let row = |bytes: &[u8], bit, slot, flagless| perry_codegen::stubs::ColourRow {
            bit,
            slot,
            bytes: bytes.to_vec(),
            flagless,
        };
        assert_eq!(
            census.colours(&keys),
            vec![row(b"name", 3, 1, false), row(b"x", 5, 2, true)],
            "every image of name is coloured; x is the runtime's character"
        );
        // The runtime's image of the same spelling, without the colour.
        let runtime = image_string("6e616d65", "name", "weak_odr", 28);
        add_globals(&mut census, &[(runtime.as_str(), "perry_strings")]);
        assert_eq!(census.colours(&keys)[0], row(b"name", 3, 1, true));
        // A strong runtime record of cwds wins over codegen's coloured one...
        let mut census = AtomCensus::default();
        let cwds = coloured_record("perry_atom_63776473", "weak_odr", 7, 0);
        add_globals(&mut census, &[(cwds.as_str(), "perry_atoms")]);
        let strong = "@perry_atom_63776473 = global { i64, ptr, i8, [3 x i8], i32 } { i64 1, ptr @text, i8 0, [3 x i8] zeroinitializer, i32 0 }";
        add_globals(&mut census, &[(strong, "perry_atoms")]);
        assert!(
            census.colours(&keys).is_empty(),
            "the colour does not reach the section"
        );
        // ...unless the colour record keeps it.
        let record = coloured_record("perry_colour_atom_63776473", "weak_odr", 7, 0);
        add_globals(&mut census, &[(record.as_str(), "perry_atoms")]);
        assert_eq!(census.colours(&keys), vec![row(b"cwds", 7, 0, true)]);
    }

    /// The censuses of single objects, added in link order, are the census of
    /// all of them: the later object's colour of a spelling counts.
    #[test]
    fn a_census_adds_up_from_the_objects() {
        let strong = "@perry_atom_63776473 = global { i64, ptr, i8, [3 x i8], i32 } { i64 1, ptr @text, i8 0, [3 x i8] zeroinitializer, i32 0 }";
        let globals = [
            (
                coloured_record("perry_atom_63776473", "weak_odr", 7, 0),
                "perry_atoms",
            ),
            (strong.to_string(), "perry_atoms"),
            (
                coloured_record("perry_colour_atom_63776473", "weak_odr", 6, 1),
                "perry_atoms",
            ),
            (
                image_string("63776473", "cwds", "weak_odr", 28 << 16),
                "perry_strings",
            ),
            (
                image_string("63776473", "cwds", "weak_odr", 29 << 16),
                "perry_strings",
            ),
            (format!("@anonymous = global {STRING}"), "perry_atoms"),
        ];
        let mut all = AtomCensus::default();
        let mut sum = AtomCensus::default();
        for (global, section) in &globals {
            let global = [(global.as_str(), *section)];
            add_globals(&mut all, &global);
            let mut one = AtomCensus::default();
            add_globals(&mut one, &global);
            sum.add(&one);
        }
        assert_eq!(sum, all);
        // What an archive said is written down and read back between runs.
        all.entry_layouts.insert((16, 8));
        all.colour_of.insert(vec![0xff], (1, 2));
        let text = serde_json::to_string(&all).unwrap();
        assert_eq!(serde_json::from_str::<AtomCensus>(&text).unwrap(), all);
        assert_eq!(sum.colour_of[&b"cwds"[..]], (6, 1));
        assert_eq!(sum.image_colours[&b"cwds"[..]].len(), 2);
        assert!(sum.strong_named.contains(&b"cwds"[..]) && sum.unnamed_strings == 1);
    }

    /// A session keeps the censuses of the program it linked last, also when
    /// one of its objects cannot be read.
    #[test]
    fn the_census_of_an_object_that_left_is_forgotten() {
        let dir = tempfile::tempdir().unwrap();
        let object = |name: &str| {
            let bytes = perry_codegen::linker::compile_ll_to_object(
                "@object = global i32 0\n",
                Some("x86_64-unknown-linux-gnu"),
            );
            let path = dir.path().join(name);
            fs::write(&path, bytes.unwrap()).unwrap();
            path
        };
        let (a, b, gone) = (object("a.o"), object("b.o"), dir.path().join("gone.o"));
        let kept = AtomCensuses::default();
        let build = |objects: &[&PathBuf]| {
            let objects: Vec<_> = objects.iter().map(|path| path.to_path_buf()).collect();
            let names: Vec<_> = objects
                .iter()
                .map(|path| Some(path.display().to_string()))
                .collect();
            let mut census = LinkCensus::default();
            let complete = census.add_objects(&objects, &names, Some(&kept)).unwrap();
            kept.finish("atom census", |input| census.used.contains(input));
            complete
        };
        assert!(build(&[&a, &b]));
        assert!(kept.keeps(&a) && kept.keeps(&b));
        assert!(build(&[&b]));
        assert!(!kept.keeps(&a) && kept.keeps(&b));
        assert!(!build(&[&a, &gone, &b]));
        assert!(kept.keeps(&a) && !kept.keeps(&gone) && !kept.keeps(&b));
    }

    /// Only a census of all that the archives hold may be kept.
    #[test]
    fn a_census_says_whether_it_read_every_archive() {
        let dir = tempfile::tempdir().unwrap();
        let (good, gone) = (dir.path().join("a.a"), dir.path().join("gone.a"));
        fs::write(&good, "!<arch>\n").unwrap();
        let read = |archives: &[&PathBuf]| {
            let archives: Vec<PathBuf> = archives.iter().map(|path| path.to_path_buf()).collect();
            AtomCensus::default().read_archives(&archives)
        };
        assert_eq!(read(&[&good]), (true, true));
        assert_eq!(read(&[&good, &gone]), (true, false));
        let junk = dir.path().join("junk.a");
        fs::write(&junk, "junk").unwrap();
        assert_eq!(read(&[&good, &junk]), (true, false));
        assert_eq!(read(&[&good, &dir.path().to_path_buf()]), (true, false));

        // A file that opens and cannot be read. Windows opens no directory.
        let failed = std::cell::Cell::new(false);
        let file = fs::OpenOptions::new().write(true).open(&junk).unwrap();
        let mut file = NotedFile {
            file,
            failed: &failed,
        };
        assert!(std::io::Read::read(&mut file, &mut [0]).is_err() && failed.get());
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
