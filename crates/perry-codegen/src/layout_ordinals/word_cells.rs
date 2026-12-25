//! Rule W: how a module unit names a layout word.
//!
//! A layout word is a dense row ordinal, so one new shape anywhere in the
//! program moves the words of every later one. In the default mode a unit
//! spells the word as an immediate. A debug build
//! ([`ProgramLayoutOrdinals::word_cells`]) spells no word in a module unit:
//!
//! - The seed unit defines one constant per row, the word's cell, named by
//!   the row's identity ([`cell_globals`]).
//! - Code names the word by a placeholder operand ([`StaticWord`]'s
//!   `Display`), which [`resolve`] replaces by a load of the cell in front of
//!   the instruction that uses it.
//! - Constant data the runtime reads keeps its layout. Its word field starts
//!   as [`perry_abi::LAYOUT_WORD_UNFIXED`], and the module lists the field and
//!   its cell in section `perry_word_fix`; `main` copies every listed cell
//!   into its field before it binds the layout image ([`define_fix_function`]).
//!
//! The IR of a unit whose shapes did not change is then the same text
//! whatever the rest of the program looks like, apart from the few places
//! that use the number of a word: a phi over words that are not all in cells,
//! an operand compared with a number, and guards emitted in the order of their
//! words. The number is private to this file, and the functions that let a
//! module use it note that in the module's read log ([`crate::read_log`]).

use super::*;
use crate::block::LlBlock;
use crate::fn_record::RecordFormat;
use crate::inst::LlInst;
use crate::module::LlModule;
use crate::types::{I32, I64, I8, PTR, VOID};
use std::collections::{BTreeSet, HashSet};

const CELL_PREFIX: &str = "perry_layout_word_";
/// Every placeholder operand starts with this; no other register does.
const PLACEHOLDER: &str = "%perry.word.";
const WORD: &str = "%perry.word.i32.";
const PACKED: &str = "%perry.word.packed.";
const WIDE: &str = "%perry.word.wide.";
pub(crate) const FIX_FUNCTION: &str = "perry_word_fix_run";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Name {
    /// The word itself: the default mode.
    Immediate,
    /// The cell of a static ShapeId.
    Identity(u32),
    /// The cell of the descriptor at this row of the plan.
    Descriptor(u32),
}

/// A layout word as emitted code and data name it. It has no order of its
/// own: the order of the numbers is a fact of the program ([`sort_by_number`]).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct StaticWord {
    word: u32,
    name: Name,
}

/// What a module that is handed a word learns of it.
#[derive(Hash)]
pub(super) enum Told {
    Number(u32),
    Cell(String),
}

/// Sort `items` by the number of each one's word. In a build with word cells
/// the module learns the order of the numbers.
pub(crate) fn sort_by_number<T>(items: &mut [T], word: impl Fn(&T) -> StaticWord) {
    let mut cells: Vec<String> = items.iter().filter_map(|item| word(item).cell()).collect();
    if cells.len() == items.len() {
        cells.sort_unstable();
        cells.dedup();
        if cells.len() > 1 {
            current_index().note(Query::CellOrder(cells));
        }
    } else if !cells.is_empty() {
        for item in items.iter() {
            word(item).number();
        }
    }
    items.sort_by_key(|item| {
        let word = word(item);
        (word.word, word.name)
    });
}

impl StaticWord {
    pub(crate) const fn immediate(word: u32) -> Self {
        Self {
            word,
            name: Name::Immediate,
        }
    }

    fn cell(self) -> Option<String> {
        match self.name {
            Name::Immediate => None,
            Name::Identity(id) => Some(identity_cell_name(id)),
            Name::Descriptor(row) => Some(current_index().descriptor_cell(row)),
        }
    }

    /// The number of the word, for a module that uses the number itself.
    pub(crate) fn number(self) -> u32 {
        if let Some(cell) = self.cell() {
            current_index().note(Query::CellNumber(cell));
        }
        self.word
    }

    pub(crate) fn in_cell(self) -> bool {
        self.name != Name::Immediate
    }

    /// The `i32` operand, an immediate spelled as a signed number.
    pub(crate) fn signed(self) -> String {
        match self.cell() {
            None => (self.word as i32).to_string(),
            Some(cell) => format!("{WORD}{cell}"),
        }
    }

    /// The `i64` operand `word << 32 | low`: an object header's
    /// `(class id, layout word)` pair.
    pub(crate) fn packed(self, low: u32) -> String {
        match self.cell() {
            None => ((u64::from(self.word) << 32) | u64::from(low)).to_string(),
            Some(cell) => format!("{PACKED}{low}.{cell}"),
        }
    }

    /// The `i64` operand `high | word`, spelled as a signed number; `high`
    /// has no bit below 32.
    pub(crate) fn wide(self, high: u64) -> String {
        debug_assert_eq!(high as u32, 0);
        match self.cell() {
            None => ((high | u64::from(self.word)) as i64).to_string(),
            Some(cell) => format!("{WIDE}{high}.{cell}"),
        }
    }

    /// The value the `i32` field at byte `offset` of this module's global
    /// `global` is defined with. In a debug build the module's fix-up list
    /// gives the field its word.
    pub(crate) fn field(self, global: &str, offset: u64) -> u32 {
        let Some(cell) = self.cell() else {
            return self.word;
        };
        MODULE.with(|m| {
            m.borrow_mut()
                .word_fixes
                .insert((global.to_string(), offset, cell))
        });
        perry_abi::LAYOUT_WORD_UNFIXED
    }

    /// The linkage kind of a global with a [`Self::field`]: a constant unless
    /// the fix-up writes it.
    pub(crate) fn data_kind(self) -> &'static str {
        if self.in_cell() {
            "global"
        } else {
            "constant"
        }
    }

    /// `phi i32` of `words`: over the cells' addresses when they are cells,
    /// so that no predecessor needs a load. The phi must be the block's last.
    pub(crate) fn phi(blk: &mut LlBlock, words: &[(StaticWord, &str)]) -> String {
        if words.iter().all(|(word, _)| word.in_cell()) {
            let cells: Vec<(String, &str)> = words
                .iter()
                .map(|(word, label)| {
                    let cell = word.cell().expect("a word in a cell");
                    let operand = format!("@{cell}");
                    note_cell(cell);
                    (operand, *label)
                })
                .collect();
            let pairs: Vec<(&str, &str)> = cells.iter().map(|(c, l)| (c.as_str(), *l)).collect();
            let cell = blk.phi(PTR, &pairs);
            return blk.load(I32, &cell);
        }
        let values: Vec<(String, &str)> = words.iter().map(|(w, l)| (w.signed(), *l)).collect();
        let pairs: Vec<(&str, &str)> = values.iter().map(|(v, l)| (v.as_str(), *l)).collect();
        blk.phi(I32, &pairs)
    }
}

/// The operand: what names the word in text also names it in a message, and
/// text a module puts in a descriptor's content holds no unnoted number.
impl std::fmt::Debug for StaticWord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, f)
    }
}

/// The `i32` operand (an unsigned number for an immediate).
impl std::fmt::Display for StaticWord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.cell() {
            None => write!(f, "{}", self.word),
            Some(cell) => write!(f, "{WORD}{cell}"),
        }
    }
}

/// An `i32` operand read back as the static word it names.
pub(crate) enum WordOperand<'a> {
    Immediate(u32),
    Placeholder(&'a str),
}

impl<'a> WordOperand<'a> {
    /// `None` for a register: a word the site loaded.
    pub(crate) fn parse(operand: &'a str) -> Option<Self> {
        if operand.starts_with(WORD) {
            return Some(Self::Placeholder(operand));
        }
        operand.parse().ok().map(Self::Immediate)
    }

    pub(crate) fn is(&self, word: StaticWord) -> bool {
        match *self {
            Self::Immediate(value) => word.number() == value,
            Self::Placeholder(text) => word.in_cell() && word.to_string() == text,
        }
    }
}

/// Is `operand` an `i64` that [`StaticWord::wide`] spelled?
pub(crate) fn is_wide_operand(operand: &str) -> bool {
    operand.starts_with(WIDE) || operand.parse::<i64>().is_ok()
}

/// The `i32` operand of the word in an [`StaticWord::wide`] operand.
pub(crate) fn word_of_wide(operand: &str) -> String {
    match operand
        .strip_prefix(WIDE)
        .and_then(|rest| rest.split_once('.'))
    {
        Some((_, cell)) => format!("{WORD}{cell}"),
        None => (operand.parse::<i64>().expect("a static word operand") as u32).to_string(),
    }
}

fn note_cell(cell: String) {
    MODULE.with(|m| m.borrow_mut().used_cells.insert(cell));
}

/// Does the module being lowered name its words by cells?
pub(crate) fn active() -> bool {
    MODULE.with(|m| {
        let m = m.borrow();
        if !m.collecting {
            m.index().note(Query::PlanMode);
        }
        m.cells_active()
    })
}

impl ModulePlan {
    fn cells_active(&self) -> bool {
        self.plan.word_cells && !self.collecting
    }
}

/// Replace every placeholder operand of `inst`, which `blk` is about to take,
/// by a load emitted here. A phi has no place for a load in front of it: it
/// takes the immediate ([`StaticWord::phi`] keeps a phi stable).
pub(crate) fn resolve(blk: &mut LlBlock, inst: &mut LlInst) {
    // Not noted: without cells no operand holds a placeholder.
    if !MODULE.with(|m| m.borrow().cells_active()) {
        return;
    }
    let phi = matches!(inst, LlInst::Phi { .. });
    inst.for_each_operand_mut(&mut |operand| {
        while let Some(at) = operand.find(PLACEHOLDER) {
            let len = operand[at..]
                .find(|c: char| !(c.is_ascii_alphanumeric() || "%._$-".contains(c)))
                .unwrap_or(operand.len() - at);
            let value = if phi {
                immediate_of(&operand[at..at + len])
            } else {
                load_placeholder(blk, &operand[at..at + len])
            };
            operand.replace_range(at..at + len, &value);
        }
    });
}

fn load_placeholder(blk: &mut LlBlock, text: &str) -> String {
    let (cell, number) = split_placeholder(text);
    note_cell(cell.to_string());
    let word = blk.load(I32, &format!("@{cell}"));
    if text.starts_with(WORD) {
        return word;
    }
    let wide = blk.zext(I32, &word, I64);
    let wide = if text.starts_with(PACKED) {
        blk.shl(I64, &wide, "32")
    } else {
        wide
    };
    if number == 0 {
        return wide;
    }
    blk.or(I64, &wide, &(number as i64).to_string())
}

fn immediate_of(text: &str) -> String {
    let (cell, number) = split_placeholder(text);
    let index = current_index();
    index.note(Query::CellNumber(cell.to_string()));
    let word = index
        .cell_number(cell)
        .expect("a layout word cell of the plan");
    let value = if text.starts_with(PACKED) {
        (u64::from(word) << 32) | number
    } else {
        u64::from(word) | number
    };
    (value as i64).to_string()
}

/// The cell a placeholder names and the bits it adds.
fn split_placeholder(text: &str) -> (&str, u64) {
    if let Some(cell) = text.strip_prefix(WORD) {
        return (cell, 0);
    }
    let (number, cell) = text
        .strip_prefix(PACKED)
        .or_else(|| text.strip_prefix(WIDE))
        .and_then(|rest| rest.split_once('.'))
        .expect("a layout word placeholder");
    (cell, number.parse().expect("a placeholder's added bits"))
}

impl ProgramLayoutOrdinals {
    fn named(&self, word: u32, name: Name) -> StaticWord {
        if self.word_cells {
            StaticWord { word, name }
        } else {
            StaticWord::immediate(word)
        }
    }

    pub(crate) fn descriptor_static_word(&self, entry: &OrdinalEntry) -> StaticWord {
        self.named(entry.word(), Name::Descriptor(entry.ordinal))
    }

    /// The descriptor symbols more than one row has.
    fn shared_symbols(&self) -> HashSet<&str> {
        let mut seen = HashSet::new();
        self.entries
            .iter()
            .filter_map(|entry| match &entry.key {
                LayoutKey::Descriptor { symbol, .. } => Some(symbol.as_str()),
                _ => None,
            })
            .filter(|symbol| !seen.insert(*symbol))
            .collect()
    }

    /// Every cell of the program and its word, by name.
    pub(crate) fn word_cells(&self) -> BTreeMap<String, u32> {
        let shared = self.shared_symbols();
        let mut cells: BTreeMap<String, u32> = self
            .identity_words()
            .into_iter()
            .map(|(id, word)| (identity_cell_name(id), word))
            .collect();
        for entry in &self.entries {
            if let LayoutKey::Descriptor { symbol, .. } = &entry.key {
                let name = descriptor_cell_name(&entry.key, shared.contains(symbol.as_str()));
                cells.insert(name, entry.word());
            }
        }
        cells
    }

    /// [`Self::identity_word`] of every identity, in one walk.
    fn identity_words(&self) -> BTreeMap<u32, u32> {
        let mut words = BTreeMap::new();
        for entry in &self.entries {
            if entry.requested_shape_id != 0 {
                words
                    .entry(entry.requested_shape_id)
                    .or_insert_with(|| entry.word());
            }
        }
        for &id in self.empty_ordinary.iter().filter(|id| **id != 0) {
            let word = self.identity_word(id).expect("an identity of the plan");
            words.insert(id, word);
        }
        words
    }

    /// The seed unit's definitions of every cell and every layout request
    /// (whose second field is the word), which module units only declare.
    pub(crate) fn cell_globals(&self) -> Vec<String> {
        if !self.word_cells {
            return Vec::new();
        }
        let mut out: Vec<String> = self
            .word_cells()
            .into_iter()
            .map(|(cell, word)| format!("@{cell} = hidden constant i32 {word}, align 4"))
            .collect();
        out.extend(self.identity_words().into_iter().map(|(id, word)| {
            let symbol = request_symbol(id);
            format!("@{symbol} = hidden global {{ i32, i32 }} {{ i32 {id}, i32 {word} }}, align 4")
        }));
        out
    }
}

/// The part of a [`PlanIndex`] that only a build with word cells fills, at the
/// first question.
#[derive(Default)]
pub(super) struct CellIndex {
    /// [`ProgramLayoutOrdinals::shared_symbols`].
    shared: std::sync::OnceLock<HashSet<String>>,
    /// [`ProgramLayoutOrdinals::word_cells`].
    words: std::sync::OnceLock<BTreeMap<String, u32>>,
}

impl PlanIndex {
    /// The word of `identity` as a module names it.
    pub(crate) fn static_word(&self, identity: u32) -> Option<StaticWord> {
        self.identity_word(identity)
            .map(|word| self.plan.named(word, Name::Identity(identity)))
    }

    /// The cell of the descriptor at row `row`: named by its symbol, and by
    /// its module and content too when the program holds another descriptor
    /// of that symbol at another word.
    fn descriptor_cell(&self, row: u32) -> String {
        let entry = &self.plan.entries[row as usize];
        debug_assert_eq!(entry.ordinal, row);
        let LayoutKey::Descriptor { symbol, .. } = &entry.key else {
            unreachable!("a descriptor row")
        };
        let shared = self.cells.shared.get_or_init(|| {
            let symbols = self.plan.shared_symbols();
            symbols.into_iter().map(str::to_string).collect()
        });
        descriptor_cell_name(&entry.key, shared.contains(symbol))
    }

    /// The number in `cell`.
    pub(super) fn cell_number(&self, cell: &str) -> Option<u32> {
        let words = self.cells.words.get_or_init(|| self.plan.word_cells());
        words.get(cell).copied()
    }

    /// The rank of each cell's number among the numbers of `cells`.
    pub(super) fn cell_order(&self, cells: &[String]) -> Option<Vec<usize>> {
        let numbers: Option<Vec<u32>> = cells.iter().map(|cell| self.cell_number(cell)).collect();
        let numbers = numbers?;
        let ranked: BTreeSet<u32> = numbers.iter().copied().collect();
        let ranked: Vec<u32> = ranked.into_iter().collect();
        Some(
            numbers
                .iter()
                .map(|number| ranked.partition_point(|other| other < number))
                .collect(),
        )
    }

    /// What a module that is handed `word` learns.
    pub(super) fn told(&self, word: StaticWord) -> Told {
        match word.name {
            Name::Immediate => Told::Number(word.word),
            Name::Identity(id) => Told::Cell(identity_cell_name(id)),
            Name::Descriptor(row) => Told::Cell(self.descriptor_cell(row)),
        }
    }

    pub(super) fn told_all(&self, words: Vec<StaticWord>) -> Vec<Told> {
        words.into_iter().map(|word| self.told(word)).collect()
    }
}

fn identity_cell_name(id: u32) -> String {
    format!("{CELL_PREFIX}{id}")
}

fn descriptor_cell_name(key: &LayoutKey, shared: bool) -> String {
    let LayoutKey::Descriptor {
        module,
        symbol,
        content,
    } = key
    else {
        unreachable!("a descriptor key")
    };
    if !shared {
        return format!("{CELL_PREFIX}{symbol}");
    }
    let mut bytes = module.clone().into_bytes();
    bytes.push(0);
    bytes.extend_from_slice(content);
    format!(
        "{CELL_PREFIX}{symbol}_{:016x}",
        crate::layout_desc::fnv1a(&bytes)
    )
}

const ROW_TYPE: &str = "{ ptr, ptr }";

fn section(format: RecordFormat) -> &'static str {
    match format {
        RecordFormat::Elf | RecordFormat::Wasm => "perry_word_fix",
        RecordFormat::MachO => "__DATA,__perry_wfix",
        RecordFormat::Coff => ".pwfix$m",
    }
}

/// Declare the cells this module's code named and define its fix-up list:
/// once, when every global of the module is defined.
pub(crate) fn finish_module(module: &mut LlModule, prefix: &str) {
    if !active() {
        return;
    }
    let (mut cells, fixes) = MODULE.with(|m| {
        let mut m = m.borrow_mut();
        (
            std::mem::take(&mut m.used_cells),
            std::mem::take(&mut m.word_fixes),
        )
    });
    let rows: Vec<String> = fixes
        .iter()
        .map(|(global, offset, cell)| {
            format!(
                "{ROW_TYPE} {{ ptr getelementptr (i8, ptr @{global}, i64 {offset}), ptr @{cell} }}"
            )
        })
        .collect();
    cells.extend(fixes.into_iter().map(|(_, _, cell)| cell));
    for cell in cells {
        module.add_raw_global(format!("@{cell} = external hidden constant i32"));
    }
    if rows.is_empty() {
        return;
    }
    let name = format!("perry_word_fix_{prefix}");
    let format = RecordFormat::of(&module.target_triple);
    module.add_raw_global(format!(
        "@{name} = internal global [{} x {ROW_TYPE}] [{}], section \"{}\", align 8",
        rows.len(),
        rows.join(", "),
        section(format)
    ));
    module.add_used_global(&name);
}

/// Define [`FIX_FUNCTION`] in the entry module: it copies the cell of every
/// listed field of the image into the field. False when the program names its
/// words as immediates.
pub(crate) fn define_fix_function(module: &mut LlModule) -> bool {
    if !active() {
        return false;
    }
    let format = RecordFormat::of(&module.target_triple);
    let zero = |name: &str, section: &str| {
        format!(
            "@{name} = internal global {ROW_TYPE} zeroinitializer, section \"{section}\", align 8"
        )
    };
    // The entry module's own zero row: the section exists in every program.
    let (start, stop) = match format {
        RecordFormat::Elf | RecordFormat::Wasm => {
            for bound in ["__start_perry_word_fix", "__stop_perry_word_fix"] {
                module.add_raw_global(format!("@{bound} = external hidden global i8"));
            }
            module.add_raw_global(zero("perry_word_fix_none", section(format)));
            module.add_used_global("perry_word_fix_none");
            ("@__start_perry_word_fix", "@__stop_perry_word_fix")
        }
        RecordFormat::MachO => {
            for end in ["start", "end"] {
                module.add_raw_global(format!(
                    "@\"\\01section${end}$__DATA$__perry_wfix\" = external hidden global i8"
                ));
            }
            module.add_raw_global(zero("perry_word_fix_none", section(format)));
            module.add_used_global("perry_word_fix_none");
            (
                "@\"\\01section$start$__DATA$__perry_wfix\"",
                "@\"\\01section$end$__DATA$__perry_wfix\"",
            )
        }
        RecordFormat::Coff => {
            module.add_raw_global(zero("perry_word_fix_a", ".pwfix$a"));
            module.add_raw_global(zero("perry_word_fix_z", ".pwfix$z"));
            ("@perry_word_fix_a", "@perry_word_fix_z")
        }
    };
    module.add_raw_global(format!(
        "@perry_word_fix_bounds = private constant [2 x ptr] [ptr {start}, ptr {stop}], align 8"
    ));
    let func = module.define_function(FIX_FUNCTION, VOID, vec![]);
    func.linkage = "internal".into();
    func.no_inline = true;
    func.startup = true;
    let next = func.create_block("entry").alloca(I64);
    let head = func.create_block("row").label.clone();
    let body = func.create_block("field").label.clone();
    let write = func.create_block("write").label.clone();
    let step = func.create_block("step").label.clone();
    let done = func.create_block("done");
    done.ret_void();
    let done = done.label.clone();

    let blk = func.block_mut(0).unwrap();
    let first = blk.load(I64, "@perry_word_fix_bounds");
    let end = blk.gep(I8, "@perry_word_fix_bounds", &[(I64, "8")]);
    let end = blk.load(I64, &end);
    blk.store(I64, &first, &next);
    blk.br(&head);

    let blk = func.block_mut(1).unwrap();
    let at = blk.load(I64, &next);
    let more = blk.icmp_ult(I64, &at, &end);
    blk.cond_br(&more, &body, &done);

    let blk = func.block_mut(2).unwrap();
    let row = blk.inttoptr(I64, &at);
    let field = blk.load(I64, &row);
    let listed = blk.icmp_ne(I64, &field, "0");
    blk.cond_br(&listed, &write, &step);

    let blk = func.block_mut(3).unwrap();
    let cell = blk.gep(I8, &row, &[(I64, "8")]);
    let cell = blk.load(PTR, &cell);
    let word = blk.load(I32, &cell);
    let field = blk.inttoptr(I64, &field);
    blk.store(I32, &word, &field);
    blk.br(&step);

    let blk = func.block_mut(4).unwrap();
    let following = blk.add(I64, &at, "16");
    blk.store(I64, &following, &next);
    blk.br(&head);
    true
}

#[cfg(test)]
#[path = "word_cells_tests.rs"]
mod tests;
