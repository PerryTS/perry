//! The string constants a node holds (`Node::strs`, DESIGN SEEDKV): one
//! value lattice beside `prim`. A string literal is a source node holding
//! its one atom (`Gen::str_literal`); copy edges and the filters that pass a
//! string join sets; every other string birth is any string (`STRS_TOP`),
//! the default of `add_prim`. Constant sets
//! are exact, whatever their size: interned sets keep the join cheap.
use crate::model::*;
use crate::pts::{FxHashMap, mix};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// The spelling of a rule-M3 prefix entry: `\u{1}...` is never a program
/// constant (`str_const_atom`).
pub(crate) const PREFIX_MARK: &str = "\u{1}prefix\u{1}";
/// Past this many `c + d` prefixes one `+` keeps the left constants only.
/// The spelling of a rule-K7 infix entry, `INFIX_MARK` + `c`: "a String
/// that contains the ASCII character `c`", `c` no IdentifierPart (ECMA-262
/// 12.7: not `[A-Za-z0-9_$]`), so no built-in member name contains it.
pub(crate) const INFIX_MARK: &str = "\u{1}infix\u{1}";
/// The spelling of a rule-M4 suffix entry, `SUFFIX_MARK` + `s`: "a String
/// that ends with `s`" (`s` not empty).
pub(crate) const SUFFIX_MARK: &str = "\u{1}suffix\u{1}";

/// The end of every NativeFunction text perry's runtime prints for a
/// builtin function (`function_source_for_func_ptr`, the class and closure
/// forms): `function NAME() { [native code] }` (ECMA-262 20.2.3.5).
pub(crate) const NATIVE_CODE_TAIL: &str = "[native code] }";
/// The spelling of an exclusion entry, `EXCL_MARK` + 32 hex digits (a set
/// E of ASCII characters, bit c for c) + `\u{1}` + `s`: "a String `X + s`
/// where X holds no character of E" (`s` may be empty; it may hold E's
/// characters).
pub(crate) const EXCL_MARK: &str = "\u{1}excl\u{1}";
/// The spelling of a rule PREFIX-AND-FREE entry, `PFXEXCL_MARK` + 32 hex
/// digits (a set E of ASCII characters) + 8 hex digits (the byte length of
/// `p`) + `p` + `s`: "a String `p X s` where X holds no character of E"
/// (`p` not empty, a program constant's text; `s` may be empty). It is a
/// prefix entry of `p` (`atom_prefix`) and an exclusion entry of
/// `E \ chars(p)` and `s` (`atom_excl`) at once.
pub(crate) const PFXEXCL_MARK: &str = "\u{1}pfxexcl\u{1}";
pub(super) const PLUS_PREFIXES_K: usize = 256;
/// ToString of `undefined`, `null`, `true` and `false` (ECMA-262 7.1.17).
const NAMED_TEXTS: [&str; 4] = ["undefined", "null", "true", "false"];
/// Every character of a Number's text (ECMA-262 6.1.6.1.20: digits, the
/// sign and exponent characters, "NaN", "Infinity").
const NUM_TEXT_CHARS: &str = "0123456789+-.eNaInfity";
/// Every character of an integer's text below 10^21, and of a BigInt's.
const INT_TEXT_CHARS: &str = "0123456789-";
/// The characters of the text of NaN, an infinity or an integer within
/// 2^53 (rule INT-OR-NAN).
const INT_NAN_TEXT_CHARS: &str = "0123456789-NaInfity";
/// The ASCII letters: the only ASCII characters a case mapping produces
/// from, or maps to, another code point (Unicode Default Case Conversion:
/// letters map to letters and combining marks).
const ASCII_LETTERS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";

/// The ASCII characters of `s` (bit c for c).
pub(crate) fn ascii_mask(s: &str) -> u128 {
    // Every byte of a character beyond ASCII is 0x80 or more.
    let mut m = [0u64; 2];
    for &b in s.as_bytes() {
        if b < 0x80 {
            m[(b >> 6) as usize] |= 1 << (b & 63);
        }
    }
    u128::from(m[1]) << 64 | u128::from(m[0])
}

/// Appends the lowest `digits` hexadecimal digits of `v`, leading zeros
/// written.
fn push_hex(out: &mut String, v: u128, digits: u32) {
    for i in (0..digits).rev() {
        out.push(char::from(
            b"0123456789abcdef"[(v >> (4 * i)) as usize & 15],
        ));
    }
}

#[cfg(test)]
type StringPart = Result<String, (u128, String)>;

/// The value of `s`, hexadecimal digits as `push_hex` writes them (at most
/// 32; `None`: another character).
fn read_hex(s: &str) -> Option<u128> {
    const DIGIT: [u8; 256] = {
        let mut t = [0xff; 256];
        let mut i = 0;
        while i < 16 {
            t[b"0123456789abcdef"[i] as usize] = i as u8;
            i += 1;
        }
        t
    };
    let (mut v, mut bad) = (0, 0);
    for half in s.as_bytes().chunks(16) {
        let mut x = 0u64;
        for &b in half {
            let d = DIGIT[b as usize];
            bad |= d;
            x = x << 4 | u64::from(d & 15);
        }
        v = v << (4 * half.len()) | u128::from(x);
    }
    (bad < 16).then_some(v)
}

/// A text the `+` rules read in place: bytes `start..end` of an atom's
/// spelling (a constant, or the prefix or suffix inside an entry), or a
/// fixed text. `Model::txt` reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Txt {
    Atom(Atom, u32, u32),
    Lit(&'static str),
}

/// A concatenation part (`excl_parts`): a constant (`Ok`) or an exclusion
/// entry `(E, s)` (`Err`), its texts read in place.
type Part = Result<Txt, (u128, Txt)>;

/// The inputs of one `Model::m3_products` beside the two sets: may the
/// right operand be any other text, its parts with their `gated`, and may
/// two constants give their concatenation (rule R-SUM-CONST-PART).
#[derive(PartialEq, Eq)]
struct SumRight {
    open: bool,
    exact: bool,
    parts: Option<Arc<[Part]>>,
    gated: bool,
}

type PartsAround = (Vec<Part>, Vec<Part>, Arc<[Part]>);

type SumOf = (SumRight, (StrSet, bool));

/// Results of the `+` rules over large operand sets. The copies of one
/// sum in a context-sensitive function see the same sets one after the
/// other, and each result is a function of the key alone: atoms and
/// interned sets never change.
#[derive(Default)]
pub struct SumMemo {
    /// `Model::excl_parts`: per set, the parts of the other values before
    /// and after the set's own, and the result.
    parts: FxHashMap<StrSet, Vec<PartsAround>>,
    /// `Model::plus_strs_m3`: per pair of sets.
    sums: FxHashMap<(StrSet, StrSet), Vec<SumOf>>,
}

/// The products of one sum past the product limit, by head (`None`: no known
/// start) and suffix: what every product of the pair excludes, and the
/// single masks while the result may still name them all.
///
/// Rule SUM-ONE-MASK, ECMA-262 13.15.3 ApplyStringOrNumericBinaryOperator
/// (string-concatenation) and 6.1.4: a result of more than
/// `PLUS_PREFIXES_K` entries holds one entry `h X s` per pair, X free of
/// what all its products exclude. A string free of `E1` is free of every
/// subset of `E1`, so that entry spells every string its products spell.
/// Heads and suffixes are bounded by the operands' texts, but a sum that
/// feeds its own left operand (`flow += name + '\n'` in a loop) made one
/// mask per set of names passed on the way.
#[derive(Default)]
struct PastLimit {
    pairs: BTreeMap<(Option<String>, String), (u128, BTreeSet<u128>)>,
    /// The masks held over all pairs; past `PLUS_PREFIXES_K` none is added.
    masks: usize,
}

impl PastLimit {
    fn add(&mut self, head: Option<&str>, e: u128, s: &str) {
        let pair = (head.map(str::to_string), s.to_string());
        let (all, masks) = self.pairs.entry(pair).or_insert((!0, BTreeSet::new()));
        *all &= e;
        if self.masks <= PLUS_PREFIXES_K && masks.insert(e) {
            self.masks += 1;
        }
    }

    /// The entries (head, mask, suffix) of a result that holds `others`
    /// entries beside them.
    fn entries(self, others: usize, sabotage: bool) -> Vec<(Option<String>, u128, String)> {
        let join = self.masks + others > PLUS_PREFIXES_K;
        let mut out = Vec::new();
        for ((h, s), (all, masks)) in self.pairs {
            if join {
                let lost = masks.first().filter(|_| sabotage).map_or(0, |m| !m);
                out.push((h, all | lost, s));
            } else {
                out.extend(masks.into_iter().map(|e| (h.clone(), e, s.clone())));
            }
        }
        out
    }
}

/// `Model::str_set_class`: the set holds a span (R-SUBSTR-SPAN).
pub(crate) const SET_SPAN: u8 = 1;
/// `Model::str_set_class`: the set holds an entry that is no span.
pub(crate) const SET_ENTRY: u8 = 2;

/// The spelling of the prefix entry of `p` (`Model::prefix_atom`).
fn prefix_key(p: &str) -> String {
    format!("{PREFIX_MARK}{p}")
}

/// The spelling of the exclusion entry of `e` and `s`, a suffix entry with
/// nothing excluded (`Model::excl_atom`; `None`: any string).
fn excl_key(e: u128, s: &str) -> Option<String> {
    if e == 0 {
        return (!s.is_empty()).then(|| format!("{SUFFIX_MARK}{s}"));
    }
    Some(format!("{EXCL_MARK}{e:032x}\u{1}{s}"))
}

/// The spelling of the entry `p X s` (`Model::pfx_excl_atom`).
fn pfx_excl_key(p: &str, e: u128, s: &str) -> String {
    if e == 0 && s.is_empty() {
        return prefix_key(p);
    }
    let mut k = String::with_capacity(PFXEXCL_MARK.len() + 40 + p.len() + s.len());
    k.push_str(PFXEXCL_MARK);
    push_hex(&mut k, e, 32);
    push_hex(&mut k, p.len() as u128, 8);
    k.push_str(p);
    k.push_str(s);
    k
}

#[derive(Default)]
struct SuffixMasks {
    first: std::collections::HashMap<u128, usize>,
    by_bits: Vec<u128>,
}

impl SuffixMasks {
    fn insert(&mut self, mask: u128, index: usize) {
        if let std::collections::hash_map::Entry::Vacant(entry) = self.first.entry(mask) {
            entry.insert(index);
            self.by_bits.push(mask);
        }
    }

    fn prepare(&mut self) {
        self.by_bits
            .sort_unstable_by_key(|mask| (mask.count_ones(), *mask));
    }

    fn covers(&self, permitted: u128, own: usize) -> bool {
        // The first identical part wins. At another suffix this match is a
        // strict containment; the target's own index cannot occur there.
        if self
            .first
            .get(&permitted)
            .is_some_and(|&index| index != own)
        {
            #[cfg(test)]
            tests::coverage_check();
            return true;
        }
        let bits = permitted.count_ones();
        self.by_bits
            .iter()
            .take_while(|mask| mask.count_ones() < bits)
            .any(|&mask| {
                #[cfg(test)]
                tests::coverage_check();
                mask & permitted == mask
            })
    }
}

/// Which parts `canonical_parts` keeps, of the parts' texts.
fn canonical_keep(out: &[Result<&str, (u128, &str)>]) -> Vec<bool> {
    let mut suffixes: std::collections::HashMap<&str, SuffixMasks> = Default::default();
    let mut lengths = std::collections::BTreeSet::new();
    for (index, part) in out.iter().enumerate() {
        if let Err((mask, suffix)) = *part {
            suffixes.entry(suffix).or_default().insert(mask, index);
            lengths.insert(suffix.len());
        }
    }
    for masks in suffixes.values_mut() {
        masks.prepare();
    }
    let mut constants = std::collections::HashSet::new();
    out.iter()
        .enumerate()
        .map(|(index, part)| {
            let (text, mask) = match *part {
                Ok(text) => {
                    if !constants.insert(text) {
                        return false;
                    }
                    (text, !0u128)
                }
                Err((mask, suffix)) => (suffix, mask),
            };
            // Only suffixes actually present can cover this part. Requiring a
            // UTF-8 boundary is equivalent to matching a valid String suffix.
            !lengths.range(..=text.len()).any(|length| {
                let offset = text.len() - length;
                if !text.is_char_boundary(offset) {
                    return false;
                }
                suffixes.get(&text[offset..]).is_some_and(|masks| {
                    // A covering mask is a subset of the target mask and may
                    // exclude no character in the intervening prefix. Equal
                    // cardinality implies equality, handled by the hash index.
                    masks.covers(mask & !ascii_mask(&text[..offset]), index)
                })
            })
        })
        .collect()
}

#[cfg(test)]
fn canonical_parts(out: Vec<StringPart>) -> Vec<StringPart> {
    let keep = canonical_keep(
        &out.iter()
            .map(|p| match p {
                Ok(t) => Ok(t.as_str()),
                Err((e, s)) => Err((*e, s.as_str())),
            })
            .collect::<Vec<_>>(),
    );
    out.into_iter()
        .zip(keep)
        .filter_map(|(part, keep)| keep.then_some(part))
        .collect()
}

/// Every atom of `small` is in `big` (both sorted, distinct). Each atom is
/// found by a galloping search from where the previous one was found, so
/// the cost is at most a constant times that of the merge `strs_join`
/// would make (|small| + |big|), and near |small| * log(|big| / |small|)
/// when `small` is much shorter.
fn sorted_subset(small: &[Atom], big: &[Atom]) -> bool {
    if small.len() > big.len() {
        return false;
    }
    let mut i = 0;
    for &t in small {
        // big[..i] < t. Gallop: probe i, i+1, i+3, i+7, ... until a probe
        // is >= t or past the end; then search the last gap.
        let mut j = i;
        let mut step = 1;
        while j < big.len() && big[j] < t {
            i = j + 1;
            j += step;
            step *= 2;
        }
        let end = j.min(big.len());
        let k = i + big[i..end].partition_point(|&x| x < t);
        if big.get(k) != Some(&t) {
            return false;
        }
        i = k + 1;
    }
    true
}

/// The length of the run `a` and `b` start with, compared a chunk of
/// eight atoms at a time.
fn common_prefix(a: &[Atom], b: &[Atom]) -> usize {
    const CHUNK: usize = 8;
    let max = a.len().min(b.len());
    let mut n = 0;
    while n + CHUNK <= max && a[n..n + CHUNK] == b[n..n + CHUNK] {
        n += CHUNK;
    }
    while n < max && a[n] == b[n] {
        n += 1;
    }
    n
}

/// The sorted union of the sorted, distinct lists `x` and `small`, appended
/// to `out`: each member of `small` is placed by a galloping search in what
/// is left of `x` (probes i, i+1, i+3, i+7, ..., then a binary search of the
/// last gap, as `sorted_subset`), and the run of `x` before it is copied
/// whole. The probes cost at most what a merge step by step costs. Returns
/// the content hash (`StrSetIndex`) of the members of `small` not in `x`.
fn sorted_union_into(x: &[Atom], small: &[Atom], out: &mut Vec<Atom>) -> u64 {
    let mut added = 0u64;
    let mut i = 0;
    for &t in small {
        let mut lo = i;
        let mut j = i;
        let mut step = 1;
        while j < x.len() && x[j] < t {
            lo = j + 1;
            j += step;
            step *= 2;
        }
        let end = j.min(x.len());
        let k = lo + x[lo..end].partition_point(|&a| a < t);
        out.extend_from_slice(&x[i..k]);
        out.push(t);
        if x.get(k) == Some(&t) {
            i = k + 1;
        } else {
            added = added.wrapping_add(mix(t));
            i = k;
        }
    }
    out.extend_from_slice(&x[i..]);
    added
}

/// The index of the interned string-constant sets (`Model::str_sets`): a
/// set's content hash, the sum of its atoms' `pts::mix` (so a union's hash
/// is one set's plus its added atoms'), maps to the one set of that content
/// (`more` holds the rare further sets of a hash). Its entries are the sets'
/// positions in `str_sets`, which holds the atoms once.
#[derive(Default, Debug)]
pub struct StrSetIndex {
    first: FxHashMap<u64, StrSet>,
    more: FxHashMap<u64, Vec<StrSet>>,
    /// The content hash of each set, by position.
    hashes: Vec<u64>,
}

impl StrSetIndex {
    /// The set of content hash `hash` that `eq` accepts.
    fn find(&self, hash: u64, eq: impl Fn(StrSet) -> bool) -> Option<StrSet> {
        if let Some(&s) = self.first.get(&hash).filter(|&&s| eq(s)) {
            return Some(s);
        }
        self.more.get(&hash)?.iter().copied().find(|&s| eq(s))
    }

    /// Set `s`, the next position, has content hash `hash`.
    fn insert(&mut self, hash: u64, s: StrSet) {
        debug_assert_eq!(s as usize, self.hashes.len());
        self.hashes.push(hash);
        match self.first.entry(hash) {
            std::collections::hash_map::Entry::Vacant(e) => {
                e.insert(s);
            }
            std::collections::hash_map::Entry::Occupied(_) => {
                self.more.entry(hash).or_default().push(s);
            }
        }
    }

    /// The content hash of the finite set `s` (`STRS_RUN` clear).
    fn hash_of(&self, s: StrSet) -> u64 {
        self.hashes[(s - STRS_SET0) as usize]
    }
}

/// The Number-to-String names that are no digit string (ECMA-262
/// 6.1.6.1.20 Number::toString steps 1-4): keys a program writes via
/// `obj[NaN]`, `obj[1 / 0]`, `obj[-1 / 0]`. Interned before the solve
/// (`solve_fixpoint`), so a key that names one is a spelled name, as the
/// keys a program writes are (`Model::spelled_atoms`).
pub(crate) const NUMBER_KEY_NAMES: [&str; 3] = ["NaN", "Infinity", "-Infinity"];

/// Rule R-KEY-UNION: the keys the entries of one string set name. A computed
/// key is one of the set's Strings (ECMA-262 7.1.19: a String key is itself),
/// so a read, store or call under it is one under each of `keys`, all with
/// one destination or value.
///
/// A constant is its own name. The solver entries (`p*`, `*s`, `X s`, `*c*`)
/// are one shape, which admits a name when one of them does: what the
/// operation does under the union is what it does under every entry, since
/// each lookup asks a shape only which names it may spell
/// (`Model::key_may_name`, `shapes_meet`). An operation that keeps no names
/// apart for one entry covers there what the others name too.
#[derive(Default)]
pub(crate) struct EntryKeys {
    /// The constants, then the union of the solver entries.
    pub(crate) keys: Vec<Key>,
    /// An entry may spell any key.
    pub(crate) any: bool,
}

pub(crate) type EntryKeysRef = Arc<EntryKeys>;

impl Model {
    /// The interned set of `atoms` (sorted, distinct).
    pub(crate) fn str_set(&mut self, atoms: &[Atom]) -> StrSet {
        let hash = atoms.iter().fold(0u64, |h, &a| h.wrapping_add(mix(a)));
        self.str_set_hashed(atoms, hash)
    }

    /// `str_set` of `atoms` whose content hash (`StrSetIndex`) is `hash`.
    fn str_set_hashed(&mut self, atoms: &[Atom], hash: u64) -> StrSet {
        if atoms.is_empty() {
            return STRS_NONE;
        }
        let sets = &self.str_sets;
        if let Some(s) = self
            .str_set_index
            .find(hash, |s| *sets[s as usize] == *atoms)
        {
            return STRS_SET0 + s;
        }
        let s = self.str_sets.len() as StrSet;
        let class = atoms.iter().fold(0, |c, &a| {
            c | match (self.atom_is_mark(a), self.atom_span(a)) {
                (_, Some(_)) => SET_SPAN,
                (true, None) => SET_ENTRY,
                (false, None) => 0,
            }
        });
        self.str_set_class.push(class);
        self.str_sets.push(atoms.into());
        self.str_set_index.insert(hash, s);
        STRS_SET0 + s
    }

    /// The atoms of a finite set (empty for none and ⊤).
    pub(crate) fn str_atoms(&self, s: StrSet) -> &[Atom] {
        if s < STRS_SET0 {
            return &[];
        }
        &self.str_sets[((s & !STRS_RUN) - STRS_SET0) as usize]
    }

    /// `s` as the result of a solver rule (`STRS_RUN`): a finite set gains
    /// the bit; none and any string stay.
    pub(crate) fn run_born(&self, s: StrSet) -> StrSet {
        if s & !STRS_RUN >= STRS_SET0 {
            s | STRS_RUN
        } else {
            s
        }
    }

    /// A string produced by a modeled string operation can name any property
    /// when its transfer loses precision. Scalar operations can still
    /// refine that result, e.g. by concatenating a known suffix.
    pub(crate) fn generated_strs(&self, set: StrSet) -> StrSet {
        if set == STRS_TOP {
            STRS_ALL
        } else {
            self.run_born(set)
        }
    }

    /// Does a represented string entry admit this name? An unknown birth
    /// has no entries. A prefix-and-free entry requires both boundaries
    /// and applies its exclusion mask only to the intervening characters.
    pub(crate) fn strs_can_spell(&self, set: StrSet, name: &str) -> bool {
        set == STRS_ALL
            || self.str_atoms(set).iter().any(|&a| {
                if !self.atom_is_mark(a) {
                    return self.atoms[a as usize] == name;
                }
                if let Some(sp) = self.atom_span(a) {
                    return self.span_admits(&sp, name);
                }
                if let Some((p, e, s)) = self.atom_pfx_excl(a) {
                    return name
                        .strip_prefix(p)
                        .and_then(|n| n.strip_suffix(s))
                        .is_some_and(|mid| ascii_mask(mid) & e == 0);
                }
                if let Some((e, s)) = self.atom_excl(a) {
                    return name
                        .strip_suffix(s)
                        .is_some_and(|head| ascii_mask(head) & e == 0);
                }
                if let Some(p) = self.atom_prefix(a) {
                    return name.starts_with(p);
                }
                if let Some(s) = self.atom_suffix(a) {
                    return name.ends_with(s);
                }
                self.atom_infix(a).is_none_or(|c| name.contains(c))
            })
    }

    /// The join (union) of two sets.
    /// The result carries `STRS_RUN` when either side does.
    ///
    /// P-PROTOKEY excludes a class's own prototype for an unknown birth.
    /// Joining one with a represented string that admits "prototype"
    /// therefore requires the unrestricted string entry.
    pub(crate) fn strs_join(&mut self, a: StrSet, b: StrSet) -> StrSet {
        if a == b || b == STRS_NONE {
            return a;
        }
        if a == STRS_NONE {
            return b;
        }
        if strs_unrestricted(a) || strs_unrestricted(b) {
            let other = if strs_unrestricted(a) { b } else { a };
            return if self.strs_reflective(other) {
                other
            } else if a == STRS_ALL || b == STRS_ALL || self.strs_can_spell(other, "prototype") {
                STRS_ALL
            } else {
                STRS_TOP
            };
        }
        let run = (a | b) & STRS_RUN;
        if a & !STRS_RUN == b & !STRS_RUN {
            return a | run;
        }
        let x = self.str_atoms(a);
        let y = self.str_atoms(b);
        // A side that holds the other is the union: its set is already
        // interned (`str_set` is the only maker of a set, one id per
        // contents), so the merge below would rebuild it only to find it.
        if a & !STRS_RUN >= STRS_SET0 && b & !STRS_RUN >= STRS_SET0 {
            if sorted_subset(y, x) {
                return a | run;
            }
            if sorted_subset(x, y) {
                return b | run;
            }
        }
        let mut v: Vec<Atom> = Vec::with_capacity(x.len() + y.len());
        // The union's content hash: `a`'s plus that of `b`'s atoms `a` lacks.
        let mut hash = self.str_set_index.hash_of(a & !STRS_RUN);
        let (mut i, mut j) = (0, 0);
        while i < x.len() || j < y.len() {
            let next = match (x.get(i), y.get(j)) {
                (Some(&p), Some(&q)) if p == q => {
                    i += 1;
                    j += 1;
                    p
                }
                (Some(&p), Some(&q)) if p < q => {
                    i += 1;
                    p
                }
                (Some(_), Some(&q)) => {
                    j += 1;
                    hash = hash.wrapping_add(mix(q));
                    q
                }
                (Some(&p), None) => {
                    i += 1;
                    p
                }
                (None, Some(&q)) => {
                    j += 1;
                    hash = hash.wrapping_add(mix(q));
                    q
                }
                (None, None) => unreachable!(),
            };
            v.push(next);
        }
        let s = self.str_set_hashed(&v, hash);
        if s >= STRS_SET0 { s | run } else { s }
    }

    /// Joins `s` into `n`'s strings; true when they grew.
    pub(crate) fn join_strs(&mut self, n: NodeId, s: StrSet) -> bool {
        let old = self.nodes[n as usize].strs;
        let new = self.strs_join(old, s);
        if new == old {
            return false;
        }
        let node = &mut self.nodes[n as usize];
        node.strs = new;
        node.set_dstrs(true);
        // Any string to a finite set (a reflective one): the node now holds
        // only that set (`strs_join`). Successors may lack atoms it sent
        // before: its next delivery is whole (`strs_delta`).
        if strs_unrestricted(old) && !strs_unrestricted(new) {
            node.strs_restart = self.strs_epoch;
            node.strs_sent = STRS_NONE;
        }
        true
    }

    /// The atoms `cur` holds beyond `prev` (`Node::strs_sent`, the strings
    /// last delivered along every edge), into `out`; true when a delivery
    /// may send only them: both finite, and every atom of `prev` still in
    /// `cur` (a node that went ⊤ and then reflective may have dropped one,
    /// `strs_join`). Atoms gained only, no set interned.
    pub(crate) fn strs_delta(&self, prev: StrSet, cur: StrSet, out: &mut Vec<Atom>) -> bool {
        out.clear();
        if prev == cur || prev & !STRS_RUN < STRS_SET0 || cur & !STRS_RUN < STRS_SET0 {
            return false;
        }
        let (p, c) = (self.str_atoms(prev), self.str_atoms(cur));
        // Walk both lists: a run they share is skipped a chunk at a time
        // (`common_prefix`); an atom of `cur` before `prev`'s next one is
        // gained, one of `prev` before `cur`'s next one is gone.
        let (mut i, mut k) = (0, 0);
        loop {
            let n = common_prefix(&p[i..], &c[k..]);
            i += n;
            k += n;
            if i == p.len() {
                out.extend_from_slice(&c[k..]);
                return !out.is_empty();
            }
            if k == c.len() || p[i] < c[k] {
                return false;
            }
            out.push(c[k]);
            k += 1;
        }
    }

    /// `join_strs(n, cur)` for a delivery from a node whose strings were
    /// `prev` at its last delivery and are `cur` now, `delta` the atoms
    /// `cur` gained (`strs_delta`). The receiver joined `prev` (or more) then.
    /// A finite receiver holds the union of every set it joined since it
    /// last went from any string to a finite set (`Node::strs_restart`):
    /// from none or a finite set `strs_join` keeps every atom (a finite set
    /// joined with any string is any string, or the set itself when it is
    /// reflective; only any string joined with a reflective set drops what
    /// the node held before). When that restart came before the source's
    /// last delivery (an earlier `strs_epoch` than `strs_src_at`), the
    /// receiver joined `prev` after it. So its atoms hold `prev`'s: its union with `cur`
    /// is its union with `delta`, and each branch of `strs_join` gives the
    /// same set (`delta` held iff `cur` held; a merge equal to `cur` is
    /// `cur`'s id, one id per contents). Any other receiver joins `cur`.
    pub(crate) fn join_strs_delta(&mut self, n: NodeId, cur: StrSet, delta: &[Atom]) -> bool {
        let old = self.nodes[n as usize].strs;
        if old & !STRS_RUN < STRS_SET0 || self.nodes[n as usize].strs_restart >= self.strs_src_at {
            return self.join_strs(n, cur);
        }
        let run = (old | cur) & STRS_RUN;
        let x = self.str_atoms(old);
        let new = if old == cur || sorted_subset(delta, x) {
            old | run
        } else {
            let mut v: Vec<Atom> = Vec::with_capacity(x.len() + delta.len());
            let added = sorted_union_into(x, delta, &mut v);
            let hash = self
                .str_set_index
                .hash_of(old & !STRS_RUN)
                .wrapping_add(added);
            self.str_set_hashed(&v, hash) | run
        };
        if new == old {
            return false;
        }
        let node = &mut self.nodes[n as usize];
        node.strs = new;
        node.set_dstrs(true);
        true
    }

    /// Rule SYM-ID: joins `s` into `n`'s Symbol identities (`Node::syms`);
    /// true when they grew. A union of atom sets, ⊤ (`STRS_TOP`, any
    /// Symbol) absorbing; the atoms are program sites, finitely many.
    pub(crate) fn join_syms(&mut self, n: NodeId, s: StrSet) -> bool {
        let old = self.nodes[n as usize].syms;
        let new = match (old, s) {
            (o, x) if o == x || x == STRS_NONE => o,
            (STRS_NONE, x) => x,
            (o, x) if o < STRS_SET0 || x < STRS_SET0 => STRS_TOP,
            (o, x) => {
                let mut v = self.str_atoms(o).to_vec();
                for &a in self.str_atoms(x) {
                    if !v.contains(&a) {
                        v.push(a);
                    }
                }
                v.sort_unstable();
                self.str_set(&v)
            }
        };
        if new == old {
            return false;
        }
        let node = &mut self.nodes[n as usize];
        node.syms = new;
        node.set_dsyms(true);
        true
    }

    /// Rule SYM-ID: the property keys the Symbols of key node `n` name when
    /// it may hold a Symbol and each is known (`Node::syms` an atom set);
    /// `None` for no Symbol or one of unknown identity. Each Symbol names its
    /// property under every spelling the model gives that property: the
    /// `[util.inspect.custom]` hook's Symbol
    /// (`Symbol.for("nodejs.util.inspect.custom")`, `INSPECT_CUSTOM_SF`) is
    /// also the key HIR gives a class's `[inspect.custom]()` method and the
    /// formatter's hook reads (`INSPECT_CUSTOM_METHOD`, perry-runtime
    /// formatting.rs `inspect_custom_hook`: the own entry under that Symbol,
    /// else the class method), as `key_may_name_str` matches the two for a
    /// key shape.
    pub(crate) fn known_syms(&mut self, n: NodeId) -> Option<Vec<Atom>> {
        let node = &self.nodes[n as usize];
        if node.prim & prim::SYMBOL == 0 || node.syms < STRS_SET0 {
            return None;
        }
        let mut atoms = self.str_atoms(node.syms).to_vec();
        if atoms
            .iter()
            .any(|&a| self.atoms[a as usize] == INSPECT_CUSTOM_SF)
        {
            atoms.push(self.atom(INSPECT_CUSTOM_METHOD));
        }
        Some(atoms)
    }

    /// Rule M3: the entry for "a string that starts with `p`" (a solver
    /// spelling: no program constant is spelled so, `str_const_atom`).
    pub(crate) fn prefix_atom(&mut self, p: &str) -> Atom {
        self.atom(&prefix_key(p))
    }

    /// The text `t` stands for.
    pub(crate) fn txt(&self, t: Txt) -> &str {
        match t {
            Txt::Atom(a, i, j) => &self.atoms[a as usize][i as usize..j as usize],
            Txt::Lit(s) => s,
        }
    }

    /// `part`, a slice of atom `a`'s spelling, as a `Txt`.
    fn txt_in(&self, a: Atom, part: &str) -> Txt {
        let whole = self.atoms[a as usize].as_str();
        let i = part.as_ptr() as usize - whole.as_ptr() as usize;
        debug_assert!(i + part.len() <= whole.len() && &whole[i..i + part.len()] == part);
        Txt::Atom(a, i as u32, (i + part.len()) as u32)
    }

    /// Atom `a`'s whole spelling as a `Txt`.
    fn txt_of(&self, a: Atom) -> Txt {
        Txt::Atom(a, 0, self.atoms[a as usize].len() as u32)
    }

    /// `SET_SPAN` and `SET_ENTRY` of `s` (0: constants only, or no set).
    pub(crate) fn strs_class(&self, s: StrSet) -> u8 {
        let s = s & !STRS_RUN;
        if s < STRS_SET0 {
            return 0;
        }
        self.str_set_class[(s - STRS_SET0) as usize]
    }

    /// The known prefix an entry stands for (`None`: a constant).
    pub(crate) fn atom_prefix(&self, a: Atom) -> Option<&str> {
        self.atoms[a as usize]
            .strip_prefix(PREFIX_MARK)
            .or_else(|| self.atom_pfx_excl(a).map(|x| x.0))
    }

    /// Rule PREFIX-AND-FREE: the entry `p X s`, X free of `e`; with nothing
    /// excluded and no suffix the prefix entry of `p`.
    pub(crate) fn pfx_excl_atom(&mut self, p: &str, e: u128, s: &str) -> Atom {
        self.atom(&pfx_excl_key(p, e, s))
    }

    /// The prefix, the excluded set and the suffix of a PREFIX-AND-FREE
    /// entry.
    pub(crate) fn atom_pfx_excl(&self, a: Atom) -> Option<(&str, u128, &str)> {
        let r = self.atoms[a as usize].strip_prefix(PFXEXCL_MARK)?;
        let e = read_hex(r.get(..32)?)?;
        let n = read_hex(r.get(32..40)?)? as usize;
        let r = r.get(40..)?;
        Some((r.get(..n)?, e, r.get(n..)?))
    }

    /// Rule K7: the entry for "a String that contains `c`".
    pub(crate) fn infix_atom(&mut self, c: char) -> Atom {
        self.atom(&format!("{INFIX_MARK}{c}"))
    }

    /// The suffix entry of `s`.
    pub(crate) fn suffix_atom(&mut self, s: &str) -> Atom {
        self.atom(&format!("{SUFFIX_MARK}{s}"))
    }

    /// The known suffix of a suffix entry (`None`: no suffix entry).
    pub(crate) fn atom_suffix(&self, a: Atom) -> Option<&str> {
        self.atoms[a as usize].strip_prefix(SUFFIX_MARK)
    }

    /// The exclusion entry of `e` and `s`; with no excluded character a
    /// suffix entry (`None` for `s` empty: any string).
    pub(crate) fn excl_atom(&mut self, e: u128, s: &str) -> Option<Atom> {
        excl_key(e, s).map(|k| self.atom(&k))
    }

    /// The excluded set and the known suffix of an exclusion entry.
    /// A PREFIX-AND-FREE entry `p X s` is `(p X) s`, whose head holds no
    /// character of E that `p` lacks.
    pub(crate) fn atom_excl(&self, a: Atom) -> Option<(u128, &str)> {
        if let Some((p, e, s)) = self.atom_pfx_excl(a) {
            return Some((e & !ascii_mask(p), s));
        }
        let r = self.atoms[a as usize].strip_prefix(EXCL_MARK)?;
        let e = u128::from_str_radix(r.get(..32)?, 16).ok()?;
        Some((e, r.get(33..)?))
    }

    /// The character an infix entry stands for (`None`: no infix entry).
    pub(crate) fn atom_infix(&self, a: Atom) -> Option<char> {
        self.atoms[a as usize]
            .strip_prefix(INFIX_MARK)
            .and_then(|r| r.chars().next())
    }

    /// Node `n` holds Strings only, each a program constant (no prefix,
    /// suffix, infix or exclusion entry, no other value).
    pub(crate) fn const_str_key(&self, n: NodeId) -> bool {
        let node = &self.nodes[n as usize];
        node.prim == prim::STR
            && node.pts.is_empty()
            && node.strs >= STRS_SET0
            && self
                .str_atoms(node.strs)
                .iter()
                .all(|&a| !self.atom_is_mark(a) || self.atom_span(a).is_some())
    }

    /// P-PROTOKEY: the Strings a reflective own-key enumeration gives
    /// (`Object.getOwnPropertyNames`, ECMA-262 20.1.2.10; `Reflect.ownKeys`,
    /// 28.1.11; the keys of `Object.getOwnPropertyDescriptors`, 20.1.2.9)
    /// when the keys are not known: any String, as the prefix entry of ""
    /// (rule M3: every String starts with ""), whose shape is the glob `*`
    /// (`any_string_shape`). A read under it reads every own key a String
    /// may name, a class constructor's `prototype` among them; a key of
    /// unknown String (`STRS_TOP`, shape 0) does not (`class_any_read`).
    pub(crate) fn reflective_key_strs(&mut self) -> StrSet {
        let a = self.prefix_atom("");
        let set = self.str_set(&[a]);
        self.run_born(set)
    }

    /// Rule STR-KEYS: the own String keys of a String value (ECMA-262
    /// 10.4.3.3 [[OwnPropertyKeys]] of a String exotic object: its integer
    /// indices below its length, then `length`, which is not enumerable,
    /// 10.4.3.1 / 10.4.3.5 StringGetOwnProperty): each index is ToString
    /// of an integer, spelled of ASCII digits only (6.1.6.1.20). So the
    /// keys are the exclusion entry "a String holding no ASCII character
    /// but a digit" (`EXCL_MARK`), a superset of the index names that
    /// holds no member name of an intrinsic prototype (each has a letter);
    /// with `length` the own names (20.1.2.10). Born at run time
    /// (`run_born`).
    pub(crate) fn string_own_key_strs(&mut self, length: bool) -> StrSet {
        let mut v = vec![self.string_index_atom()];
        if length {
            v.push(self.atom("length"));
        }
        v.sort_unstable();
        let set = self.str_set(&v);
        self.run_born(set)
    }

    /// Rule STR-KEYS: a String's index names as one entry, "a String
    /// holding no ASCII character but a digit" (`string_own_key_strs`).
    pub(crate) fn string_index_atom(&mut self) -> Atom {
        let e = !ascii_mask("0123456789");
        self.excl_atom(e, "").expect("a non-empty exclusion")
    }

    /// Rules EK-ARRAY, EK-ENTRY: the names a Number key spells (7.1.19 ToPropertyKey
    /// of a Number or BigInt is its ToString, 6.1.6.1.20 / 6.1.6.2.21):
    /// ASCII digits with `.`, `e`, `+`, `-`, or `NaN`, `Infinity`,
    /// `-Infinity`. As entries: the exclusion entry "no ASCII character but
    /// those" and the three names, a superset that holds no member name of
    /// an intrinsic prototype.
    pub(crate) fn number_key_atoms(&mut self) -> Vec<Atom> {
        let e = !ascii_mask("0123456789.e+-");
        let mut v = vec![self.excl_atom(e, "").expect("a non-empty exclusion")];
        for name in NUMBER_KEY_NAMES {
            v.push(self.atom(name));
        }
        v
    }

    /// Rule PX-KEY-NUM: the Strings ToPropertyKey of a Number gives
    /// (ECMA-262 7.1.19, 6.1.6.1.20 Number::toString), as one set: the
    /// entries `number_key_atoms`. A computed key holding it reads by the
    /// entries' shapes (`key_entry_shapes`): the elements and numeric
    /// names, no member name of an intrinsic prototype; an equality with a
    /// constant no entry spells is false (`strs_can_spell`). Born at run
    /// time (`run_born`).
    pub(crate) fn number_key_strs(&mut self) -> StrSet {
        let mut v = self.number_key_atoms();
        v.sort_unstable();
        v.dedup();
        let set = self.str_set(&v);
        self.run_born(set)
    }

    /// Rule EK-ENTRY: the String entries that spell exactly the keys the
    /// computed-key shape `s` admits (`model/key_shape.rs`): an exact name
    /// itself, glob `p*` its prefix entry, `*s` its suffix entry, `*c*` its
    /// infix entry, a free form `X + s` its exclusion entry, the numeric
    /// form the Number-key names (`number_key_atoms`). `None` when a part
    /// has no entry form (an except form, another glob): any String.
    pub(crate) fn shape_entry_atoms(&mut self, s: KeyShapeId) -> Option<Vec<Atom>> {
        let shape = self.key_shapes[s as usize].clone();
        if !shape.except.is_empty() {
            return None;
        }
        let mut out = Vec::new();
        if shape.numeric {
            out.extend(self.number_key_atoms());
        }
        for g in &shape.globs {
            let a = match g.as_slice() {
                [x] => self.atom(x),
                [p, x] if x.is_empty() && !p.is_empty() => self.prefix_atom(p),
                [x, sfx] if x.is_empty() && !sfx.is_empty() => self.suffix_atom(sfx),
                [x, c, y] if x.is_empty() && y.is_empty() && c.chars().count() == 1 => {
                    self.infix_atom(c.chars().next().expect("one char"))
                }
                _ => return None,
            };
            out.push(a);
        }
        for (e, sfx) in &shape.free {
            out.push(self.excl_atom(*e, sfx)?);
        }
        Some(out)
    }

    /// May the key node `n` hold a reflective own key
    /// (`reflective_key_strs`)?
    pub(crate) fn key_may_be_reflective(&mut self, n: NodeId) -> bool {
        self.strs_reflective(self.nodes[n as usize].strs)
    }

    /// Does the set `s` hold the any-String entry (the prefix entry of "",
    /// `reflective_key_strs`)?
    pub(crate) fn strs_reflective(&self, s: StrSet) -> bool {
        self.str_atoms(s)
            .iter()
            .any(|&a| self.atoms[a as usize] == PREFIX_MARK)
    }

    /// Is `t` the object `Object.getOwnPropertyDescriptors` made (one
    /// property per own key of its argument, enumerable or not)?
    pub(crate) fn reflective_box(&self, t: Tok) -> bool {
        t != TOP
            && matches!(self.toks[t as usize], TokKind::Obj(tm, _)
                if matches!(self.tmpls[tm as usize].kind, TmplKind::BObj { what: "descriptors", .. }))
    }

    /// Is the entry a solver spelling (a prefix or an infix), not a
    /// program constant (`str_const_atom`)?
    pub(crate) fn atom_is_mark(&self, a: Atom) -> bool {
        self.atoms[a as usize].starts_with('\u{1}')
    }

    /// Rule K7: a character no IdentifierPart that the entry surely holds
    /// (a constant or a known prefix holding one, or an infix entry).
    fn atom_sure_char(&self, a: Atom) -> Option<char> {
        if let Some(c) = self.atom_infix(a) {
            return Some(c);
        }
        let t = self
            .atom_prefix(a)
            .or_else(|| self.atom_suffix(a))
            .or_else(|| self.atom_excl(a).map(|x| x.1))
            .unwrap_or(&self.atoms[a as usize]);
        t.chars()
            .find(|&c| c.is_ascii() && !c.is_ascii_alphanumeric() && c != '_' && c != '$')
    }

    /// Rule K7: when node `n` holds only Strings, each surely holding a
    /// character no IdentifierPart, the infix entries of its strings.
    pub(crate) fn infix_strs(&mut self, n: NodeId) -> Option<StrSet> {
        let node = &self.nodes[n as usize];
        if node.prim != prim::STR || !node.pts.is_empty() || node.strs < STRS_SET0 {
            return None;
        }
        let mut cs: Vec<char> = Vec::new();
        for &a in self.str_atoms(node.strs) {
            match self.atom_span(a) {
                Some(sp) => cs.extend(self.span_sure_chars(&sp)?),
                None => cs.push(self.atom_sure_char(a)?),
            }
        }
        cs.sort_unstable();
        cs.dedup();
        let mut out: Vec<Atom> = cs.into_iter().map(|c| self.infix_atom(c)).collect();
        out.sort_unstable();
        Some(self.str_set(&out))
    }

    /// Rule K7, ECMA-262 22.1.3.28 / .29: `toLowerCase` / `toUpperCase`
    /// (`upper`) of receiver `n` map each code point of ToString(receiver)
    /// on its own, and an ASCII code point by the ASCII case map whatever
    /// follows it. So a String-only receiver (ToString is the identity) of
    /// a known set maps each entry exactly: an ASCII constant to its mapped
    /// constant, a known ASCII prefix to its mapped prefix, an infix entry
    /// (an ASCII character no letter) to itself. A set with any other entry
    /// keeps its infix entries (`infix_strs`); any other receiver gives any
    /// string.
    pub(crate) fn case_map_strs(&mut self, n: NodeId, upper: bool) -> StrSet {
        let node = &self.nodes[n as usize];
        let (p, bare, s) = (node.prim, node.pts.is_empty(), node.strs);
        if p == prim::STR && bare && s >= STRS_SET0 {
            let map = |t: &str| {
                if upper {
                    t.to_ascii_uppercase()
                } else {
                    t.to_ascii_lowercase()
                }
            };
            let mut out: Vec<Atom> = Vec::new();
            let mut exact = true;
            for a in self.str_atoms(s).to_vec() {
                if self.atom_infix(a).is_some() {
                    out.push(a);
                    continue;
                }
                // R-SUBSTR-SPAN: the ASCII case map works per character,
                // so each member maps to the same window of the mapped
                // receiver: the span over it.
                if let Some(sp) = self.atom_span(a) {
                    let t = map(&self.atoms[sp.r as usize]);
                    let r = self.atom(&t);
                    match self.substring_entry(r, sp.a, sp.b) {
                        Some(m) => {
                            out.push(m);
                            continue;
                        }
                        None => {
                            exact = false;
                            break;
                        }
                    }
                }
                // Rule PREFIX-AND-FREE: `p X s` maps to `map(p) X' map(s)`,
                // X' free of X's excluded non-letters (below).
                if let Some((q, e, t)) = self.atom_pfx_excl(a) {
                    if q.is_ascii() && t.is_ascii() {
                        let (q, t) = (map(q), map(t));
                        out.push(self.pfx_excl_atom(&q, e & !ascii_mask(ASCII_LETTERS), &t));
                        continue;
                    }
                    exact = false;
                    break;
                }
                // ECMA-262 22.1.3.28 / .30: no code point maps to an ASCII
                // character other than a letter, and none of those maps to
                // something else: X·s keeps X's excluded non-letters.
                if let Some((e, t)) = self.atom_excl(a) {
                    let m = if t.is_ascii() {
                        let t = map(t);
                        self.excl_atom(e & !ascii_mask(ASCII_LETTERS), &t)
                    } else {
                        None
                    };
                    match m {
                        Some(m) => {
                            out.push(m);
                            continue;
                        }
                        None => {
                            exact = false;
                            break;
                        }
                    }
                }
                let m = match self.atom_prefix(a) {
                    Some(q) if q.is_ascii() => Some(self.prefix_atom(&map(q))),
                    Some(_) => None,
                    None if self.atom_is_mark(a) => None,
                    None => match self.atoms[a as usize].clone() {
                        t if t.is_ascii() => self.str_const_atom(&map(&t)),
                        _ => None,
                    },
                };
                match m {
                    Some(m) => out.push(m),
                    None => {
                        exact = false;
                        break;
                    }
                }
            }
            if exact {
                out.sort_unstable();
                out.dedup();
                return self.str_set(&out);
            }
        }
        self.infix_strs(n).unwrap_or(STRS_TOP)
    }

    /// May the set hold a string that is no constant of it (⊤, or a known
    /// prefix)? Every reader of constants asks this, not `== STRS_TOP`.
    /// Rule CONSOLE-PCT: may `n` hold a String that contains `%`, the one
    /// character js_util_format parses a specifier at? TOP admits every String.
    /// Check a constant by its
    /// text, an exclusion entry (also of a prefix-and-free one) unless `%`
    /// is excluded and its known texts hold none, every other entry (a
    /// prefix, infix or suffix: its unknown part is any text) may.
    /// Rule R2: a String node `n` holds may hold `%o` (`may_hold_percent`
    /// with a known String checked for `%o` itself).
    pub(crate) fn may_hold_pct_o(&self, n: NodeId) -> bool {
        let node = &self.nodes[n as usize];
        if !self.may_hold_percent(n) {
            return false;
        }
        if node.prim & prim::STR == 0 || node.strs < STRS_SET0 {
            return true;
        }
        self.str_atoms(node.strs).iter().any(|&a| {
            if let Some(sp) = self.atom_span(a) {
                return self.span_holds(&sp, "%o");
            }
            if self.atom_is_mark(a) {
                return true;
            }
            self.atoms[a as usize].contains("%o")
        })
    }

    pub(crate) fn may_hold_percent(&self, n: NodeId) -> bool {
        let node = &self.nodes[n as usize];
        if node.pts.to_sorted().into_iter().any(|t| t == TOP) {
            return true;
        }
        if node.prim & prim::STR == 0 {
            return false;
        }
        if node.strs < STRS_SET0 {
            return true;
        }
        let pct = 1u128 << b'%';
        self.str_atoms(node.strs).iter().any(|&a| {
            if !self.atom_is_mark(a) {
                return self.atoms[a as usize].contains('%');
            }
            if let Some(sp) = self.atom_span(a) {
                return self.span_holds(&sp, "%");
            }
            if let Some((p, e, s)) = self.atom_pfx_excl(a) {
                return p.contains('%') || e & pct == 0 || s.contains('%');
            }
            match self.atom_excl(a) {
                Some((e, s)) => e & pct == 0 || s.contains('%'),
                None => true,
            }
        })
    }

    /// `PERRY_WPF_IMPLSRC=1` (rule CONSOLE-PCT): one stderr line naming
    /// what in first argument `n` may hold a `%`.
    pub(crate) fn console_pct_why(&self, n: NodeId) {
        let node = &self.nodes[n as usize];
        let toks: Vec<String> = node
            .pts
            .to_sorted()
            .into_iter()
            .filter(|&t| t == TOP)
            .map(|t| {
                if t == TOP {
                    "TOP".to_string()
                } else {
                    self.tok_name(t)
                }
            })
            .collect();
        let strs: Vec<String> = if node.strs < STRS_SET0 {
            vec![format!("set#{}", node.strs)]
        } else {
            self.str_atoms(node.strs)
                .iter()
                .map(|&a| {
                    if let Some(sp) = self.atom_span(a) {
                        self.span_dec(&sp)
                    } else if !self.atom_is_mark(a) {
                        format!("{:?}", self.atoms[a as usize].as_str())
                    } else {
                        let raw = &self.atoms[a as usize];
                        format!("mark{:?}", &raw[..raw.len().min(160)])
                    }
                })
                .collect()
        };
        eprintln!(
            "perry: wpfacts console-pct: node={n} fn={:?} label={:?} prim={:#x} toks={toks:?} strs={strs:?}",
            self.node_fn
                .get(n as usize)
                .and_then(|&f| self.funcs.get(f as usize))
                .map(|fi| fi.name.as_str()),
            self.labels[n as usize],
            node.prim
        );
    }

    pub(crate) fn strs_any(&self, s: StrSet) -> bool {
        strs_unrestricted(s)
            || self
                .str_atoms(s)
                .iter()
                .any(|&a| self.atom_is_mark(a) && self.atom_span(a).is_none())
    }

    /// The key shape of one entry: its exact name, or the glob `p*` of a
    /// known prefix; 0 (any key) when it may spell a Number key.
    pub(crate) fn atom_key_shape(&mut self, a: Atom) -> KeyShapeId {
        if self.atom_infix(a).is_some() {
            // Rule K7: as a store key an infix entry is any key.
            return 0;
        }
        // A PREFIX-AND-FREE entry is read by its prefix (below).
        if let Some((_, s)) = self
            .atom_excl(a)
            .filter(|_| self.atom_pfx_excl(a).is_none())
        {
            if s.is_empty() {
                return 0;
            }
            let glob = vec![String::new(), s.to_string()];
            return self.key_shape(Some(KeyShape {
                globs: vec![glob],
                free: Vec::new(),
                except: Vec::new(),
                numeric: false,
            }));
        }
        let glob = match (self.atom_prefix(a), self.atom_suffix(a)) {
            (Some(p), _) => vec![p.to_string(), String::new()],
            (_, Some(s)) => vec![String::new(), s.to_string()],
            _ => vec![self.atoms[a as usize].clone()],
        };
        self.key_shape(Some(KeyShape {
            globs: vec![glob],
            free: Vec::new(),
            except: Vec::new(),
            numeric: false,
        }))
    }

    /// Rule M3 for a computed key node: when it holds Strings, each a
    /// constant, of a known prefix or suffix or an infix entry, the shape of
    /// each entry (ECMA-262 7.1.19: a String key is itself, so a set of
    /// constants names exactly those keys); else `None` (the site's own
    /// read). Rule K8 (ECMA-262
    /// 7.1.19, 7.1.17): beside the Strings it may hold `undefined`, `null`
    /// and booleans, whose keys are the named "undefined", "null", "true"
    /// and "false" the `IdxKey` rule reads for them.
    ///
    /// Rule MIXED-KEY (ECMA-262 7.1.19 ToPropertyKey runs per value): a
    /// Number or BigInt beside the Strings is ToString of one, a numeric
    /// name, which the String entries never spell; the readers read that
    /// part apart (`index_has_numeric_key`: the element and numeric-key
    /// reads), as `Cons::StoreIndexed` writes it apart. So the String part
    /// of a key that may also be a Number keeps its entries: `seen[k]` with
    /// `k` a tuple element of Numbers and String constants reads those
    /// names and the elements, never every member of the chain. A reader
    /// that has no numeric part of its own (`define_shaped_key`) checks
    /// the Number bits itself.
    pub(crate) fn key_entry_shapes(&mut self, n: NodeId) -> Option<EntryKeysRef> {
        let node = &self.nodes[n as usize];
        let mut named = prim::STR | prim::BOOL | prim::NULL | prim::UNDEF;
        if !self.mixed_key_sabotage {
            named |= prim::NUM | prim::BIGINT;
        }
        // Rule R-KEY-OBJECT: an object key its side node answers for
        // (`key_objects`) is no part of this node's key.
        let objs = !node.pts.is_empty()
            && node
                .pts
                .to_sorted()
                .iter()
                .any(|&t| !self.objkey_done.contains(&(n, t)));
        if node.prim & prim::STR == 0 || node.prim & !named != 0 || objs || node.strs < STRS_SET0 {
            return None;
        }
        let strs = node.strs;
        Some(self.strs_keys(strs)).filter(|k| !k.any)
    }

    /// The keys the entries of string set `strs` name (`EntryKeys`), built
    /// once per set.
    pub(crate) fn strs_keys(&mut self, strs: StrSet) -> EntryKeysRef {
        let id = strs & !STRS_RUN;
        if let Some(keys) = self.strs_keys.get(&id) {
            return keys.clone();
        }
        let mut out = EntryKeys::default();
        let mut shapes = Vec::new();
        // R-SUBSTR-SPAN: a key names each member itself (listed).
        for a in self.flat_atoms(id) {
            // Rule NUM-CONST-KEY: a program constant names itself (7.1.19),
            // also one that spells a Number key ("1", "1e1"), for which
            // `key_shape` keeps no shape (`may_be_numeric`): only a solver
            // spelling (`atom_is_mark`) is read by its shape, and one with
            // no shape is any key.
            if !self.atom_is_mark(a) {
                out.keys.push(Key::Named(a));
                continue;
            }
            match self.entry_key_shape(a) {
                0 => out.any = true,
                s => shapes.push(s),
            }
        }
        self.charge_step(shapes.len() as u64);
        if self.key_union_sabotage == 1 {
            out.keys.extend(shapes.drain(..).map(Key::Any));
        } else if self.key_union_sabotage == 2 && shapes.len() > 1 {
            shapes.pop();
        }
        out.keys.extend(self.union_shapes(shapes).map(Key::Any));
        let out = EntryKeysRef::new(out);
        self.strs_keys.insert(id, out.clone());
        out
    }

    /// Rule STORE-ENTRY (with M3, K7, EXCL-KEY, M4; ECMA-262 7.1.19: a
    /// String key is itself): the names one String entry of a computed
    /// key may spell, the same for a read (`key_entry_shapes`) and a store
    /// (`Cons::StoreIndexed`); 0: any name.
    pub(crate) fn entry_key_shape(&mut self, a: Atom) -> KeyShapeId {
        // Rule K7: an infix entry names the keys of glob `*c*`.
        if let Some(c) = self.atom_infix(a) {
            return self.infix_shape(c);
        }
        // Rule EMPTY-PFX (EXCL-KEY): a PREFIX-AND-FREE entry `p X s` with
        // `p` empty (rule CONST-AND-PARTS on `"" + x`, a template
        // substitution, `String(x)`) is the exclusion entry `X s`: it names
        // the keys rule EXCL-KEY names, not glob `*` (any key).
        // `PERRY_FACTS_EMPTY_PFX=0` (sabotage): glob `*`.
        if let Some(("", e, s)) = self.atom_pfx_excl(a).filter(|_| empty_pfx_exact())
            && (e != 0 || !s.is_empty())
        {
            let s = s.to_string();
            return self.free_shape(e, &s);
        }
        // A known prefix names its glob `p*`, and the elements and numeric
        // keys only when `p` may begin ToString of a Number
        // (`glob_may_be_numeric`): never any key.
        if let Some(p) = self.atom_prefix(a) {
            let glob = vec![p.to_string(), String::new()];
            return self.glob_shape(glob);
        }
        // Rule EXCL-KEY: an exclusion entry `X + s`, X free of E, names
        // exactly the keys that end with `s` after a part free of E's
        // characters (and the numeric keys only when such a string may be
        // a Number key). No character excluded and no suffix: any String.
        if let Some((e, s)) = self
            .atom_excl(a)
            .filter(|&(e, s)| self.atom_pfx_excl(a).is_none() && (e != 0 || !s.is_empty()))
        {
            let s = s.to_string();
            return self.free_shape(e, &s);
        }
        // Rule M4: a known suffix names the keys of its glob `*s`.
        if let Some(s) = self.atom_suffix(a) {
            let glob = vec![String::new(), s.to_string()];
            return self.glob_shape(glob);
        }
        self.atom_key_shape(a)
    }

    /// Rule PLUS-NAMED, ECMA-262 13.15.3 step 1.c and 7.1.17 ToString: the
    /// texts of `n`'s values as parts of a String concatenation, each with
    /// whether it is a String: String constants (no solver entry) are
    /// themselves, `undefined`, `null`, `true` and `false` their names. A
    /// Symbol throws (7.1.17 step 2), so it adds no text. `None` when a
    /// value's text is not one constant: a Number, a BigInt, an object
    /// (ToPrimitive), a String of unknown or entry text; with `bounded`
    /// also a set a rule made (`STRS_RUN`) of several constants of which
    /// one is neither a program literal's text (`str_literals`) nor one of
    /// the four names (rule M5b's bound, widened by a finite set: the
    /// texts `"" + x` of a template part gives).
    fn named_texts(&self, n: NodeId, bounded: bool) -> Option<Vec<(&str, bool)>> {
        let x = &self.nodes[n as usize];
        let texts = prim::STR | prim::UNDEF | prim::NULL | prim::BOOL | prim::SYMBOL;
        if !x.pts.is_empty() || x.prim & !texts != 0 {
            return None;
        }
        let mut out = Vec::new();
        if x.prim & prim::STR != 0 {
            if x.strs < STRS_SET0 {
                return None;
            }
            // An entry has no text, whatever stands beside it.
            let class = self.strs_class(x.strs);
            if class & SET_ENTRY != 0 {
                return None;
            }
            let atoms = self.str_atoms(x.strs);
            // R-SUBSTR-SPAN: a member is listed once.
            let spans: Vec<_> = if class & SET_SPAN != 0 {
                atoms.iter().filter_map(|&a| self.atom_span(a)).collect()
            } else {
                Vec::new()
            };
            if bounded && self.run_texts(x.strs) {
                return None;
            }
            if spans.is_empty() {
                for &a in atoms {
                    if self.atom_is_mark(a) {
                        return None;
                    }
                    out.push((self.atoms[a as usize].as_str(), true));
                }
            } else {
                let mut members = std::collections::BTreeSet::new();
                for &a in atoms {
                    if let Some(sp) = self.atom_span(a) {
                        for (f, t) in sp.windows() {
                            members.insert(self.span_text(&sp, f, t));
                        }
                        continue;
                    }
                    if self.atom_is_mark(a) {
                        return None;
                    }
                    members.insert(self.atoms[a as usize].as_str());
                }
                out.extend(members.into_iter().map(|t| (t, true)));
            }
        }
        for (bit, text) in [prim::UNDEF, prim::NULL, prim::TRUE, prim::FALSE]
            .into_iter()
            .zip(NAMED_TEXTS)
        {
            if x.prim & bit != 0 {
                out.push((text, false));
            }
        }
        Some(out)
    }

    /// Rule M5b's bound: a rule made `set` (`STRS_RUN`), and it holds
    /// several constants of which one is neither a program literal's text
    /// nor one of the four names. A sum that takes its own results as an
    /// operand meets such a set after two rounds at most (its first text
    /// and the longer one), so it composes none of them again.
    fn run_texts(&self, set: StrSet) -> bool {
        if set < STRS_SET0 || set & STRS_RUN == 0 {
            return false;
        }
        let literal = |t: &str| {
            self.atom_index
                .get(t)
                .is_some_and(|a| self.str_literals.contains_key(a))
                || NAMED_TEXTS.contains(&t)
        };
        let (mut texts, mut literals) = (0usize, true);
        for &a in self.str_atoms(set) {
            if let Some(sp) = self.atom_span(a) {
                // R-SUBSTR-SPAN: two members or more, each tested as an
                // atom of its own.
                texts += 2;
                literals = literals
                    && sp
                        .windows()
                        .all(|(f, t)| literal(self.span_text(&sp, f, t)));
            } else if !self.atom_is_mark(a) {
                texts += 1;
                literals = literals
                    && (self.str_literals.contains_key(&a)
                        || NAMED_TEXTS.contains(&self.atoms[a as usize].as_str()));
            }
            if texts > 1 && !literals {
                return true;
            }
        }
        false
    }

    /// The String constants of `texts` as one set (`None`: one is a
    /// solver spelling, `str_const_atom`).
    fn text_set(&mut self, texts: impl IntoIterator<Item = String>) -> Option<StrSet> {
        let mut out = Vec::new();
        for t in texts {
            out.push(self.str_const_atom(&t)?);
        }
        out.sort_unstable();
        out.dedup();
        Some(if out.is_empty() {
            STRS_NONE
        } else {
            self.str_set(&out)
        })
    }

    /// Rule PLUS-NAMED, ECMA-262 13.15.3 step 1.c (a String operand makes
    /// `+` the concatenation of both ToStrings, 7.1.17): with every value
    /// of both operands a constant text (String constants, `undefined`,
    /// `null` and the booleans, `named_texts`), each pair of texts of
    /// which one is a String gives their concatenation (a pair of no
    /// String adds Numbers, 13.15.3 step 2). Exact: rule M5 for sets.
    /// R-CONCAT: a direct child sum's constant texts may compose again.
    /// Such edges descend one expression tree. Every other operand keeps
    /// M5b's bound, including any path back through a binding or field.
    /// Each step checks the product independently, before deduplication.
    fn plus_named(&mut self, l: NodeId, r: NodeId, nested: [bool; 2]) -> Option<StrSet> {
        let lt = self.named_texts(l, !nested[0])?;
        let rt = self.named_texts(r, !nested[1])?;
        if lt.len().saturating_mul(rt.len()) > PLUS_PREFIXES_K {
            return None;
        }
        let mut texts = Vec::new();
        for (a, sa) in &lt {
            for (b, sb) in &rt {
                if *sa || *sb {
                    texts.push(format!("{a}{b}"));
                }
            }
        }
        self.text_set(texts)
    }

    /// Rule R-KEY-CONCAT, ECMA-262 13.15.3 step 1.c (a String operand makes
    /// `+` the concatenation of both ToStrings), 7.1.17 (ToString of a
    /// String is itself) and 7.1.19 (ToPropertyKey of a String is itself):
    /// for a sum whose value is a computed member key (`key`, marked at
    /// generation: `Gen::key_expr`), `c + x` and `x + c` with `c` one String
    /// program literal and every value of `x` a String constant (literal
    /// or rule-made; no entry, no other type) is exactly `{c + t | t in x}`.
    /// No M5b bound: a key's value meets ToPropertyKey only, so it never
    /// feeds a sum again except through key enumeration, where R-CONCAT's
    /// product limit (`PLUS_PREFIXES_K`, checked here too) ends the solve.
    /// Any other sum, or operand, takes `plus_strs` (today's path).
    pub(crate) fn plus_strs_at(
        &mut self,
        l: NodeId,
        r: NodeId,
        nested: [bool; 2],
        key: bool,
    ) -> (StrSet, bool) {
        if key && let Some(s) = self.plus_key_concat(l, r) {
            if self.key_concat_sabotage && s != STRS_NONE {
                let wrong = self.atom("wrong-key");
                return (self.str_set(&[wrong]), false);
            }
            return (s, false);
        }
        self.plus_strs(l, r, nested)
    }

    /// `plus_strs_at`'s exact set, `None` when the sum is not `c + x` /
    /// `x + c` of that form.
    fn plus_key_concat(&mut self, l: NodeId, r: NodeId) -> Option<StrSet> {
        let string_only = |m: &Self, n: NodeId| {
            let x = &m.nodes[n as usize];
            x.prim == prim::STR && x.pts.is_empty() && x.strs >= STRS_SET0
        };
        let literal = |m: &Self, n: NodeId| -> Option<Atom> {
            if !string_only(m, n) {
                return None;
            }
            match *m.str_atoms(m.nodes[n as usize].strs) {
                [a] if !m.atom_is_mark(a)
                    && m.atom_span(a).is_none()
                    && m.str_literals.contains_key(&a) =>
                {
                    Some(a)
                }
                _ => None,
            }
        };
        let (c, x, c_left) = match (literal(self, l), literal(self, r)) {
            (Some(c), _) => (c, r, true),
            (None, Some(c)) => (c, l, false),
            (None, None) => return None,
        };
        if !string_only(self, x) {
            return None;
        }
        // Every value of `x` a String constant: its texts, no M5b bound.
        let xt = self.named_texts(x, false)?;
        if xt.len() > PLUS_PREFIXES_K {
            return None;
        }
        let c = self.atoms[c as usize].clone();
        let texts: Vec<String> = xt
            .iter()
            .map(|(t, _)| {
                if c_left {
                    format!("{c}{t}")
                } else {
                    format!("{t}{c}")
                }
            })
            .collect();
        self.text_set(texts)
    }

    /// Rule M3, ECMA-262 13.15.3: the strings `l + r` may be. A String left
    /// operand `c` (a constant) gives strings that start with `c` followed
    /// by ToString of `r`: `c + d` for each constant or known prefix `d` of
    /// a String-only `r`, else `c`; a left prefix stays the prefix. A left
    /// operand that may be no String (a Number, an object's ToPrimitive)
    /// while the result may be a String gives any string. Prefixes are
    /// only made from constants, never extended, so loops end.
    ///
    /// `.1`: the result used a text that holds only while no unknown code
    /// exists (rule M8's builtin-function form, `excl_parts`).
    pub(crate) fn plus_strs(&mut self, l: NodeId, r: NodeId, nested: [bool; 2]) -> (StrSet, bool) {
        if let Some(s) = self
            .plus_const(l, r)
            .or_else(|| self.plus_named(l, r, nested))
        {
            if self.concat_sabotage && nested.contains(&true) && s != STRS_NONE {
                let wrong = self.atom("wrong-concat");
                return (self.str_set(&[wrong]), false);
            }
            return (s, false);
        }
        if let Some(s) = self
            .plus_const_num(l, r)
            .or_else(|| self.plus_const_num_rev(l, r))
        {
            return (s, false);
        }
        let m3 = self.plus_strs_m3(l, r, nested);
        if m3.0 != STRS_TOP {
            return m3;
        }
        if let Some(s) = self.excl_plus(l, r) {
            return s;
        }
        if let Some(s) = self.suffix_strs(r) {
            return (s, false);
        }
        // Rule K7, 13.15.3: when one operand is String-only, the result is
        // the concatenation of both ToStrings, so it holds every character
        // that operand surely holds.
        match self.infix_strs(l).or_else(|| self.infix_strs(r)) {
            Some(s) => (s, false),
            None => (STRS_TOP, false),
        }
    }

    /// The values of `n` as concatenation parts (ECMA-262 13.15.3 step 4:
    /// each operand's ToString, 7.1.17): each constant (`Ok`) or exclusion
    /// entry (`Err((E, s))`; a suffix entry is one with nothing excluded);
    /// `None` when one value's text may be any string. `undefined`, `null`
    /// and the booleans are their constant texts; a Symbol throws (no
    /// text). A builtin function is ToPrimitive (7.1.1: no @@toPrimitive,
    /// `Object.prototype.valueOf` gives the object, then
    /// `Function.prototype.toString`, 20.2.3.5): a NativeFunction text,
    /// which perry's runtime always spells ending in `[native code] }`,
    /// while no unknown code exists and the program writes none of those
    /// keys on it or the prototypes; `.1` says such a form was used (it
    /// is any string once the realm is held, `realm_str_dsts`). A Number
    /// or a BigInt is an exclusion entry of the characters its text never
    /// holds (rule NUM-TEXT). `Object.prototype` (the token is every
    /// builtin prototype) and every other object may be any string.
    /// Is ToPrimitive of `t` (ECMA-262 7.1.1; hint string, or hint number
    /// when `number`) a NativeFunction text (`Function.prototype.toString`,
    /// 20.2.3.5): `t` a callable builtin, no unknown code, and the program
    /// writes no `@@toPrimitive`, `valueOf` or `toString` on it or on
    /// `Function.prototype`; for hint number no `@@toPrimitive` or
    /// `valueOf` on `Object.prototype` either (the `valueOf` that hint
    /// tries first is inherited from there and returns the function).
    pub(crate) fn native_fn_text(&mut self, t: Tok, number: bool) -> bool {
        if self.unseen_builtin_writer() || t == TOP {
            return false;
        }
        let callable = match self.toks[t as usize] {
            TokKind::BuiltinFn(_) => true,
            TokKind::Builtin(_) => crate::builtins::surely_callable(self, t),
            _ => false,
        };
        if !callable {
            return false;
        }
        let fp = crate::builtins::native_proto(self, "Function");
        let keys = [crate::model::WK_TO_PRIMITIVE, "valueOf", "toString"].map(|k| self.atom(k));
        for &a in &keys {
            let f = self.field(t, a);
            let x = &self.nodes[f as usize];
            if crate::builtins::native_written(self, fp, a) || x.prim != 0 || !x.pts.is_empty() {
                return false;
            }
        }
        if number {
            let op = crate::builtins::native_proto(self, "Object");
            if keys[..2]
                .iter()
                .any(|&a| crate::builtins::native_written(self, op, a))
            {
                return false;
            }
        }
        true
    }

    /// Rule INT-OR-NAN, ECMA-262 7.1.4 ToNumber (7.1.3 ToNumeric when
    /// `numeric`: a BigInt stays a BigInt, no Number): every Number `x`
    /// gives is NaN, an infinity, `-0` or an integer within 2^53. A Number
    /// by its interval or `Node::frac`; `undefined` is NaN, `null` and the
    /// booleans 0 or 1, a String by its code interval (`""` or one digit,
    /// `range::chars_to_number`), a Symbol throws; a builtin function is
    /// the NaN of its NativeFunction text (`native_fn_text`: the text
    /// begins with `function`, 7.1.4.1.1 StringToNumber). Anything else:
    /// false.
    pub(crate) fn no_frac_number(&mut self, x: NodeId, numeric: bool) -> bool {
        let (p, toks, rg, frac, cr) = {
            let nd = &self.nodes[x as usize];
            (
                nd.prim,
                nd.pts.to_sorted(),
                nd.range(),
                nd.frac(),
                nd.crange.iv(),
            )
        };
        if p & prim::NUM != 0
            && frac
            && !rg.within(crate::model::Iv::int(-(1i64 << 53), 1i64 << 53))
        {
            return false;
        }
        if p & prim::STR != 0 && crate::model::range::chars_to_number(cr).is_top() {
            return false;
        }
        if p & prim::BIGINT != 0 && !numeric {
            return false;
        }
        if p & !prim::ALL != 0 {
            return false;
        }
        toks.into_iter().all(|t| self.native_fn_text(t, true))
    }

    /// Rule OBJECT-TO-STRING, ECMA-262 7.1.17 ToString -> 7.1.1
    /// ToPrimitive -> 7.1.1.1 OrdinaryToPrimitive -> 20.1.3.6
    /// Object.prototype.toString: an object of a program class, literal,
    /// `new f()` or `Object.create(p)` whose chain is program prototypes
    /// ending at %Object.prototype% gives "[object Object]" while no
    /// object of the chain holds `@@toPrimitive`, `toString`, `valueOf` or
    /// `@@toStringTag` other than the intrinsic's (the probes,
    /// `Cons::ObjTagProbe`, watch that monotonically) and none escaped (unknown
    /// code could write them; `mark_escaped` widens) or is hard or
    /// relinked. %Object.prototype% is add- and replace-locked
    /// (perry-abi lock.rs): no `toString` replaced, no `@@toPrimitive` or
    /// `@@toStringTag` added; the program writes none of the four there
    /// either. The chain, or `None` (any string: arrays join, functions
    /// show their source, builtin and host objects, ⊤).
    pub(crate) fn object_tag_chain(&mut self, t: Tok) -> Option<Vec<Tok>> {
        self.object_tag_chain_of(t, false)
    }

    /// `object_tag_chain` for ToString (`key` false: hint default or
    /// string, all four members) or for ToPropertyKey (`key` true, rule
    /// R-KEY-OBJECT: hint string, so `valueOf` is never read).
    pub(crate) fn object_tag_chain_of(&mut self, t: Tok, key: bool) -> Option<Vec<Tok>> {
        if t == TOP {
            return None;
        }
        let ordinary = match self.toks[t as usize] {
            TokKind::Obj(tm, _) => matches!(
                self.tmpls[tm as usize].kind,
                TmplKind::Class { .. }
                    | TmplKind::Lit { .. }
                    | TmplKind::FnInst { .. }
                    | TmplKind::ObjCreate { .. }
            ),
            _ => false,
        };
        if !ordinary {
            return None;
        }
        let op = *self.tok_index.get(&TokKind::ObjectProto)?;
        let mut chain = vec![t];
        let mut i = 0;
        while i < chain.len() {
            let h = chain[i];
            i += 1;
            if self.is_escaped(h)
                || self.hard.contains_key(&h)
                || self.super_relink.contains(&h)
                || match key {
                    true => self.objkey_open.contains(&h),
                    false => self.objtag_open.contains(&h),
                }
            {
                return None;
            }
            let pn = *self.proto_node.get(&h)?;
            let pr = &self.nodes[pn as usize];
            if pr.prim != 0 || pr.pts.is_empty() {
                return None;
            }
            for p in pr.pts.to_sorted() {
                if p == op || self.collapsed_end(h, p) {
                    continue;
                }
                if !matches!(self.toks[p as usize], TokKind::Proto(_)) {
                    return None;
                }
                if !chain.contains(&p) {
                    chain.push(p);
                }
            }
        }
        for k in OBJECT_TAG_KEYS {
            if key && k == "valueOf" {
                continue;
            }
            let a = self.atom(k);
            if crate::builtins::native_written(self, op, a) {
                return None;
            }
        }
        Some(chain)
    }

    /// The four [[Get]]s OrdinaryToPrimitive and Object.prototype.toString
    /// make on `t` (`Cons::ObjTagProbe`), once per object.
    fn objtag_probe(&mut self, t: Tok) {
        self.objtag_probe_of(t, false)
    }

    /// The probes of `t` for ToString, or (`for_key`, rule R-KEY-OBJECT)
    /// the three [[Get]]s ToPropertyKey makes (`OBJKEY_PROBE` in the
    /// probe's position).
    pub(super) fn objtag_probe_of(&mut self, t: Tok, for_key: bool) {
        let fresh = match for_key {
            true => self.objkey_probed.insert(t),
            false => self.objtag_probed.insert(t),
        };
        if !fresh {
            return;
        }
        let func = matches!(self.toks[t as usize], TokKind::Func(..));
        let recv = self.node_l("objtag-recv");
        for (i, k) in OBJECT_TAG_KEYS.into_iter().enumerate() {
            // A function's text reads no @@toStringTag (R-DEFKEY-CONV).
            if for_key && (k == "valueOf" || func && k == crate::model::WK_TO_STRING_TAG) {
                continue;
            }
            let i = match for_key {
                true => i | crate::model::OBJKEY_PROBE as usize,
                false => i,
            };
            let key = Key::Named(self.atom(k));
            let dst = self.node_l("objtag-read");
            if for_key && func && k == "toString" {
                let own = self.node_l("objkey-own-tostring");
                let key = crate::model::OBJKEY_PROBE | crate::model::OWN_TO_STRING_PROBE;
                self.cons(own, Cons::ObjTagProbe { t, key });
                let a = self.atom(k);
                for f in [self.field_r(t, a), self.field_any(t)] {
                    self.edge(f, own);
                }
            }
            self.cons(dst, Cons::ObjTagProbe { t, key: i as u8 });
            self.cons(
                recv,
                Cons::Load {
                    key,
                    dst,
                    region: self.read_region(),
                },
            );
        }
        self.add_tok(recv, t);
    }
}

#[path = "strs_keys.rs"]
mod keys;

/// 22.1.3.19 String.prototype.replace of a String search value: the first
/// occurrence of `q` in `s` replaced by GetSubstitution (22.1.3.19.1) of
/// the template `r` with no captures (`$$`, `$&`, `` $` ``, `$'`; any other
/// `$` stays as written).
fn replace_first(s: &str, q: &str, r: &str) -> String {
    {
        match s.find(q) {
            None => s.to_string(),
            Some(p) => {
                let (head, rest) = (&s[..p], &s[p + q.len()..]);
                let mut o = String::from(head);
                let b = r.as_bytes();
                let mut i = 0;
                while i < b.len() {
                    if b[i] == b'$' && i + 1 < b.len() {
                        let sub = match b[i + 1] {
                            b'$' => Some("$"),
                            b'&' => Some(q),
                            b'`' => Some(head),
                            b'\'' => Some(rest),
                            _ => None,
                        };
                        if let Some(t) = sub {
                            o.push_str(t);
                            i += 2;
                            continue;
                        }
                    }
                    o.push(b[i] as char);
                    i += 1;
                }
                o.push_str(rest);
                o
            }
        }
    }
}

impl Model {
    /// The constants of a String-only node, the primitives `but` aside
    /// (values the operation throws on): `None` while it holds no value,
    /// `Some(None)` when it may hold anything else (an object, another
    /// kind, a prefix / infix / suffix / exclusion entry, a constant that is
    /// not ASCII: code units are bytes only for ASCII).
    fn ascii_consts_but(&self, n: NodeId, but: u16) -> Option<Option<Vec<String>>> {
        let x = &self.nodes[n as usize];
        if x.prim == 0 && x.pts.is_empty() {
            return None;
        }
        if x.prim & !but != prim::STR || !x.pts.is_empty() || x.strs < STRS_SET0 {
            return Some(None);
        }
        Some(self.ascii_str_members(n))
    }

    /// A Number-, String- or undefined operand of a String method
    /// (`NO_NODE`: absent, which is `undefined`): the interval of its
    /// ToIntegerOrInfinity (7.1.5) and whether it may be `undefined`.
    /// A String constant counts by ToNumber (7.1.4.1.1 StringToNumber,
    /// `str_to_integer`), an infinity as ±2^53, which every caller clamps
    /// to `[0, len]` exactly as the infinity. `None` while it holds no
    /// value (or a Number whose interval has not arrived), `Some(None)`
    /// when it may hold another kind, any String, or a Number the
    /// interval does not bound (⊤: NaN, an infinity, a fraction;
    /// `model::range`).
    fn int_operand(&self, n: NodeId) -> Option<Option<(crate::model::Iv, bool)>> {
        use crate::model::Iv;
        if n == NO_NODE {
            return Some(Some((Iv::EMPTY, true)));
        }
        let x = &self.nodes[n as usize];
        if x.prim == 0 && x.pts.is_empty() {
            return None;
        }
        if !x.pts.is_empty() || x.prim & !(prim::NUM | prim::UNDEF | prim::STR) != 0 {
            return Some(None);
        }
        let num = x.prim & prim::NUM != 0;
        let mut iv = if num { x.range() } else { Iv::EMPTY };
        if num && iv.is_top() {
            return Some(None);
        }
        if x.prim & prim::STR != 0 {
            if x.strs < STRS_SET0 {
                return Some(None);
            }
            for &a in self.str_atoms(x.strs) {
                if let Some(sp) = self.atom_span(a) {
                    // R-SUBSTR-SPAN: each member.
                    for (f, t) in sp.windows() {
                        let k = str_to_integer(self.span_text(&sp, f, t));
                        iv = iv.join(Iv {
                            lo: k,
                            hi: k,
                            nz: false,
                        });
                    }
                    continue;
                }
                if self.atom_is_mark(a) {
                    return Some(None);
                }
                let k = str_to_integer(&self.atoms[a as usize]);
                iv = iv.join(Iv {
                    lo: k,
                    hi: k,
                    nz: false,
                });
            }
        }
        let undef = x.prim & prim::UNDEF != 0;
        if iv.is_empty() && !undef {
            return None;
        }
        Some(Some((iv, undef)))
    }

    /// Rule KEY2a, ECMA-262 22.1.3.9 `String.prototype.indexOf(searchString)`
    /// / 22.1.3.12 `lastIndexOf(searchString)` with no position (0 / +∞):
    /// StringIndexOf (the last match) of each search constant in each
    /// receiver constant, -1 for none; the result is their interval (a
    /// finite superset of the set: `model::range` keeps no Number sets).
    /// Step 1 RequireObjectCoercible: an `undefined` or `null` receiver
    /// throws and gives no result. Any Number when an operand is not
    /// constants only.
    pub(crate) fn str_index(&mut self, dst: NodeId, recv: NodeId, search: NodeId, last: bool) {
        use crate::model::Iv;
        let nullish = prim::UNDEF | prim::NULL;
        let (Some(r), Some(s)) = (
            self.ascii_consts_but(recv, nullish),
            self.ascii_consts_but(search, 0),
        ) else {
            return;
        };
        let iv = match (r, s) {
            (Some(r), Some(s)) => {
                let mut iv = Iv::EMPTY;
                for a in &r {
                    for b in &s {
                        let k = if last {
                            a.rfind(b.as_str())
                        } else {
                            a.find(b.as_str())
                        };
                        let k = k.map_or(-1, |k| k as i64);
                        iv = iv.join(Iv::int(k, k));
                    }
                }
                iv
            }
            _ => Iv::TOP,
        };
        let rg = crate::model::Rg {
            num: iv,
            chr: crate::model::range::CHAR_ANY,
            frac: iv.is_top(),
        };
        let saved = self.cur_range.replace(rg);
        self.add_s(dst, &[], prim::NUM, STRS_NONE);
        self.cur_range = saved;
    }

    /// Rule KEY2b, ECMA-262 22.1.3.25 `String.prototype.substring(start,
    /// end)`: ToIntegerOrInfinity of each operand (`undefined` start is 0,
    /// `undefined` end is the length), clamped to `[0, len]`, the smaller
    /// one first; the result for every receiver constant and every pair of
    /// clamped operands, as one entry per receiver constant and operand
    /// piece (rule R-SUBSTR-SPAN, `strs_span`: the one substring, or the
    /// span standing for every pair's substring).
    /// RequireObjectCoercible: a nullish receiver gives no result. Any
    /// String when an operand is not constants / a bounded integer.
    pub(crate) fn str_substring(&mut self, dst: NodeId, recv: NodeId, start: NodeId, end: NodeId) {
        let nullish = prim::UNDEF | prim::NULL;
        let Some(r) = self.ascii_consts_but(recv, nullish) else {
            return;
        };
        let (Some(a), Some(b)) = (self.int_operand(start), self.int_operand(end)) else {
            return;
        };
        // Each operand as its pieces: the `undefined` default (0 for the
        // start, the length for the end) and the clamped interval.
        let pieces = |(iv, undef): (crate::model::Iv, bool), dflt: u32, len: u32| {
            let mut v = Vec::new();
            if undef {
                v.push((dflt, dflt));
            }
            if !iv.is_empty() {
                let c = |k: i64| k.clamp(0, len as i64) as u32;
                v.push((c(iv.lo), c(iv.hi)));
            }
            v
        };
        let set = match (r, a, b) {
            (Some(_), Some(a), Some(b)) => {
                // Rule R-SUBSTR-SPAN: one entry per receiver constant and
                // piece pair, the one substring or the span that stands
                // for every pair's substring (`strs_span`): built in O(1),
                // the same set as one interned string per pair.
                let rs = self.nodes[recv as usize].strs;
                let recv = self.flat_atoms(rs);
                let mut out = Vec::new();
                let mut top = false;
                for r in recv {
                    let len = self.atoms[r as usize].len() as u32;
                    for &x in &pieces(a, 0, len) {
                        for &y in &pieces(b, len, len) {
                            match self.substring_entry(r, x, y) {
                                Some(c) => out.push(c),
                                None => top = true,
                            }
                        }
                    }
                }
                if top {
                    STRS_TOP
                } else if out.is_empty() {
                    return;
                } else {
                    out.sort_unstable();
                    out.dedup();
                    self.str_set(&out)
                }
            }
            _ => STRS_TOP,
        };
        let set = self.generated_strs(set);
        self.add_s(dst, &[], prim::STR, set);
    }

    /// Rule R-PFX-COMMON-HEAD, ECMA-262 13.15.3 step 1.d (the result of `+`
    /// with a String operand is the string-concatenation of both ToStrings,
    /// so it starts with the left one) and 6.1.4 (a String is its code unit
    /// sequence): the byte length of the longest text every entry of a left
    /// operand starts with. A prefix or PREFIX-AND-FREE entry starts with
    /// its `p`, a constant with its whole text; an entry of no known start
    /// (an infix) makes the head empty. The left entries of the sum decide
    /// it, nothing else: a set that only grows cuts it shorter, never
    /// longer, so loops end. A key that starts with the head is never a key
    /// that starts otherwise (7.1.19 ToPropertyKey, 7.2.9 SameValue).
    fn common_head(&self, left: &[Atom]) -> usize {
        if self.pfx_head_sabotage {
            return 0;
        }
        let start = |a: Atom| match self.atom_prefix(a) {
            Some(p) => p,
            None if self.atom_is_mark(a) => "",
            None => self.atoms[a as usize].as_str(),
        };
        let Some((&first, rest)) = left.split_first() else {
            return 0;
        };
        let first = start(first);
        let mut n = first.len();
        for &a in rest {
            if n == 0 {
                break;
            }
            // Whole characters only: the head is a text of its own.
            n = first[..n]
                .char_indices()
                .zip(start(a).chars())
                .take_while(|((_, x), y)| x == y)
                .last()
                .map_or(0, |((i, x), _)| i + x.len_utf8());
        }
        n
    }

    fn plus_strs_m3(&mut self, l: NodeId, r: NodeId, nested: [bool; 2]) -> (StrSet, bool) {
        let (ln, rn) = (&self.nodes[l as usize], &self.nodes[r as usize]);
        let (lp, lt, ls) = (ln.prim, !ln.pts.is_empty(), ln.strs);
        let (rp, rt, rs) = (rn.prim, !rn.pts.is_empty(), rn.strs);
        if (lp == 0 && !lt) || (rp == 0 && !rt) {
            return (STRS_NONE, false);
        }
        let r_str = rt || rp & prim::STR != 0;
        if lt || (lp & !prim::STR != 0 && r_str) {
            return (STRS_TOP, false);
        }
        if lp & prim::STR == 0 {
            return (STRS_NONE, false);
        }
        if ls == STRS_TOP || ls < STRS_SET0 {
            return (STRS_TOP, false);
        }
        // May the right operand be a text its set does not name?
        let open = rp & !prim::STR != 0 || rt || rs == STRS_TOP || rs < STRS_SET0;
        // Rule R-SUM-CONST-PART's bound, rule M5b's as in PLUS-NAMED: a
        // direct child sum's texts descend one expression tree, any other
        // operand may be on a path back from this sum.
        let exact = (nested[0] || !self.run_texts(ls))
            && (nested[1] || rp & prim::STR == 0 || !self.run_texts(rs));
        let (rs, ls) = (self.flat_strs(rs), self.flat_strs(ls));
        // Rule PREFIX-AND-FREE, ECMA-262 13.15.3: ToString(r) as
        // concatenation parts (`excl_parts`; `None` when one may be any
        // string or holds only while no unknown code exists), and the
        // characters none of them holds: every Ok(c) lacks those not in
        // `c`, every Err((e, s)) those of `e` not in `s`.
        let (rparts, rgated) = match self.excl_parts(r) {
            Some((ps, g)) => (Some(ps), g),
            None => (None, false),
        };
        let atoms = self.str_atoms(ls).len() + self.str_atoms(rs).len();
        let right = SumRight {
            open,
            exact: exact && self.sum_const_sabotage != Some("sumconst"),
            parts: rparts,
            gated: rgated,
        };
        let size = right.parts.as_ref().map_or(0, |p| p.len());
        if atoms <= PLUS_PREFIXES_K || size * 8 > atoms {
            return self.m3_products(ls, rs, &right);
        }
        let key = (ls & !STRS_RUN, rs & !STRS_RUN);
        let of = self.sum_memo.sums.get(&key);
        if let Some((_, r)) = of.and_then(|v| v.iter().find(|x| x.0 == right)) {
            return *r;
        }
        let r = self.m3_products(ls, rs, &right);
        let of = self.sum_memo.sums.entry(key).or_default();
        of.push((right, r));
        r
    }

    /// Rule M3's strings for the sets `ls` and `rs` (no spans).
    fn m3_products(&mut self, ls: StrSet, rs: StrSet, right: &SumRight) -> (StrSet, bool) {
        let (rparts, rgated) = (right.parts.as_deref(), right.gated);
        let left = self.str_atoms(ls).to_vec();
        self.charge_step(left.len() as u64 + self.str_atoms(rs).len() as u64);
        let mut gated = false;
        let e_r = rparts.map_or(0, |ps| {
            ps.iter().fold(!0u128, |m, &p| match p {
                Ok(c) => m & !ascii_mask(self.txt(c)),
                Err((e, s)) => m & e & !ascii_mask(self.txt(s)),
            })
        });
        // The right operand's known heads: its constants and prefixes, and
        // "" when it may be anything else; "" alone past the limit.
        let heads = self.str_atoms(rs).len() + usize::from(right.open);
        let trunc = left.len().saturating_mul(heads) > PLUS_PREFIXES_K;
        let mut tails: Vec<Txt> = Vec::new();
        if trunc || right.open {
            tails.push(Txt::Lit(""));
        }
        for &a in self.str_atoms(rs).iter().filter(|_| !trunc) {
            let t = match self.atom_prefix(a) {
                Some(p) => self.txt_in(a, p),
                None if self.atom_infix(a).is_some()
                    || self.atom_suffix(a).is_some()
                    || self.atom_excl(a).is_some() =>
                {
                    Txt::Lit("")
                }
                None => self.txt_of(a),
            };
            tails.push(t);
        }
        // Left PREFIX-AND-FREE entries of one (E, s) only: as in rule M8
        // (`excl_plus`) a suffix grows only then, or from an empty one; the
        // (E, s) parts of a node only grow, so they are one during one
        // stretch at most and loops end.
        let mut es = left
            .iter()
            .filter_map(|&a| self.atom_pfx_excl(a).map(|x| (x.1, x.2)));
        let alone = es.next().is_some_and(|first| es.all(|x| x == first));
        // Rule R-PFX-COMMON-HEAD: the head of `left`, read at the first
        // entry that needs it.
        let mut head: Option<usize> = None;
        // The masks whose products are made (see below).
        let mut done: crate::pts::FxHashSet<u128> = Default::default();
        let mut out: Vec<Atom> = Vec::new();
        let mut past = PastLimit::default();
        for a in left.iter().copied() {
            if self.stopped() {
                break;
            }
            // Rule PREFIX-AND-FREE: `p X s + r` starts with `p`, followed by
            // `X s` and ToString(r): with each part of r known, `p X (s t)`
            // (an empty `s` or one (E, s)), `p (X s) t` or `p (X s Y) s2`
            // per part as in rule M8 (past `PLUS_PREFIXES_K` products see
            // below and rule R-PFX-COMMON-HEAD); with r unknown the prefix
            // `p`.
            if let Some((p, e, s)) = self
                .atom_pfx_excl(a)
                .map(|(p, e, s)| (self.txt_in(a, p), e, self.txt_in(a, s)))
            {
                let Some(ps) = rparts else {
                    let k = prefix_key(self.txt(p));
                    out.push(self.atom(&k));
                    continue;
                };
                gated |= rgated;
                // Past `PLUS_PREFIXES_K` products: with no suffix one
                // `p (X R)`, R free of `e_r`; with a suffix rule
                // R-PFX-COMMON-HEAD: `p` is cut to the head `h` every left
                // entry starts with (`common_head`), and the entry is
                // `h X' s2` per (E, s2) of rule M8, X' free of what E
                // excludes and the rest of `p` lacks (`p x s` is
                // `h (p' x) s`). The same products as M8's alone when the
                // left entries share no head. How many masks one head and
                // suffix keep is rule SUM-ONE-MASK's (`PastLimit`).
                let keep = left.len().saturating_mul(ps.len()) <= PLUS_PREFIXES_K;
                let h = match (keep, head) {
                    (true, _) => 0,
                    (false, Some(h)) => h,
                    (false, None) => {
                        let h = self.common_head(&left);
                        head = Some(h);
                        h
                    }
                };
                if !keep && self.txt(s).is_empty() {
                    past.add(Some(self.txt(p)), e & e_r, "");
                    continue;
                }
                // Past the limit every left entry gives the same head `h`,
                // and its products depend on what is left of `e` alone: `e`
                // without the rest of `p` and (every product but the one
                // `alone` allows, whose `s` is every entry's) without `s`.
                // An entry with a mask seen before repeats that entry's
                // products: a set of many suffixes over few masks costs its
                // size plus that of the result, not the full product.
                if !keep {
                    let (ptext, stext) = (self.txt(p), self.txt(s));
                    let mut m = e & !ascii_mask(&ptext[h..]);
                    if !alone {
                        m &= !ascii_mask(stext);
                    }
                    if !done.insert(m) {
                        continue;
                    }
                }
                for &b in ps {
                    let (ptext, stext) = (self.txt(p), self.txt(s));
                    let joined;
                    let (e2, s2) = match b {
                        Ok(t) if stext.is_empty() || alone => {
                            joined = format!("{stext}{}", self.txt(t));
                            (e, joined.as_str())
                        }
                        Ok(t) => (e & !ascii_mask(stext), self.txt(t)),
                        Err((e2, s2)) => (e & e2 & !ascii_mask(stext), self.txt(s2)),
                    };
                    if keep {
                        let k = pfx_excl_key(ptext, e2, s2);
                        out.push(self.atom(&k));
                    } else {
                        let head = (h != 0).then_some(&ptext[..h]);
                        past.add(head, e2 & !ascii_mask(&ptext[h..]), s2);
                    }
                }
                continue;
            }
            // A left suffix or exclusion entry: the result's start is unknown.
            if self.atom_suffix(a).is_some() || self.atom_excl(a).is_some() {
                return (STRS_TOP, false);
            }
            if self.atom_is_mark(a) {
                out.push(a);
                continue;
            }
            let c = self.txt_of(a);
            // Rule CONST-AND-PARTS, ECMA-262 13.15.3: `c + r` with every
            // part of ToString(r) known is `c X t` per constant part (X
            // free of every ASCII character: a superset of `c t` alone) and
            // `c X s` per exclusion entry, each keeping what that part
            // excludes. A prefix entry `c t` or `c` would lose it (`'' +
            // '.'` is `.`, and `. + r` must still exclude what r excludes).
            // Rule R-SUM-CONST-PART, 13.15.3 step 1.d: `c` and a constant
            // part `t` give `c t` alone (the entry `c X t` reads back with
            // `c` folded into its head, so a text around the seam, the dot
            // of `name + '.' + path`, is lost). Only while neither operand
            // holds this sum's own results (`SumRight::exact`): those keep
            // the entry, so no constant grows. A `c t` that is a solver
            // spelling keeps the entry too (`str_const_atom`).
            // Both entries read back as exclusion entries (`atom_excl` folds `c`
            // into the head) and keep `c` as their prefix (`atom_prefix`:
            // a key that begins with `c` names only the keys of glob `c*`,
            // `entry_key_shape`); with `c` empty `X t`. On the left they are
            // rule PREFIX-AND-FREE's (`c` stays, only (E, s) grows as in
            // rule M8) or M8's (`excl_plus`), so no prefix grows and loops
            // end.
            if let (false, Some(ps)) = (trunc, rparts) {
                gated |= rgated;
                for &b in ps {
                    let ctext = self.txt(c);
                    if let (true, false, Ok(t)) = (right.exact, ctext.is_empty(), b) {
                        let k = format!("{ctext}{}", self.txt(t));
                        if let Some(at) = self.str_const_atom(&k) {
                            if self.sum_const_sabotage != Some("sumconst-drop") {
                                out.push(at);
                            }
                            continue;
                        }
                    }
                    let ctext = self.txt(c);
                    let (k, empty) = match b {
                        Ok(t) if !ctext.is_empty() => (pfx_excl_key(ctext, !0, self.txt(t)), false),
                        // `excl_key` of a nonzero set is never `None`.
                        Ok(t) => (excl_key(!0, self.txt(t)).unwrap(), self.txt(t).is_empty()),
                        Err((e, s2)) => (pfx_excl_key(ctext, e, self.txt(s2)), false),
                    };
                    let at = self.atom(&k);
                    if empty {
                        return (STRS_TOP, false);
                    }
                    out.push(at);
                }
                continue;
            }
            for &t in &tails {
                let p = format!("{}{}", self.txt(c), self.txt(t));
                if p.is_empty() {
                    return (STRS_TOP, false);
                }
                // Rule PREFIX-AND-FREE: a truncated product `c + r` is `c`
                // followed by ToString(r), which holds no character of
                // `e_r`.
                let at = if trunc {
                    gated |= rgated && e_r != 0;
                    self.pfx_excl_atom(&p, e_r, "")
                } else {
                    self.prefix_atom(&p)
                };
                out.push(at);
            }
        }
        out.sort_unstable();
        out.dedup();
        if !past.pairs.is_empty() {
            for (h, e, s) in past.entries(out.len(), self.one_mask_sabotage) {
                let k = match &h {
                    Some(h) => Some(pfx_excl_key(h, e, &s)),
                    None => excl_key(e, &s),
                };
                match k {
                    Some(k) => out.push(self.atom(&k)),
                    None => return (STRS_TOP, false),
                }
            }
            out.sort_unstable();
            out.dedup();
        }
        (self.str_set(&out), gated)
    }

    /// The atom of a program string constant `s`, or `None` when it is any
    /// string: the solver's own key spellings (`#elem`, the star key, the
    /// well-known symbol sentinels) are not the program's key of that
    /// spelling.
    pub(crate) fn str_const_atom(&mut self, s: &str) -> Option<Atom> {
        if !perry_hir::realm_manifest::representable_string_literal(s) {
            return None;
        }
        Some(self.atom(s))
    }
}

/// ToPropertyKey of a string `s` is an array index, which the element store
/// covers as it does a Number key's (`StoreIndexed`): "0", or a digit run
/// without a leading zero below 2^32 - 1.
pub(crate) fn index_string(s: &str) -> bool {
    let b = s.as_bytes();
    if b.is_empty() || b.len() > 10 || !b.iter().all(u8::is_ascii_digit) {
        return false;
    }
    if b.len() > 1 && b[0] == b'0' {
        return false;
    }
    s.parse::<u64>().is_ok_and(|v| v < u32::MAX as u64)
}

/// A WhiteSpace or LineTerminator code point (ECMA-262 12.2, 12.3), what
/// TrimString (22.1.3.32.1) and StringToNumber strip.
pub(super) fn str_white_space(c: char) -> bool {
    matches!(
        c,
        '\u{9}'
            | '\u{b}'
            | '\u{c}'
            | '\u{feff}'
            | '\u{a}'
            | '\u{d}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{20}'
            | '\u{a0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200a}' | '\u{202f}' | '\u{205f}' | '\u{3000}'
    )
}

/// ToIntegerOrInfinity(ToNumber(s)) of a String (ECMA-262 7.1.5, 7.1.4.1.1
/// StringToNumber, 7.1.4.1.2 RoundMVResult): StrWhiteSpaceChar trimmed;
/// empty is 0; StrNumericLiteral (a NonDecimalIntegerLiteral with no
/// sign or separators, or a StrDecimalLiteral: sign, `Infinity` or
/// digits with `.` and an exponent); anything else is NaN, which is 0.
/// The integer is saturated to ±2^53 (an infinity, or a value past the
/// safe range: callers clamp to a String length, so the same).
fn str_to_integer(s: &str) -> i64 {
    const LIM: f64 = 9007199254740992.0;
    let t = s.trim_matches(str_white_space);
    let sat = |f: f64| -> i64 {
        if f.is_nan() {
            0
        } else {
            f.trunc().clamp(-LIM, LIM) as i64
        }
    };
    if t.is_empty() {
        return 0;
    }
    let b = t.as_bytes();
    if b.len() > 2 && b[0] == b'0' {
        let radix = match b[1] {
            b'x' | b'X' => 16,
            b'o' | b'O' => 8,
            b'b' | b'B' => 2,
            _ => 0,
        };
        if radix != 0 {
            let mut v = 0f64;
            for &c in &b[2..] {
                match (c as char).to_digit(radix) {
                    Some(d) => v = v * radix as f64 + d as f64,
                    None => return 0,
                }
            }
            return sat(v);
        }
    }
    let (neg, body) = match b[0] {
        b'+' => (false, &t[1..]),
        b'-' => (true, &t[1..]),
        _ => (false, t),
    };
    if body == "Infinity" {
        return if neg { -LIM as i64 } else { LIM as i64 };
    }
    // StrUnsignedDecimalLiteral: DecimalDigits [. [DecimalDigits]] [Exp]
    // | . DecimalDigits [Exp]; Exp: (e|E) [+|-] DecimalDigits.
    let d = body.as_bytes();
    let mut i = 0;
    let digits = |i: &mut usize| {
        let st = *i;
        while *i < d.len() && d[*i].is_ascii_digit() {
            *i += 1;
        }
        *i - st
    };
    let int = digits(&mut i);
    let mut frac = 0;
    if i < d.len() && d[i] == b'.' {
        i += 1;
        frac = digits(&mut i);
    }
    if int == 0 && frac == 0 {
        return 0;
    }
    if i < d.len() && (d[i] == b'e' || d[i] == b'E') {
        i += 1;
        if i < d.len() && (d[i] == b'+' || d[i] == b'-') {
            i += 1;
        }
        if digits(&mut i) == 0 {
            return 0;
        }
    }
    if i != d.len() {
        return 0;
    }
    // The text is a StrDecimalLiteral, which Rust's f64 parser reads with
    // the same correctly rounded value.
    match t.parse::<f64>() {
        Ok(f) => sat(f),
        Err(_) => 0,
    }
}

#[cfg(test)]
#[path = "strs_tests.rs"]
mod tests;

/// Rule EMPTY-PFX on (`PERRY_FACTS_EMPTY_PFX=0` turns it off: sabotage).
fn empty_pfx_exact() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PERRY_FACTS_EMPTY_PFX").as_deref() != Ok("0"))
}
