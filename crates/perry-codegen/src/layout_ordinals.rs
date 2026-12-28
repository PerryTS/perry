//! Compiler-only whole-image layout plan. Never emitted as an ID-to-row table.
//!
//! Identity assignment stays in static_shape_ids. This plan assigns physical
//! static rows from full keys, independently of identity hash slots and section
//! order. Every package in an image receives the same Arc.
use crate::read_log::{self, Query, hash_of};
use std::collections::{BTreeMap, HashMap};

pub(crate) mod word_cells;
pub(crate) use word_cells::{StaticWord, sort_by_number};

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LayoutKey {
    Native(String),
    Identity(u32, crate::BirthShape),
    Descriptor {
        module: String,
        symbol: String,
        content: Vec<u8>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LayoutRole {
    Native,
    ClassFamily,
    /// Runtime and realm descriptor values, directly indexed on first touch.
    LazyImage,
    OtherStatic,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct OrdinalInput {
    pub key: LayoutKey,
    pub requested_shape_id: u32,
    pub band: u8,
    pub proto_kind: u8,
    pub role: LayoutRole,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct OrdinalEntry {
    pub key: LayoutKey,
    pub ordinal: u32,
    pub requested_shape_id: u32,
    pub band: u8,
    pub proto_kind: u8,
    pub role: LayoutRole,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ProgramLayoutOrdinals {
    pub entries: Vec<OrdinalEntry>,
    pub lazy_first: u32,
    pub lazy_count: u32,
    pub family_first: u32,
    pub family_count: u32,
    pub prototype_serial_end: u64,
    /// Program identities whose content is the declared empty ordinary
    /// layout's facts: they name the native row and get no static row, so no
    /// image record with those facts is published in front of the seed.
    pub empty_ordinary: Vec<u32>,
    /// R-CLASS-ROW: the classes (ids, sorted) whose birth records the seed
    /// unit may publish: one module defines the class, and its instances'
    /// prototype identity is the class's own (a specialization shares its
    /// generic's, which only module init registers).
    pub class_rows: Vec<u32>,
    /// R-CLASS-DECL-IMAGE: the compiled classes (ids below 2^16, sorted)
    /// whose declaration constant the program table's declaration array
    /// names; module init registers none of them. Empty for a catalog-only
    /// (`dynamic_layouts`) image, whose modules keep the registration call.
    pub class_decls: Vec<u32>,
    /// The ids of `class_decls` (sorted) whose declaration publishes an
    /// unbuilt holder word (a declared class: [`declaration_surfaced`]).
    pub surfaced_classes: Vec<u32>,
    /// `--native-dynamic-layouts`: a catalog-only image (a native host's
    /// classic Script or worker image, run on an agent whose program image is
    /// the application's) whose class layouts are published dynamically; not
    /// an image build for [`image_plan_active`].
    pub dynamic_layouts: bool,
    /// Module units name a layout word by its cell instead of an immediate
    /// (`word_cells`): a debug build of an executable.
    pub word_cells: bool,
    /// Rows an application image reserves for separately compiled
    /// `--native-dynamic-layouts` images (`--native-layout-worker-rows`), and
    /// how many of them lie in its family block. Zero for every other plan.
    pub reserved: WorkerReservation,
    /// [`Self::cache_key`], computed on the first call.
    pub key: PlanKey,
}

/// The digest of the plan it sits in. Not part of the plan's value: a copy
/// starts without one, so a copy that is then changed gets its own.
#[derive(Default)]
pub struct PlanKey(std::sync::OnceLock<String>);

impl Clone for PlanKey {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl PartialEq for PlanKey {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for PlanKey {}

impl std::hash::Hash for PlanKey {
    fn hash<H: std::hash::Hasher>(&self, _: &mut H) {}
}

impl std::fmt::Debug for PlanKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PlanKey")
    }
}

/// What an application image sets aside, in its own row space, for the images
/// compiled against it later. `families <= rows`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct WorkerReservation {
    pub rows: u32,
    pub families: u32,
}

/// The application image's row space as a dynamic-layout image needs it
/// (the `--native-layout-bands` receipt): the application's whole family
/// block, and the two disjoint absolute row ranges its worker images own.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LayoutBands {
    /// The application header's family block (its own families plus the
    /// reserved worker families).
    pub family_first: u32,
    pub family_count: u32,
    /// Worker class-family rows: the tail of the family block.
    pub worker_family_first: u32,
    pub worker_family_count: u32,
    /// Worker other static rows: the tail of the application's row space.
    pub worker_other_first: u32,
    pub worker_other_count: u32,
}

impl ProgramLayoutOrdinals {
    /// Native inputs are already in ABI catalog order (intrinsics, weak
    /// collections, then sorted descriptors). No independently maintained count.
    pub fn assign(
        native: impl IntoIterator<Item = OrdinalInput>,
        program: impl IntoIterator<Item = OrdinalInput>,
    ) -> Result<Self, String> {
        let mut entries = Vec::new();
        let mut seen = BTreeMap::new();
        for input in native {
            if input.role != LayoutRole::Native || !matches!(input.key, LayoutKey::Native(_)) {
                return Err("native catalog contains a non-native entry".into());
            }
            if seen.insert(input.key.clone(), input.clone()).is_some() {
                return Err("duplicate native catalog key".into());
            }
            Self::append(&mut entries, input)?;
        }
        let lazy_first = entries.len() as u32;
        let native_empty = seen.contains_key(&LayoutKey::Native(EMPTY_ORDINARY_NATIVE.into()));
        let mut empty_ordinary = Vec::new();
        let mut sorted = BTreeMap::new();
        for input in program {
            if input.role == LayoutRole::Native || matches!(input.key, LayoutKey::Native(_)) {
                return Err("program entry cannot extend the native catalog".into());
            }
            if let LayoutKey::Identity(identity, shape) = &input.key {
                if native_empty
                    && input.role == LayoutRole::OtherStatic
                    && shape.is_empty_ordinary()
                {
                    if *identity == 0 || *identity != input.requested_shape_id {
                        return Err("identity key disagrees with requested identity".into());
                    }
                    if !empty_ordinary.contains(identity) {
                        empty_ordinary.push(*identity);
                    }
                    continue;
                }
            }
            if let LayoutKey::Identity(identity, _) = &input.key {
                if *identity == 0 || *identity != input.requested_shape_id {
                    return Err("identity key disagrees with requested identity".into());
                }
            }
            if let Some(previous) = sorted.insert(input.key.clone(), input.clone()) {
                if previous != input {
                    return Err("same full layout key has conflicting tags or role".into());
                }
            }
        }
        // A requested identity owns precisely one content.
        let mut identities = BTreeMap::new();
        for input in sorted.values() {
            if input.requested_shape_id != 0 {
                if let Some(old) = identities.insert(input.requested_shape_id, &input.key) {
                    if old != &input.key {
                        return Err("requested identity names distinct full contents".into());
                    }
                }
            }
        }
        for input in sorted.values().filter(|i| i.role == LayoutRole::LazyImage) {
            Self::append(&mut entries, input.clone())?;
        }
        let lazy_count = entries.len() as u32 - lazy_first;
        let family_first = entries.len() as u32;
        let family = |i: &&OrdinalInput| {
            i.role == LayoutRole::ClassFamily && i.band == 0 && i.proto_kind == 0
        };
        for input in sorted.values().filter(family) {
            Self::append(&mut entries, input.clone())?;
        }
        let family_count = entries.len() as u32 - family_first;
        for input in sorted
            .values()
            .filter(|i| !family(i) && i.role != LayoutRole::LazyImage)
        {
            Self::append(&mut entries, input.clone())?;
        }
        Ok(Self {
            entries,
            lazy_first,
            lazy_count,
            family_first,
            family_count,
            prototype_serial_end: perry_abi::intrinsic_serials::FIRST_DYNAMIC_PROTOTYPE_SERIAL,
            empty_ordinary,
            class_rows: Vec::new(),
            class_decls: Vec::new(),
            surfaced_classes: Vec::new(),
            dynamic_layouts: false,
            word_cells: false,
            reserved: WorkerReservation::default(),
            key: PlanKey::default(),
        })
    }

    /// [`Self::assign`] for an application image that reserves `reserved` rows
    /// for worker images: `families` of them end its family block, the rest end
    /// its row space. The application's own rows keep their order; only the
    /// rows after the family block move up by `families`.
    pub fn assign_reserved(
        native: impl IntoIterator<Item = OrdinalInput>,
        program: impl IntoIterator<Item = OrdinalInput>,
        reserved: WorkerReservation,
    ) -> Result<Self, String> {
        let mut plan = Self::assign(native, program)?;
        if reserved.families > reserved.rows {
            return Err("worker layout families exceed the worker layout rows".into());
        }
        if reserved == WorkerReservation::default() {
            return Ok(plan);
        }
        let family_end = plan.family_first + plan.family_count;
        for entry in plan.entries.iter_mut().filter(|e| e.ordinal >= family_end) {
            entry.ordinal += reserved.families;
            encode_layout_word(entry.ordinal, entry.band, entry.proto_kind)?;
        }
        plan.family_count += reserved.families;
        plan.reserved = reserved;
        // The whole space, reservation included, must stay encodable.
        encode_layout_word(plan.static_rows() - 1, 0, 0)?;
        Ok(plan)
    }

    /// The bands a worker image compiled against this application plan owns.
    pub fn bands(&self) -> LayoutBands {
        let app_end = self.entries.len() as u32 + self.reserved.families;
        LayoutBands {
            family_first: self.family_first,
            family_count: self.family_count,
            worker_family_first: self.family_first + self.family_count - self.reserved.families,
            worker_family_count: self.reserved.families,
            worker_other_first: app_end,
            worker_other_count: self.reserved.rows - self.reserved.families,
        }
    }

    /// The plan of a `--native-dynamic-layouts` image whose static layouts
    /// live in the worker bands of the application image `bands` describes:
    /// its class families take the family band, its other rows the other band,
    /// each in the order [`Self::assign`] gives. Rows stay static words; the
    /// image's family tests are the application's. A band it overflows is an
    /// error at compile time.
    pub fn assign_in_bands(
        native: impl IntoIterator<Item = OrdinalInput>,
        program: impl IntoIterator<Item = OrdinalInput>,
        bands: LayoutBands,
    ) -> Result<Self, String> {
        let mut plan = Self::assign(native, program)?;
        if plan.lazy_count != 0 {
            return Err("a dynamic-layout image cannot own lazy image rows".into());
        }
        let own_end = plan.family_first + plan.family_count;
        let families = plan.family_count;
        let others = plan.entries.len() as u32 - own_end;
        if families > bands.worker_family_count {
            return Err(format!(
                "this image needs {families} static class-family layout row(s) but the application image reserved {} (--native-layout-worker-families)",
                bands.worker_family_count
            ));
        }
        if others > bands.worker_other_count {
            return Err(format!(
                "this image needs {others} other static layout row(s) but the application image reserved {} (--native-layout-worker-rows minus families)",
                bands.worker_other_count
            ));
        }
        let first = plan.family_first;
        for entry in plan.entries.iter_mut().filter(|e| e.ordinal >= first) {
            entry.ordinal = if entry.ordinal < own_end {
                bands.worker_family_first + (entry.ordinal - first)
            } else {
                bands.worker_other_first + (entry.ordinal - own_end)
            };
            encode_layout_word(entry.ordinal, entry.band, entry.proto_kind)?;
        }
        plan.family_first = bands.family_first;
        plan.family_count = bands.family_count;
        plan.dynamic_layouts = true;
        Ok(plan)
    }

    fn append(entries: &mut Vec<OrdinalEntry>, input: OrdinalInput) -> Result<(), String> {
        let ordinal = u32::try_from(entries.len()).map_err(|_| "layout row exhaustion")?;
        // Validate BEFORE inserting; no truncation or wrapping.
        encode_layout_word(ordinal, input.band, input.proto_kind)?;
        entries.push(OrdinalEntry {
            key: input.key,
            ordinal,
            requested_shape_id: input.requested_shape_id,
            band: input.band,
            proto_kind: input.proto_kind,
            role: input.role,
        });
        Ok(())
    }

    pub fn static_rows(&self) -> u32 {
        self.entries.len() as u32 + self.reserved.rows
    }

    /// The static rows by kind, one line (`PERRY_LAYOUT_REPORT`): what each
    /// row of the image is for, so a new kind of row shows as a new count.
    pub fn row_report(&self) -> String {
        use crate::BirthProto;
        let (mut native, mut family, mut desc, mut literal) = (0, 0, 0, 0);
        let (mut class, mut empty, mut completed, mut prototype) = (0, 0, 0, 0);
        for e in &self.entries {
            match (&e.key, e.role) {
                (LayoutKey::Native(_), _) => native += 1,
                (_, LayoutRole::ClassFamily) => family += 1,
                (LayoutKey::Descriptor { .. }, _) => desc += 1,
                (LayoutKey::Identity(_, shape), _) => match shape.proto {
                    BirthProto::Prototype(..) => prototype += 1,
                    _ if shape.is_completed() => completed += 1,
                    BirthProto::Literal => literal += 1,
                    BirthProto::Class(_) if shape.key_count == 0 => empty += 1,
                    BirthProto::Class(_) => class += 1,
                },
            }
        }
        format!(
            "static rows {}: native {native}, family {family}, descriptor {desc}, \
             literal birth {literal}, class birth {class}, empty-key birth {empty}, \
             completed {completed}, prototype {prototype}, reserved {}",
            self.static_rows(),
            self.reserved.rows
        )
    }

    /// Refuse an image whose static rows the runtime of `target_triple`
    /// (`None` is the host) does not accept: it would panic when its first
    /// agent starts. A worker image's rows lie in the application's row
    /// space, so the last row it names counts too.
    pub fn check_static_rows(&self, target_triple: Option<&str>) -> Result<(), String> {
        let triple = target_triple.map_or_else(
            crate::codegen::helpers::default_target_triple,
            str::to_string,
        );
        let limit =
            perry_abi::static_layout_rows_limit(crate::target_layout::target_is_ilp32(&triple));
        let named = self.entries.iter().map(|e| e.ordinal + 1).max();
        let rows = self.static_rows().max(named.unwrap_or(0));
        if rows <= limit {
            return Ok(());
        }
        Err(format!(
            "this program needs {rows} static shape rows, but target `{triple}` accepts at most \
             {limit}. Each distinct object shape in the program takes a row, so it has too many \
             of them to run on this target."
        ))
    }

    pub fn entry(&self, key: &LayoutKey) -> Option<&OrdinalEntry> {
        self.entries.iter().find(|entry| &entry.key == key)
    }

    pub fn identity_word(&self, identity: u32) -> Option<u32> {
        if identity != 0 && self.empty_ordinary.contains(&identity) {
            return self
                .entry(&LayoutKey::Native(EMPTY_ORDINARY_NATIVE.into()))
                .map(OrdinalEntry::word);
        }
        self.entries
            .iter()
            .find(|entry| identity != 0 && entry.requested_shape_id == identity)
            .map(OrdinalEntry::word)
    }

    /// A carried family descriptor's immutable template word. Family emission
    /// always carries its word; OtherStatic inputs can also describe static
    /// metadata whose initializer is zero, so their presence alone is no proof.
    /// Imported symbols are eligible, but ambiguous spellings stay checked.
    pub(crate) fn descriptor_template_word(&self, symbol: &str) -> Option<StaticWord> {
        let mut entries = self.entries.iter().filter(|entry| {
            matches!(
                &entry.key, LayoutKey::Descriptor { symbol: name, .. } if name == symbol
            )
        });
        let first = entries.next()?;
        if first.role != LayoutRole::ClassFamily {
            return None;
        }
        let word = first.word();
        entries
            .all(|other| other.role == LayoutRole::ClassFamily && other.word() == word)
            .then(|| self.descriptor_static_word(first))
    }

    /// The kind of plan: none at all, a dynamic-layout image's, one whose
    /// words have cells.
    fn mode(&self) -> (bool, bool, bool) {
        (
            self.entries.is_empty(),
            self.dynamic_layouts,
            self.word_cells,
        )
    }

    /// The plan as a cache input: the SHA-256 of its full content (every key,
    /// not just content hashes, the header bounds and the entire native
    /// catalog) under the ABI version. Every module of a program asks for the
    /// one shared plan's, so it is computed once ([`PlanKey`]).
    pub fn cache_key(&self) -> String {
        static VERIFY: std::sync::LazyLock<bool> =
            std::sync::LazyLock::new(|| std::env::var("PERRY_INCR_VERIFY").as_deref() == Ok("1"));
        let key = self.key.0.get_or_init(|| self.digest());
        if *VERIFY {
            assert_eq!(*key, self.digest(), "the layout plan changed after its key");
        }
        key.clone()
    }

    fn digest(&self) -> String {
        use sha2::Digest;
        struct Sink(sha2::Sha256);
        impl std::fmt::Write for Sink {
            fn write_str(&mut self, text: &str) -> std::fmt::Result {
                self.0.update(text.as_bytes());
                Ok(())
            }
        }
        let mut sink = Sink(sha2::Sha256::new());
        std::fmt::Write::write_fmt(&mut sink, format_args!("{self:?}"))
            .expect("hashing cannot fail");
        let mut key = format!("layout-word-v{}:", perry_abi::LAYOUT_WORD_ABI_VERSION);
        for byte in sink.0.finalize() {
            key.push_str(&format!("{byte:02x}"));
        }
        key
    }

    /// The `PerryLayoutImageV1` initializer; [`Self::seed_table`] is its
    /// program table.
    pub fn image_initializer(&self) -> String {
        // A dynamic-layout image is catalog-only: its header is the runtime's,
        // whatever rows its words name in the application image's space.
        let (rows, first, count) = if self.dynamic_layouts {
            let r = perry_abi::PerryLayoutImageV1::RUNTIME;
            (r.static_rows, r.family_first, r.family_count)
        } else {
            (self.static_rows(), self.family_first, self.family_count)
        };
        format!(
            "{{ i32 {}, i32 {}, i32 {}, i32 {}, ptr {} }}",
            perry_abi::LAYOUT_WORD_ABI_VERSION,
            rows,
            first,
            count,
            self.seed_table(),
        )
    }

    /// What the image's `program` word names: the seed unit's table, or the
    /// runtime's empty program table (`perry_abi::EMPTY_PROGRAM_TABLE_SYMBOL`)
    /// for a dynamic-layout image, which emits no seed unit.
    pub fn seed_table(&self) -> &'static str {
        if self.dynamic_layouts {
            "@perry_empty_program_table"
        } else {
            "@perry_static_seeds"
        }
    }

    /// The program table's header fields after `count`
    /// (`PerryProgramTableV1`): lazy count, first row, class declaration
    /// end, prototype serial end, span, declaration array, surfaced ids,
    /// their count, padding.
    pub fn table_span_initializer(&self) -> String {
        let lazy = if self.lazy_count == 0 {
            "null"
        } else {
            "@perry_lazy_layouts"
        };
        let (decls, surfaced) = (
            if self.class_decls.is_empty() {
                "null"
            } else {
                CLASS_DECLARATIONS_SYMBOL
            },
            if self.surfaced_classes.is_empty() {
                "null"
            } else {
                SURFACED_CLASSES_SYMBOL
            },
        );
        format!(
            "i32 {}, i32 {}, i32 {}, i64 {}, ptr {lazy}, ptr {decls}, ptr {surfaced}, i32 {}, i32 0",
            self.lazy_count,
            self.lazy_first,
            self.class_decl_end(),
            self.prototype_serial_end,
            self.surfaced_classes.len(),
        )
    }

    /// The length of the program's declaration array: one past its highest
    /// imaged class id.
    pub fn class_decl_end(&self) -> u32 {
        self.class_decls.last().map_or(0, |cid| cid + 1)
    }

    /// The globals the table names for its declaration array and surfaced
    /// ids (empty without imaged classes). Each array element is the class's
    /// hidden declaration constant, defined by the class's module.
    pub fn class_declaration_globals(&self) -> Vec<String> {
        if self.class_decls.is_empty() {
            return Vec::new();
        }
        let mut out: Vec<String> = self
            .class_decls
            .iter()
            .map(|cid| {
                format!(
                    "@{} = external hidden constant i8",
                    class_declaration_symbol(*cid)
                )
            })
            .collect();
        let mut slots = vec!["ptr null".to_owned(); self.class_decl_end() as usize];
        for cid in &self.class_decls {
            slots[*cid as usize] = format!("ptr @{}", class_declaration_symbol(*cid));
        }
        out.push(format!(
            "{CLASS_DECLARATIONS_SYMBOL} = constant [{} x ptr] [{}], align 8",
            slots.len(),
            slots.join(", ")
        ));
        if !self.surfaced_classes.is_empty() {
            out.push(format!(
                "{SURFACED_CLASSES_SYMBOL} = constant [{} x i32] [{}], align 4",
                self.surfaced_classes.len(),
                self.surfaced_classes
                    .iter()
                    .map(|cid| format!("i32 {cid}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        out
    }

    /// R-CLASS-DECL-IMAGE: does the program table name class `cid`'s
    /// declaration (so its module registers none at init)?
    pub fn class_decl_imaged(&self, cid: u32) -> bool {
        self.class_decls.binary_search(&cid).is_ok()
    }
}

impl OrdinalEntry {
    pub fn word(&self) -> u32 {
        encode_layout_word(self.ordinal, self.band, self.proto_kind)
            .expect("validated ordinal entry")
    }
}

/// Does this build name layout words by cells
/// ([`ProgramLayoutOrdinals::word_cells`])? A debug build
/// (`PERRY_LL_OPT_LEVEL=0`) of a 64-bit native executable does. A library's
/// host may bind the layout image before any code of the library runs, so
/// nothing could fill the word fields in time. COFF keeps the numbers until a
/// Windows debug binary has run with cells.
pub fn names_words_by_cell(executable: bool, triple: Option<&str>) -> bool {
    let triple = triple.map_or_else(crate::codegen::default_target_triple, str::to_string);
    build_names_words_by_cell(executable, is_debug_build(), &triple)
}

/// Is this a debug build (`PERRY_LL_OPT_LEVEL=0`, which `--debug` sets)?
pub(crate) fn is_debug_build() -> bool {
    std::env::var("PERRY_LL_OPT_LEVEL").is_ok_and(|level| level.trim() == "0")
}

fn build_names_words_by_cell(executable: bool, debug: bool, triple: &str) -> bool {
    use crate::fn_record::RecordFormat;
    executable
        && debug
        && !triple.contains("wasm")
        && RecordFormat::of(triple) != RecordFormat::Coff
        && !crate::target_layout::target_is_ilp32(triple)
}

/// Checked compiler encoding using the shared perry-abi constants.
pub fn encode_layout_word(row: u32, band: u8, proto_kind: u8) -> Result<u32, String> {
    if row >= perry_abi::LAYOUT_ROW_LIMIT || band >= 3 || proto_kind >= 4 {
        return Err("invalid LayoutWord row, band or prototype kind".into());
    }
    Ok(perry_abi::LayoutWord::new(
        perry_abi::LayoutRow(row),
        u32::from(band),
        u32::from(proto_kind),
    )
    .expect("validated compiler word")
    .0)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn input(symbol: &str, role: LayoutRole, kind: u8) -> OrdinalInput {
        OrdinalInput {
            key: LayoutKey::Descriptor {
                module: "pkg/module".into(),
                symbol: symbol.into(),
                content: symbol.as_bytes().to_vec(),
            },
            requested_shape_id: 0,
            band: 0,
            proto_kind: kind,
            role,
        }
    }

    /// A dynamic-layout image (a native host's classic script or worker image)
    /// names no seed table, so it neither references nor defines the one
    /// `perry_static_seeds` of the image that owns the program rows.
    #[test]
    fn only_a_row_owning_image_names_the_seed_table() {
        let mut plan = ProgramLayoutOrdinals::assign(native_inputs(), Vec::new()).unwrap();
        assert!(
            plan.image_initializer()
                .ends_with(", ptr @perry_static_seeds }")
        );
        plan.dynamic_layouts = true;
        let image = plan.image_initializer();
        assert!(
            image.ends_with(", ptr @perry_empty_program_table }"),
            "{image}"
        );
        assert!(!image.contains("perry_static_seeds"));
    }

    #[test]
    fn exact_raw_word_fixtures_and_checked_limits() {
        for (row, band, kind, expected) in [
            (10, 0, 0, 0x80000000),
            (11, 0, 2, 0x88000001),
            (11, 0, 3, 0x8c000001),
            (11, 1, 1, 0x94000001),
            (0, 1, 3, 0x9ffffff6),
        ] {
            assert_eq!(encode_layout_word(row, band, kind).unwrap(), expected);
        }
        assert_eq!(
            encode_layout_word(10, 0, 0).unwrap() | 0x40000000,
            0xc0000000
        );
        for band in 0..3 {
            for kind in 0..4 {
                let word = encode_layout_word((1 << 26) - 1, band, kind).unwrap();
                assert_eq!(
                    word & 0x03ffffff,
                    (1 << 26) - 1 - perry_abi::LAYOUT_ROW_BIAS
                );
                assert_eq!((word >> 28) & 3, u32::from(band));
                assert_eq!((word >> 26) & 3, u32::from(kind));
            }
        }
        assert!(encode_layout_word(1 << 26, 0, 0).is_err());
        assert!(encode_layout_word(0, 3, 0).is_err());
        assert!(encode_layout_word(0, 0, 4).is_err());
    }

    fn row_of(plan: &ProgramLayoutOrdinals, symbol: &str) -> u32 {
        let word = plan
            .entries
            .iter()
            .find(|e| matches!(&e.key, LayoutKey::Descriptor { symbol: s, .. } if s == symbol))
            .unwrap()
            .word();
        perry_abi::LayoutWord(word).row().0
    }

    fn app_inputs() -> Vec<OrdinalInput> {
        vec![
            input("app_a", LayoutRole::ClassFamily, 0),
            input("app_b", LayoutRole::ClassFamily, 0),
            input("app_c", LayoutRole::OtherStatic, 0),
        ]
    }

    /// An application image and a worker image share one agent: the worker's
    /// rows are static words in the application's reserved bands, disjoint
    /// from the application's rows, and the worker's families lie in the
    /// application header's family block, so one family test covers both.
    #[test]
    fn app_and_worker_images_own_disjoint_rows_and_one_family_block() {
        let reserved = WorkerReservation {
            rows: 6,
            families: 4,
        };
        let app = ProgramLayoutOrdinals::assign_reserved(native_inputs(), app_inputs(), reserved)
            .unwrap();
        let plain = ProgramLayoutOrdinals::assign(native_inputs(), app_inputs()).unwrap();
        // The application's own families keep their rows; its other rows move
        // up by the reserved families.
        assert_eq!(row_of(&app, "app_a"), row_of(&plain, "app_a"));
        assert_eq!(row_of(&app, "app_c"), row_of(&plain, "app_c") + 4);
        assert_eq!(app.static_rows(), plain.static_rows() + 6);
        assert_eq!(app.family_count, plain.family_count + 4);
        let bands = app.bands();
        let worker = ProgramLayoutOrdinals::assign_in_bands(
            native_inputs(),
            [
                input("w_a", LayoutRole::ClassFamily, 0),
                input("w_b", LayoutRole::ClassFamily, 0),
                input("w_c", LayoutRole::ClassFamily, 0),
                input("w_d", LayoutRole::OtherStatic, 0),
            ],
            bands,
        )
        .unwrap();
        let in_family = |row: u32| row.wrapping_sub(app.family_first) < app.family_count;
        let app_rows: Vec<u32> = ["app_a", "app_b", "app_c"]
            .iter()
            .map(|s| row_of(&app, s))
            .collect();
        let worker_rows: Vec<u32> = ["w_a", "w_b", "w_c", "w_d"]
            .iter()
            .map(|s| row_of(&worker, s))
            .collect();
        for r in &worker_rows {
            assert!(!app_rows.contains(r) && *r < app.static_rows());
        }
        for family in &worker_rows[..3] {
            assert!(
                in_family(*family),
                "worker family row {family} outside the family block"
            );
        }
        assert!(!in_family(worker_rows[3]) && worker_rows[3] >= bands.worker_other_first);
        assert!(app_rows[..2].iter().all(|r| in_family(*r)) && !in_family(app_rows[2]));
        // The worker tests the application's family block in generated code.
        assert_eq!(
            (worker.family_first, worker.family_count),
            (app.family_first, app.family_count)
        );
        // Header: a worker image is catalog-only; the application's names the
        // whole reserved space.
        assert!(worker.image_initializer().contains(&format!(
            "i32 {}, i32 {}, i32 0, ptr @perry_empty_program_table",
            perry_abi::NATIVE_LAYOUT_ROWS,
            perry_abi::NATIVE_LAYOUT_ROWS
        )));
        let header = perry_abi::PerryLayoutImageV1 {
            abi_version: perry_abi::LAYOUT_WORD_ABI_VERSION,
            static_rows: app.static_rows(),
            family_first: app.family_first,
            family_count: app.family_count,
            program: &perry_abi::PerryProgramTableV1::EMPTY,
        };
        assert!(unsafe { header.valid() });
    }

    /// An application plan of exactly `rows` static rows: the reservation
    /// counts like any other row.
    fn plan_of(rows: u32) -> ProgramLayoutOrdinals {
        let plain = ProgramLayoutOrdinals::assign(native_inputs(), app_inputs()).unwrap();
        let reserved = WorkerReservation {
            rows: rows - plain.static_rows(),
            families: 0,
        };
        let plan = ProgramLayoutOrdinals::assign_reserved(native_inputs(), app_inputs(), reserved)
            .unwrap();
        assert_eq!(plan.static_rows(), rows);
        plan
    }

    #[test]
    fn an_image_over_the_targets_static_rows_fails_at_compile_time() {
        for (target, ilp32) in [
            ("wasm32-unknown-wasip1", true),
            ("arm64_32-apple-watchos10.0", true),
            ("x86_64-unknown-linux-gnu", false),
            ("arm64-apple-watchos26.0", false),
        ] {
            let limit = perry_abi::static_layout_rows_limit(ilp32);
            assert_eq!(plan_of(limit).check_static_rows(Some(target)), Ok(()));
            let err = plan_of(limit + 1)
                .check_static_rows(Some(target))
                .unwrap_err();
            for part in [&(limit + 1).to_string(), &limit.to_string(), target] {
                assert!(err.contains(part), "{err}");
            }
        }
    }

    /// A worker image owns few rows, but names them in the application's space.
    #[test]
    fn a_worker_image_naming_rows_over_the_limit_fails_at_compile_time() {
        let limit = perry_abi::static_layout_rows_limit(true);
        let worker = |app_rows| {
            let inputs = [input("w", LayoutRole::OtherStatic, 0)];
            let bands = LayoutBands {
                worker_other_first: app_rows - 1,
                worker_other_count: 1,
                ..plan_of(app_rows).bands()
            };
            ProgramLayoutOrdinals::assign_in_bands(native_inputs(), inputs, bands).unwrap()
        };
        let target = Some("wasm32-unknown-wasip1");
        assert_eq!(worker(limit).check_static_rows(target), Ok(()));
        assert!(worker(limit + 1).check_static_rows(target).is_err());
    }

    #[test]
    fn a_worker_image_over_its_band_fails_at_compile_time() {
        let app = ProgramLayoutOrdinals::assign_reserved(
            native_inputs(),
            app_inputs(),
            WorkerReservation {
                rows: 3,
                families: 1,
            },
        )
        .unwrap();
        let two_families = [
            input("w_a", LayoutRole::ClassFamily, 0),
            input("w_b", LayoutRole::ClassFamily, 0),
        ];
        let err =
            ProgramLayoutOrdinals::assign_in_bands(native_inputs(), two_families, app.bands())
                .unwrap_err();
        assert!(
            err.contains("needs 2 static class-family") && err.contains("reserved 1"),
            "{err}"
        );
        let three_other = (0..3).map(|i| input(&format!("o{i}"), LayoutRole::OtherStatic, 0));
        let err = ProgramLayoutOrdinals::assign_in_bands(native_inputs(), three_other, app.bands())
            .unwrap_err();
        assert!(
            err.contains("needs 3 other static") && err.contains("reserved 2"),
            "{err}"
        );
        assert!(
            ProgramLayoutOrdinals::assign_reserved(
                native_inputs(),
                app_inputs(),
                WorkerReservation {
                    rows: 1,
                    families: 2
                },
            )
            .is_err()
        );
    }

    /// Without a worker band the plan, its rows and its image header are the
    /// ones every ordinary program has.
    #[test]
    fn no_worker_band_leaves_the_plan_and_header_unchanged() {
        let plain = ProgramLayoutOrdinals::assign(native_inputs(), app_inputs()).unwrap();
        let none = ProgramLayoutOrdinals::assign_reserved(
            native_inputs(),
            app_inputs(),
            WorkerReservation::default(),
        )
        .unwrap();
        assert_eq!(plain, none);
        assert_eq!(plain.image_initializer(), none.image_initializer());
        assert_eq!(
            plain.bands().worker_family_count + plain.bands().worker_other_count,
            0
        );
    }

    #[test]
    fn full_keys_sort_deduplicate_and_keep_family_range_contiguous() {
        let a = input("a", LayoutRole::OtherStatic, 0);
        let z = input("z", LayoutRole::ClassFamily, 0);
        let null = input("null", LayoutRole::ClassFamily, 2);
        let p = ProgramLayoutOrdinals::assign([], [a.clone(), z.clone(), null.clone(), a.clone()])
            .unwrap();
        let q = ProgramLayoutOrdinals::assign([], [null, z, a]).unwrap();
        assert_eq!(p, q);
        assert_eq!(p.family_count, 1);
        assert_eq!(p.entries[0].role, LayoutRole::ClassFamily);
        assert_eq!(
            p.entries.iter().map(|e| e.ordinal).collect::<Vec<_>>(),
            vec![0, 1, 2]
        );
        let mut changed = p.clone();
        changed.entries[1].proto_kind = 1;
        assert_ne!(p.cache_key(), changed.cache_key());
    }

    #[test]
    fn a_copy_of_a_plan_gets_a_key_of_its_own() {
        let a = input("a", LayoutRole::OtherStatic, 0);
        let p = ProgramLayoutOrdinals::assign([], [a]).unwrap();
        let key = p.cache_key();
        assert_eq!(p.cache_key(), key);
        let mut copy = p.clone();
        assert_eq!(copy, p);
        assert_eq!(copy.cache_key(), key);
        let mut changed = p.clone();
        changed.class_rows.push(7);
        assert_ne!(changed.cache_key(), key);
        copy = changed.clone();
        assert_eq!(copy.cache_key(), changed.cache_key());
    }

    #[test]
    fn lazy_descriptors_are_one_directly_indexed_span_before_class_families() {
        let a = input("a", LayoutRole::LazyImage, 0);
        let b = input("b", LayoutRole::LazyImage, 2);
        let c = input("c", LayoutRole::ClassFamily, 0);
        let d = input("d", LayoutRole::OtherStatic, 0);
        let plan = ProgramLayoutOrdinals::assign(native_inputs(), [d, b, c, a]).unwrap();
        let first = perry_abi::NATIVE_LAYOUT_ROWS;
        assert_eq!((plan.lazy_first, plan.lazy_count), (first, 2));
        assert_eq!((plan.family_first, plan.family_count), (first + 2, 1));
        assert_eq!(plan.entries[first as usize].role, LayoutRole::LazyImage);
        assert_eq!(plan.entries[first as usize + 1].proto_kind, 2);
        assert!(
            plan.table_span_initializer()
                .contains("ptr @perry_lazy_layouts, ptr null, ptr null, i32 0, i32 0")
        );
        assert!(
            ProgramLayoutOrdinals::assign(native_inputs(), [])
                .unwrap()
                .table_span_initializer()
                .ends_with(&format!(
                    "i32 0, i32 {}, i32 0, i64 {}, ptr null, ptr null, ptr null, i32 0, i32 0",
                    perry_abi::NATIVE_LAYOUT_ROWS,
                    perry_abi::intrinsic_serials::FIRST_DYNAMIC_PROTOTYPE_SERIAL
                ))
        );
    }

    #[test]
    fn conflicting_tags_fail_without_aliasing() {
        let a = input("same", LayoutRole::OtherStatic, 0);
        let mut b = a.clone();
        b.proto_kind = 1;
        assert!(ProgramLayoutOrdinals::assign([], [a, b]).is_err());
    }

    #[test]
    fn descriptor_content_is_not_just_symbol_or_hash() {
        let a = input("same", LayoutRole::OtherStatic, 0);
        let mut b = a.clone();
        if let LayoutKey::Descriptor { content, .. } = &mut b.key {
            content.push(0);
        }
        assert_eq!(
            ProgramLayoutOrdinals::assign([], [a, b])
                .unwrap()
                .static_rows(),
            2
        );
    }
}

/// One authoritative ABI catalog, including absent target variants.
/// The native catalog key of `perry_abi::EMPTY_ORDINARY_LAYOUT_ROW`.
pub const EMPTY_ORDINARY_NATIVE: &str = "EmptyOrdinary";

pub fn native_inputs() -> Vec<OrdinalInput> {
    use perry_abi::*;
    let mut inputs = Vec::new();
    for index in 0..FUNCTION_FAMILY_ROWS {
        let word = intrinsic_function_layout_word(index);
        inputs.push(OrdinalInput {
            key: LayoutKey::Native(format!("intrinsic_function_{index}")),
            requested_shape_id: if index == 4 {
                FUNCTION_DICTIONARY_SHAPE
            } else {
                FUNCTION_SHAPE_BASE + index
            },
            band: ((word & LAYOUT_BAND_MASK) >> LAYOUT_BAND_SHIFT) as u8,
            proto_kind: ((word & LAYOUT_KIND_MASK) >> LAYOUT_KIND_SHIFT) as u8,
            role: LayoutRole::Native,
        });
    }
    for name in ["WeakMap", "WeakSet"]
        .into_iter()
        .chain(NATIVE_LAYOUT_DESCRIPTORS.iter().copied())
        // The declared empty ordinary layout (`EMPTY_ORDINARY_LAYOUT_ROW`).
        .chain([EMPTY_ORDINARY_NATIVE])
    {
        inputs.push(OrdinalInput {
            key: LayoutKey::Native(name.into()),
            requested_shape_id: 0,
            band: 0,
            proto_kind: 0,
            role: LayoutRole::Native,
        });
    }
    assert_eq!(inputs.len(), NATIVE_LAYOUT_ROWS as usize);
    inputs
}

pub fn identity_input(shape: &crate::BirthShape, identity: u32) -> OrdinalInput {
    OrdinalInput {
        key: LayoutKey::Identity(identity, shape.clone()),
        requested_shape_id: identity,
        band: 0,
        proto_kind: match shape.proto {
            crate::BirthProto::Literal => 0,
            crate::BirthProto::Class(_) => 0,
            crate::BirthProto::Prototype(_, _) => 0,
        },
        role: LayoutRole::OtherStatic,
    }
}

#[derive(Clone, Default)]
struct ModulePlan {
    module: String,
    plan: std::sync::Arc<ProgramLayoutOrdinals>,
    collecting: bool,
    inputs: Vec<OrdinalInput>,
    desc_rows: Vec<DescBandRow>,
    emitted_requests: std::collections::BTreeSet<u32>,
    /// `PlanIndex::of(plan)`, looked up at the module's first question.
    index: std::sync::OnceLock<std::sync::Arc<PlanIndex>>,
    /// The word cells this module's code loads ([`word_cells::resolve`]).
    used_cells: std::collections::BTreeSet<String>,
    /// The word fields of this module's data: global, byte offset, cell
    /// ([`StaticWord::field`]).
    word_fixes: std::collections::BTreeSet<(String, u64, String)>,
}
impl ModulePlan {
    fn index(&self) -> &std::sync::Arc<PlanIndex> {
        self.index.get_or_init(|| PlanIndex::of(&self.plan))
    }
}

/// R-STATIC-BAND S3 (R-DESC-ROW): a startup descriptor's key list as the
/// births pre-pass reports it to the seed unit: the descriptor symbol and
/// its image list's key tuples `(atom symbol, string hash, attrs, slot)`,
/// and the record inputs the seed unit derives the row's record from
/// (R-STATIC-BAND S4.4): the slot count, the rep and, for a descriptor
/// linked to its class prototype (`perry_abi::SectionProtoLink::Class`), the
/// class id (else 0).
/// S4.1 (R-BAND-COMPLETE): `walked` reports a descriptor of the startup
/// section that the walk installs but that has no row (no keys): one such
/// descriptor anywhere in the program keeps the band from being complete.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct DescBandRow {
    pub symbol: String,
    pub keys: Vec<(String, u64, u8, u32)>,
    pub walked: bool,
    pub slot_count: u32,
    pub rep: u64,
    pub class_proto: u32,
}

/// The pre-pass reports a band row candidate (see `layout_desc`); outside the
/// pre-pass nothing is recorded.
pub(crate) fn note_desc_band_row(row: DescBandRow) {
    MODULE.with(|m| {
        let mut m = m.borrow_mut();
        if m.collecting {
            m.desc_rows.push(row);
        }
    })
}

pub fn take_module_desc_rows() -> Vec<DescBandRow> {
    MODULE.with(|m| std::mem::take(&mut m.borrow_mut().desc_rows))
}
/// The plan's lookups by identity, by key and by family descriptor symbol.
/// The plan is one immutable value per image and its entries number in the ten
/// thousands, while lowering asks for a word at every class, guard and method
/// site. Each answer is the first entry a walk of the plan would find.
pub(crate) struct PlanIndex {
    plan: std::sync::Arc<ProgramLayoutOrdinals>,
    /// `requested_shape_id` (never 0) -> first entry.
    by_identity: HashMap<u32, u32>,
    /// Hash of the key -> entries, in plan order.
    by_key: HashMap<u64, Vec<u32>>,
    /// Descriptor symbol -> entries a class family's instances can carry.
    family_descriptors: HashMap<String, Vec<u32>>,
    /// What only a build with word cells asks for.
    cells: word_cells::CellIndex,
    /// Hash of a birth content -> the first identity entry with it.
    by_content: HashMap<u64, u32>,
}

fn key_hash(key: &LayoutKey) -> u64 {
    hash_of(key)
}

impl PlanIndex {
    fn new(plan: std::sync::Arc<ProgramLayoutOrdinals>) -> Self {
        let mut by_identity = HashMap::with_capacity(plan.entries.len());
        let mut by_key: HashMap<u64, Vec<u32>> = HashMap::with_capacity(plan.entries.len());
        let mut family_descriptors: HashMap<String, Vec<u32>> = HashMap::new();
        let mut by_content = HashMap::new();
        for (i, entry) in plan.entries.iter().enumerate() {
            let i = i as u32;
            if entry.requested_shape_id != 0 {
                by_identity.entry(entry.requested_shape_id).or_insert(i);
            }
            by_key.entry(key_hash(&entry.key)).or_default().push(i);
            if let LayoutKey::Identity(_, shape) = &entry.key {
                by_content.entry(hash_of(shape)).or_insert(i);
            }
            if let LayoutKey::Descriptor { symbol, .. } = &entry.key {
                if entry.role == LayoutRole::ClassFamily && entry.band == 0 && entry.proto_kind == 0
                {
                    family_descriptors
                        .entry(symbol.clone())
                        .or_default()
                        .push(i);
                }
            }
        }
        Self {
            plan,
            by_identity,
            by_key,
            family_descriptors,
            cells: Default::default(),
            by_content,
        }
    }

    /// The index of `plan`, shared by every module that carries the plan.
    pub(crate) fn of(plan: &std::sync::Arc<ProgramLayoutOrdinals>) -> std::sync::Arc<Self> {
        static LATEST: std::sync::Mutex<Option<std::sync::Arc<PlanIndex>>> =
            std::sync::Mutex::new(None);
        let mut latest = LATEST.lock().unwrap_or_else(|e| e.into_inner());
        match &*latest {
            Some(index) if std::sync::Arc::ptr_eq(&index.plan, plan) => index.clone(),
            _ => {
                let index = std::sync::Arc::new(Self::new(plan.clone()));
                *latest = Some(index.clone());
                index
            }
        }
    }

    /// [`ProgramLayoutOrdinals::entry`].
    fn entry(&self, key: &LayoutKey) -> Option<&OrdinalEntry> {
        self.by_key
            .get(&key_hash(key))?
            .iter()
            .map(|&i| &self.plan.entries[i as usize])
            .find(|entry| &entry.key == key)
    }

    /// [`ProgramLayoutOrdinals::identity_word`].
    fn identity_word(&self, identity: u32) -> Option<u32> {
        if identity != 0 && self.plan.empty_ordinary.contains(&identity) {
            return self
                .entry(&LayoutKey::Native(EMPTY_ORDINARY_NATIVE.into()))
                .map(OrdinalEntry::word);
        }
        self.by_identity
            .get(&identity)
            .map(|&i| self.plan.entries[i as usize].word())
    }

    /// The word of each family descriptor row named `symbol`, in plan order.
    fn family_rows(&self, symbol: &str) -> Vec<StaticWord> {
        self.family_descriptors
            .get(symbol)
            .into_iter()
            .flatten()
            .map(|&i| {
                self.plan
                    .descriptor_static_word(&self.plan.entries[i as usize])
            })
            .collect()
    }

    /// The words of the descriptor rows whose key has this hash.
    fn key_word(&self, key_hash: u64) -> Option<Vec<StaticWord>> {
        self.by_key.get(&key_hash).map(|entries| {
            entries
                .iter()
                .map(|&i| {
                    self.plan
                        .descriptor_static_word(&self.plan.entries[i as usize])
                })
                .collect()
        })
    }

    fn family_block(&self) -> (u32, u32) {
        (self.plan.family_first, self.plan.family_count)
    }

    fn empty_ordinary(&self) -> Option<(u32, StaticWord)> {
        let id = *self.plan.empty_ordinary.first()?;
        Some((id, self.static_word(id)?))
    }

    fn content_word(&self, content_hash: u64) -> Option<(u32, StaticWord)> {
        let entry = &self.plan.entries[*self.by_content.get(&content_hash)? as usize];
        let id = entry.requested_shape_id;
        Some((id, self.static_word(id)?))
    }

    fn class_row(&self, cid: u32) -> bool {
        self.plan.class_rows.binary_search(&cid).is_ok()
    }

    /// The plan's answer to a question a module noted
    /// ([`crate::read_log`]); `None`: not a question to the plan.
    ///
    /// A question for a word is answered with what the module is handed: the
    /// number, or in a build with word cells the name of its cell
    /// ([`word_cells::Told`]). Where such a build still uses the number, it
    /// asks for it ([`Query::CellNumber`], [`Query::CellOrder`]).
    pub(crate) fn answer(&self, query: &Query) -> Option<u64> {
        Some(match query {
            Query::PlanMode => hash_of(&self.plan.mode()),
            Query::FamilyBlock => hash_of(&self.family_block()),
            Query::WholePlan => hash_of(&self.plan.cache_key()),
            Query::IdentityWord(id) => hash_of(&self.static_word(*id).map(|w| self.told(w))),
            Query::DescriptorWord(key) => hash_of(&self.key_word(*key).map(|w| self.told_all(w))),
            Query::DescriptorTemplate(symbol) => {
                let word = self.plan.descriptor_template_word(symbol);
                hash_of(&word.map(|w| self.told(w)))
            }
            Query::FamilyRows(symbol) => hash_of(&self.told_all(self.family_rows(symbol))),
            Query::EmptyOrdinary => {
                hash_of(&self.empty_ordinary().map(|(id, w)| (id, self.told(w))))
            }
            Query::ContentWord(content) => {
                let found = self.content_word(*content);
                hash_of(&found.map(|(id, w)| (id, self.told(w))))
            }
            Query::CellNumber(cell) => hash_of(&self.cell_number(cell)),
            Query::CellOrder(cells) => hash_of(&self.cell_order(cells)),
            Query::ClassDeclImaged(cid) => hash_of(&self.plan.class_decl_imaged(*cid)),
            Query::ClassRow(cid) => hash_of(&self.class_row(*cid)),
            _ => return None,
        })
    }

    /// Note that the module being lowered asked `query`.
    fn note(&self, query: Query) {
        read_log::note(
            || query.clone(),
            || self.answer(&query).expect("a question to the layout plan"),
        );
    }
}

/// The index of the plan the current module carries.
pub(crate) fn current_index() -> std::sync::Arc<PlanIndex> {
    MODULE.with(|m| m.borrow().index().clone())
}

thread_local! {
    static MODULE: std::cell::RefCell<ModulePlan> = Default::default();
}
pub(crate) fn begin_module(
    module: &str,
    plan: std::sync::Arc<ProgramLayoutOrdinals>,
    collecting: bool,
) {
    MODULE.with(|m| {
        *m.borrow_mut() = ModulePlan {
            module: module.into(),
            plan,
            collecting,
            inputs: Vec::new(),
            desc_rows: Vec::new(),
            emitted_requests: Default::default(),
            index: Default::default(),
            used_cells: Default::default(),
            word_fixes: Default::default(),
        }
    });
}
pub fn take_module_layout_inputs() -> Vec<OrdinalInput> {
    MODULE.with(|m| std::mem::take(&mut m.borrow_mut().inputs))
}
pub(crate) fn descriptor_word(
    symbol: &str,
    content: String,
    kind: u8,
    family: bool,
    carried: bool,
    identity: u32,
) -> StaticWord {
    descriptor_word_in(None, symbol, content, kind, family, carried, identity)
}

/// [`descriptor_word`] keyed under `module` instead of the module being
/// compiled: `Some("")` for a descriptor that is one definition per program
/// (a namespace layout named by its content), so every module that emits
/// it reports one key and the plan gives it one row.
pub(crate) fn descriptor_word_in(
    module: Option<&str>,
    symbol: &str,
    content: String,
    kind: u8,
    family: bool,
    carried: bool,
    identity: u32,
) -> StaticWord {
    MODULE.with(|m| {
        let mut m = m.borrow_mut();
        let input = OrdinalInput {
            key: LayoutKey::Descriptor {
                module: module.map_or_else(|| m.module.clone(), str::to_owned),
                symbol: symbol.into(),
                content: content.into_bytes(),
            },
            requested_shape_id: identity,
            band: 0,
            proto_kind: kind,
            role: if family {
                LayoutRole::ClassFamily
            } else {
                LayoutRole::OtherStatic
            },
        };
        // A descriptor that carries no word (`carried` false: its layout id
        // is 0, which the runtime walk skips) is no row of the image: it is
        // not an input of the plan, so it takes no static row.
        if !carried {
            return StaticWord::immediate(0);
        }
        if m.collecting {
            m.inputs.push(input);
            return StaticWord::immediate(0);
        }
        if identity != 0 {
            m.index().note(Query::IdentityWord(identity));
            return m
                .index()
                .static_word(identity)
                .expect("static descriptor identity in image plan");
        }
        let key = key_hash(&input.key);
        m.index().note(Query::DescriptorWord(key));
        let entry = m.index().entry(&input.key).unwrap_or_else(|| {
            panic!(
                "descriptor full content in image plan: {symbol} {:?}",
                String::from_utf8_lossy(match &input.key {
                    LayoutKey::Descriptor { content, .. } => content,
                    _ => &[],
                })
            )
        });
        m.plan.descriptor_static_word(entry)
    })
}
/// True while the births pre-pass collects descriptor inputs (bodies are
/// not lowered, so lowering-driven use sets are empty).
pub(crate) fn collecting() -> bool {
    MODULE.with(|m| m.borrow().collecting)
}
/// An image build of this module: the whole-program ordinal plan is installed
/// and this is not the births pre-pass. Compiled state of such a build that
/// agents share may hold only static words. A `--native-dynamic-layouts`
/// image is not one: its class layouts are published dynamically, as in a
/// compile without a program plan.
pub(crate) fn image_plan_active() -> bool {
    MODULE.with(|m| {
        let m = m.borrow();
        if m.collecting {
            return false;
        }
        m.index().note(Query::PlanMode);
        let (empty, dynamic, _) = m.plan.mode();
        !empty && !dynamic
    })
}
#[cfg(test)]
pub(crate) fn current_plan() -> std::sync::Arc<ProgramLayoutOrdinals> {
    MODULE.with(|m| m.borrow().plan.clone())
}

/// Did the driver give the module a plan, or does it make its own?
pub(crate) fn plan_supplied(plan: &std::sync::Arc<ProgramLayoutOrdinals>) -> bool {
    read_log::note(|| Query::PlanMode, || hash_of(&plan.mode()));
    !plan.entries.is_empty()
}

/// Is the module compiled into a `--native-dynamic-layouts` image?
pub(crate) fn dynamic_layouts() -> bool {
    let index = current_index();
    index.note(Query::PlanMode);
    index.plan.dynamic_layouts
}

/// The first row and the row count of the image's class families.
pub(crate) fn family_block() -> (u32, u32) {
    let index = current_index();
    index.note(Query::FamilyBlock);
    index.family_block()
}

/// [`ProgramLayoutOrdinals::image_initializer`] of the module's plan.
pub(crate) fn image_initializer() -> String {
    let index = current_index();
    index.note(Query::WholePlan);
    index.plan.image_initializer()
}

/// [`ProgramLayoutOrdinals::descriptor_template_word`] of the module's plan.
pub(crate) fn descriptor_template_word(symbol: &str) -> Option<StaticWord> {
    let index = current_index();
    index.note(Query::DescriptorTemplate(symbol.to_string()));
    index.plan.descriptor_template_word(symbol)
}

/// The word of each family descriptor row named `symbol`, in plan order.
pub(crate) fn family_rows(symbol: &str) -> Vec<StaticWord> {
    let index = current_index();
    index.note(Query::FamilyRows(symbol.to_string()));
    index.family_rows(symbol)
}

/// The word of `identity`, noted.
fn identity_word(identity: u32) -> Option<StaticWord> {
    let index = current_index();
    index.note(Query::IdentityWord(identity));
    index.static_word(identity)
}

pub(crate) fn static_word(identity: u32) -> StaticWord {
    if MODULE.with(|m| m.borrow().collecting) {
        return StaticWord::immediate(0);
    }
    identity_word(identity).expect("compiler identity in whole-image ordinal plan")
}
pub(crate) fn request_symbol(identity: u32) -> String {
    format!("perry_layout_request_{identity}")
}
pub(crate) fn emit_request(module: &mut crate::module::LlModule, id: u32) {
    let Some(word) = identity_word(id) else {
        return;
    };
    if !MODULE.with(|m| m.borrow_mut().emitted_requests.insert(id)) {
        return;
    }
    let symbol = request_symbol(id);
    if word_cells::active() {
        // The seed unit defines it: its second field is the word.
        module
            .add_external_declaration(format!("@{symbol} = external hidden global {{ i32, i32 }}"));
        return;
    }
    let word = word.number();
    module.add_coalesced_global(
        &symbol,
        format!("@{symbol} = weak_odr global {{ i32, i32 }} {{ i32 {id}, i32 {word} }}, align 4"),
    );
}
pub(crate) fn emit_requests(
    module: &mut crate::module::LlModule,
    identities: &[(crate::BirthShape, u32)],
) {
    for (_, id) in identities {
        emit_request(module, *id);
    }
}

const CLASS_DECLARATIONS_SYMBOL: &str = "@perry_program_class_declarations";
const SURFACED_CLASSES_SYMBOL: &str = "@perry_program_surfaced_classes";

/// Class `cid`'s declaration constant: hidden, so the seed unit's
/// declaration array names it across modules.
pub fn class_declaration_symbol(cid: u32) -> String {
    format!("__perry_class_decl_{cid}")
}

/// R-CLASS-DECL-IMAGE: the one rule for a compiled class's surface: its
/// declaration publishes an unbuilt holder word exactly when it is a
/// declared class (codegen sets `CLASS_DECL_DECLARED` for every class that
/// is not an object-literal shape, and the runtime's publish rule then
/// writes the word: `declarations::declaration_surfaced`).
pub fn declaration_surfaced(class: &perry_hir::Class) -> bool {
    !class.name.starts_with("__AnonShape_")
}

/// R-CLASS-DECL-IMAGE: does the current plan's table name class `cid`'s
/// declaration?
pub(crate) fn class_decl_imaged(cid: u32) -> bool {
    let index = current_index();
    index.note(Query::ClassDeclImaged(cid));
    index.plan.class_decl_imaged(cid)
}

/// R-CLASS-ROW: does the seed unit publish the records of `shape`, a class
/// content, so that module init mints nothing for it?
pub(crate) fn class_row_published(shape: &crate::BirthShape) -> bool {
    let crate::BirthProto::Class(cid) = shape.proto else {
        return false;
    };
    let index = current_index();
    index.note(Query::ClassRow(cid));
    index.class_row(cid)
}

/// The content a class of birth content `birth` is born on before its
/// constructor adds the fields: no key, `live` inline slots.
pub(crate) fn deferred_content(birth: &crate::BirthShape, live: u32) -> crate::BirthShape {
    let mut content = birth.clone();
    content.keys.clear();
    content.key_count = 0;
    content.live = live;
    content.rep = 0;
    content.typed = None;
    content
}

pub(crate) fn deferred_word(birth: &crate::BirthShape, live: u32) -> (u32, StaticWord) {
    let content = deferred_content(birth, live);
    let index = current_index();
    if content.is_empty_ordinary() {
        index.note(Query::EmptyOrdinary);
        if let Some(found) = index.empty_ordinary() {
            return found;
        }
    }
    let hash = hash_of(&content);
    index.note(Query::ContentWord(hash));
    index
        .content_word(hash)
        .expect("deferred width has a static ordinal")
}

#[cfg(test)]
mod empty_ordinary_tests {
    use super::*;

    fn empty(live: u32) -> crate::BirthShape {
        crate::BirthShape {
            keys: Vec::new(),
            key_count: 0,
            live,
            proto: crate::BirthProto::Literal,
            typed: None,
            rep: 0,
            constfn: Vec::new(),
            private: Vec::new(),
            brands: Vec::new(),
            attrs: Vec::new(),
        }
    }

    /// A program `{}` content names the seeded native row and takes no
    /// static row: an image record with the same facts would be published
    /// in front of the seed and shadow it.
    #[test]
    fn empty_literal_names_the_native_row() {
        let plan = ProgramLayoutOrdinals::assign(
            native_inputs(),
            [
                identity_input(&empty(0), 0x8000_0360),
                identity_input(&empty(1), 0x8000_0361),
            ],
        )
        .unwrap();
        let native = perry_abi::NATIVE_LAYOUT_ROWS;
        assert_eq!(
            plan.static_rows(),
            native + 1,
            "only the live-1 content gets a row"
        );
        assert_eq!(
            plan.identity_word(0x8000_0360),
            Some(perry_abi::EMPTY_ORDINARY_BIRTH_LAYOUT_WORD)
        );
        assert_ne!(
            plan.identity_word(0x8000_0361),
            Some(perry_abi::EMPTY_ORDINARY_BIRTH_LAYOUT_WORD)
        );
        assert!(
            plan.entries
                .iter()
                .all(|e| !matches!(&e.key, LayoutKey::Identity(_, s) if s.is_empty_ordinary()))
        );
        // Without the native catalog (a standalone plan) nothing aliases.
        let bare =
            ProgramLayoutOrdinals::assign([], [identity_input(&empty(0), 0x8000_0360)]).unwrap();
        assert_eq!(bare.static_rows(), 1);
        assert!(bare.empty_ordinary.is_empty());
    }
}

#[cfg(test)]
mod descriptor_input_tests {
    use super::*;

    fn collect(module: &str, f: impl FnOnce()) -> Vec<OrdinalInput> {
        begin_module(module, Default::default(), true);
        f();
        take_module_layout_inputs()
    }

    /// A descriptor whose word is not carried (layout id 0, which the
    /// startup walk skips) is no input of the plan, so it takes no row.
    #[test]
    fn a_descriptor_without_a_carried_word_takes_no_row() {
        let inputs = collect("m", || {
            assert_eq!(
                descriptor_word("dead", "k".into(), 0, false, false, 0).number(),
                0
            );
            assert_eq!(
                descriptor_word("live", "k".into(), 0, false, true, 0).number(),
                0
            );
        });
        assert_eq!(inputs.len(), 1);
        assert!(matches!(&inputs[0].key, LayoutKey::Descriptor { symbol, .. } if symbol == "live"));
    }

    /// A descriptor keyed program-wide (`descriptor_word_in(Some(""))`)
    /// reported by two modules is one row; a module-keyed one is two.
    #[test]
    fn a_program_wide_descriptor_reported_by_two_modules_is_one_row() {
        let mut inputs = Vec::new();
        for module in ["a", "b"] {
            inputs.extend(collect(module, || {
                descriptor_word_in(Some(""), "shared", "k".into(), 2, false, true, 0);
                descriptor_word("own", "k".into(), 2, false, true, 0);
            }));
        }
        let plan = ProgramLayoutOrdinals::assign([], inputs).unwrap();
        let symbols: Vec<_> = plan
            .entries
            .iter()
            .map(|e| match &e.key {
                LayoutKey::Descriptor { module, symbol, .. } => format!("{module}:{symbol}"),
                _ => unreachable!(),
            })
            .collect();
        assert_eq!(symbols.len(), 3, "{symbols:?}");
        assert_eq!(symbols.iter().filter(|s| *s == ":shared").count(), 1);
    }
}

#[cfg(test)]
mod template_word_tests {
    use super::*;

    fn descriptor(module: &str, symbol: &str) -> OrdinalInput {
        OrdinalInput {
            key: LayoutKey::Descriptor {
                module: module.into(),
                symbol: symbol.into(),
                content: vec![1, 2, 3],
            },
            requested_shape_id: 0,
            band: 0,
            proto_kind: 0,
            role: LayoutRole::ClassFamily,
        }
    }

    #[test]
    fn only_a_unique_compiler_descriptor_supplies_a_template() {
        let mut plan = ProgramLayoutOrdinals::assign(
            [],
            [
                descriptor("a", "unique"),
                descriptor("a", "ambiguous"),
                descriptor("b", "ambiguous"),
            ],
        )
        .unwrap();
        let mut metadata = plan.entries[0].clone();
        metadata.key = LayoutKey::Descriptor {
            module: "a".into(),
            symbol: "metadata".into(),
            content: vec![],
        };
        metadata.role = LayoutRole::OtherStatic;
        plan.entries.push(metadata);
        assert_eq!(plan.descriptor_template_word("metadata"), None);
        let entry = plan
            .entries
            .iter()
            .find(|e| match &e.key {
                LayoutKey::Descriptor { symbol, .. } => symbol == "unique",
                _ => false,
            })
            .unwrap();
        assert_eq!(
            plan.descriptor_template_word("unique"),
            Some(StaticWord::immediate(entry.word()))
        );
        assert_eq!(plan.descriptor_template_word("ambiguous"), None);
        assert_eq!(plan.descriptor_template_word("opaque"), None);
    }
}

#[derive(Clone)]
pub(crate) struct CallableState(ModulePlan);
pub(crate) fn callable_state() -> CallableState {
    CallableState(MODULE.with(|m| m.borrow().clone()))
}
impl CallableState {
    pub(crate) fn install(&self) {
        MODULE.with(|m| *m.borrow_mut() = self.0.clone());
    }
}
/// What lowering a callable on a worker thread added to the module's plan.
#[derive(Default)]
pub(crate) struct CallableRequests {
    emitted_requests: std::collections::BTreeSet<u32>,
    used_cells: std::collections::BTreeSet<String>,
    word_fixes: std::collections::BTreeSet<(String, u64, String)>,
}
impl CallableRequests {
    /// The worker's globals got their final names when its module merged.
    pub(crate) fn relocate(&mut self, names: &crate::codegen::callable_reloc::Relocations) {
        self.word_fixes = std::mem::take(&mut self.word_fixes)
            .into_iter()
            .map(|(mut global, offset, cell)| {
                names.symbol(&mut global);
                (global, offset, cell)
            })
            .collect();
    }
}
pub(crate) fn take_callable_requests() -> CallableRequests {
    MODULE.with(|m| {
        let mut m = m.borrow_mut();
        CallableRequests {
            emitted_requests: std::mem::take(&mut m.emitted_requests),
            used_cells: std::mem::take(&mut m.used_cells),
            word_fixes: std::mem::take(&mut m.word_fixes),
        }
    })
}
pub(crate) fn merge_callable_requests(requests: CallableRequests) {
    MODULE.with(|m| {
        let mut m = m.borrow_mut();
        m.emitted_requests.extend(requests.emitted_requests);
        m.used_cells.extend(requests.used_cells);
        m.word_fixes.extend(requests.word_fixes);
    });
}

#[cfg(test)]
mod class_decl_tests {
    use super::*;

    /// R-CLASS-DECL-IMAGE: the table names the declaration array (one slot
    /// per id up to the highest imaged class, null holes) and the surfaced ids.
    #[test]
    fn the_table_names_the_imaged_declarations_and_the_surfaced_ids() {
        let mut plan = ProgramLayoutOrdinals::assign(native_inputs(), []).unwrap();
        assert!(plan.class_declaration_globals().is_empty());
        plan.class_decls = vec![2, 5];
        plan.surfaced_classes = vec![5];
        assert!(plan.class_decl_imaged(5) && !plan.class_decl_imaged(3));
        let init = plan.table_span_initializer();
        assert!(
            init.starts_with(&format!(
                "i32 0, i32 {}, i32 6, i64 ",
                perry_abi::NATIVE_LAYOUT_ROWS
            )),
            "{init}"
        );
        assert!(init.ends_with("ptr null, ptr @perry_program_class_declarations, ptr @perry_program_surfaced_classes, i32 1, i32 0"), "{init}");
        let globals = plan.class_declaration_globals().join("\n");
        assert!(
            globals.contains("@__perry_class_decl_2 = external hidden constant i8"),
            "{globals}"
        );
        assert!(globals.contains("@perry_program_class_declarations = constant [6 x ptr] [ptr null, ptr null, ptr @__perry_class_decl_2, ptr null, ptr null, ptr @__perry_class_decl_5], align 8"), "{globals}");
        assert!(
            globals
                .contains("@perry_program_surfaced_classes = constant [1 x i32] [i32 5], align 4"),
            "{globals}"
        );
    }
}
