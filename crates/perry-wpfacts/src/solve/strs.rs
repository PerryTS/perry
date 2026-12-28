//! The string constants a node holds (`Node::strs`, DESIGN SEEDKV): one
//! value lattice beside `prim`. A string literal is a source node holding
//! its one atom (`Gen::str_literal`); copy edges and the filters that pass a
//! string join sets; every other string birth is any string (`STRS_TOP`),
//! the default of `add_prim`. A set past `STRS_K` atoms is any string.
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
/// right operand be any other text, and its parts with their `gated`.
#[derive(PartialEq, Eq)]
struct SumRight {
    open: bool,
    parts: Option<Arc<[Part]>>,
    gated: bool,
}

/// Results of the `+` rules over large operand sets. The copies of one
/// sum in a context-sensitive function see the same sets one after the
/// other, and each result is a function of the key alone: atoms and
/// interned sets never change.
#[derive(Default)]
pub struct SumMemo {
    /// `Model::excl_parts`: per set, the parts of the other values before
    /// and after the set's own, and the result.
    parts: FxHashMap<StrSet, Vec<(Vec<Part>, Vec<Part>, Arc<[Part]>)>>,
    /// `Model::plus_strs_m3`: per pair of sets.
    sums: FxHashMap<(StrSet, StrSet), Vec<(SumRight, (StrSet, bool))>>,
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

impl Model {
    /// The interned set of `atoms` (sorted, distinct; `STRS_TOP` past
    /// `STRS_K`).
    // `STRS_K` is a tuning bound; at `usize::MAX` the cap is off and the
    // comparison is always false, which clippy flags.
    #[allow(clippy::absurd_extreme_comparisons)]
    pub(crate) fn str_set(&mut self, atoms: &[Atom]) -> StrSet {
        let hash = atoms.iter().fold(0u64, |h, &a| h.wrapping_add(mix(a)));
        self.str_set_hashed(atoms, hash)
    }

    /// `str_set` of `atoms` whose content hash (`StrSetIndex`) is `hash`.
    #[allow(clippy::absurd_extreme_comparisons)]
    fn str_set_hashed(&mut self, atoms: &[Atom], hash: u64) -> StrSet {
        if atoms.is_empty() {
            return STRS_NONE;
        }
        if atoms.len() > STRS_K {
            return STRS_TOP;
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
    // See `str_set`: the `STRS_K` comparison is always false while the cap is off.
    #[allow(clippy::absurd_extreme_comparisons)]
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
        // Finite fallback: two finite sets join to their union (below), a set
        // of atoms the solve already holds, so the sets are subsets of that
        // finite atom universe (DESIGN 2, key 7). Any other join is the
        // unrestricted element, which covers every name any entry supplies.
        if self.finite_fallback {
            let (x, y) = (a & !STRS_RUN, b & !STRS_RUN);
            if x == y {
                return a | b;
            }
            if x < STRS_SET0 || y < STRS_SET0 {
                return STRS_ALL;
            }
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
            if v.len() > STRS_K {
                // Past the bound: any String, a reflective key's entry kept.
                return if self.strs_reflective(a) || self.strs_reflective(b) {
                    self.reflective_key_strs()
                } else if self.strs_can_spell(a, "prototype") || self.strs_can_spell(b, "prototype")
                {
                    STRS_ALL
                } else {
                    STRS_TOP
                };
            }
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
        if self.finite_fallback {
            return STRS_ALL;
        }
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
    /// character `js_util_format` parses a specifier at? ⊤ and a bare
    /// marker may be any String; else each string entry: a constant by its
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
        if node
            .pts
            .to_sorted()
            .into_iter()
            .any(|t| t == TOP || self.bare_marker(t))
        {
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
            .filter(|&t| t == TOP || self.bare_marker(t))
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
    pub(crate) fn key_entry_shapes(&mut self, n: NodeId) -> Option<Vec<(Atom, KeyShapeId)>> {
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
        // R-SUBSTR-SPAN: a key names each member itself (listed).
        let atoms = self.flat_atoms(node.strs);
        let mut out = Vec::with_capacity(atoms.len());
        for a in atoms {
            // Rule NUM-CONST-KEY: a program constant names itself (7.1.19),
            // also one that spells a Number key ("1", "1e1"), for which
            // `key_shape` keeps no shape (`may_be_numeric`): only a solver
            // spelling (`atom_is_mark`) is read by its shape, and one with
            // no shape is any key.
            match self.entry_key_shape(a) {
                0 if self.atom_is_mark(a) => return None,
                s => out.push((a, s)),
            }
        }
        Some(out)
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
        if let Some(("", e, s)) = self.atom_pfx_excl(a).filter(|_| empty_pfx_exact()) {
            if e != 0 || !s.is_empty() {
                let s = s.to_string();
                return self.free_shape(e, &s);
            }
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
            let literal_atom = |a: &Atom| {
                self.str_literals.contains_key(a)
                    || NAMED_TEXTS.contains(&self.atoms[*a as usize].as_str())
            };
            let literal = |t: &str| {
                self.atom_index
                    .get(t)
                    .is_some_and(|a| self.str_literals.contains_key(a))
                    || NAMED_TEXTS.contains(&t)
            };
            // R-SUBSTR-SPAN: a span holds two members or more; each member
            // is tested as its atom was (the first that is no literal
            // ends the test), and listed once.
            let spans: Vec<_> = if class & SET_SPAN != 0 {
                atoms.iter().filter_map(|&a| self.atom_span(a)).collect()
            } else {
                Vec::new()
            };
            if bounded
                && x.strs & STRS_RUN != 0
                && (atoms.len() > 1 || !spans.is_empty())
                && !(atoms
                    .iter()
                    .all(|a| self.atom_span(*a).is_some() || literal_atom(a))
                    && spans
                        .iter()
                        .all(|sp| sp.windows().all(|(f, t)| literal(self.span_text(sp, f, t)))))
            {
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
        if key && !self.finite_fallback {
            if let Some(s) = self.plus_key_concat(l, r) {
                if self.key_concat_sabotage && s != STRS_NONE {
                    let wrong = self.atom("wrong-key");
                    return (self.str_set(&[wrong]), false);
                }
                return (s, false);
            }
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
        if self.finite_fallback {
            let empty = [l, r].into_iter().any(|n| {
                let v = &self.nodes[n as usize];
                v.prim == 0 && v.pts.is_empty()
            });
            return (if empty { STRS_NONE } else { STRS_ALL }, false);
        }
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
        let m3 = self.plus_strs_m3(l, r);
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
        if self.unseen_builtin_writer() || t == TOP || self.is_marker(t) {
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
                nd.range,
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
    /// show their source, builtin and host objects, ⊤, markers).
    pub(crate) fn object_tag_chain(&mut self, t: Tok) -> Option<Vec<Tok>> {
        self.object_tag_chain_of(t, false)
    }

    /// `object_tag_chain` for ToString (`key` false: hint default or
    /// string, all four members) or for ToPropertyKey (`key` true, rule
    /// R-KEY-OBJECT: hint string, so `valueOf` is never read).
    pub(crate) fn object_tag_chain_of(&mut self, t: Tok, key: bool) -> Option<Vec<Tok>> {
        if t == TOP || self.is_marker(t) {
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
    fn objtag_probe_of(&mut self, t: Tok, for_key: bool) {
        let fresh = match for_key {
            true => self.objkey_probed.insert(t),
            false => self.objtag_probed.insert(t),
        };
        if !fresh {
            return;
        }
        let recv = self.node_l("objtag-recv");
        for (i, k) in OBJECT_TAG_KEYS.into_iter().enumerate() {
            if for_key && k == "valueOf" {
                continue;
            }
            let i = match for_key {
                true => i | crate::model::OBJKEY_PROBE as usize,
                false => i,
            };
            let key = Key::Named(self.atom(k));
            let dst = self.node_l("objtag-read");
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

    /// Rule R-KEY-OBJECT: the [[Get]] of "valueOf" ToPropertyKey makes on
    /// `t` once its `toString` may be no function, once per object.
    pub(crate) fn objkey_probe_value_of(&mut self, t: Tok) {
        if !self.objkey_value_of.insert(t) {
            return;
        }
        let recv = self.node_l("objtag-recv");
        let key = Key::Named(self.atom("valueOf"));
        let dst = self.node_l("objtag-read");
        self.cons(
            dst,
            Cons::ObjTagProbe {
                t,
                key: 2 | crate::model::OBJKEY_PROBE,
            },
        );
        self.cons(
            recv,
            Cons::Load {
                key,
                dst,
                region: self.read_region(),
            },
        );
        self.add_tok(recv, t);
    }

    /// Is `f` %Object.prototype.<name>%?
    pub(crate) fn object_proto_native(&self, f: Tok, name: &str) -> bool {
        let want = format!("Object.prototype.{name}");
        match self.toks[f as usize] {
            TokKind::BuiltinFn(Native::Member { identity, .. }) => identity == want,
            TokKind::Builtin(ns) => crate::builtins::ns_by_name(&want) == Some(ns),
            _ => false,
        }
    }

    /// Rule R-KEY-OBJECT, ECMA-262 7.1.19 ToPropertyKey -> 7.1.1
    /// ToPrimitive( key, string ) -> 7.1.1.1 OrdinaryToPrimitive ->
    /// 20.1.3.6 Object.prototype.toString: a key value that is an ordinary
    /// object (`object_tag_chain_of`: program class instance, literal,
    /// `new f()`, `Object.create(p)`, chain of program prototypes ending at
    /// %Object.prototype%) with no `@@toPrimitive` on its chain, whose
    /// [[Get]] of "toString" gives %Object.prototype.toString% and nothing
    /// else, and with no `@@toStringTag`, is the one property name
    /// "[object Object]". With hint string `toString` is called first and
    /// the intrinsic returns a String, so `valueOf` is never read.
    ///
    /// The tokens of `toks` that are such objects leave the key the rule
    /// `c` of key node `n` sees; `c` runs on the key node's side node as
    /// well, which holds that String constant. The returned tokens are the
    /// rest (⊤, markers, arrays, functions, builtin and host objects,
    /// Proxies, escaped or relinked objects, objects with one of the three
    /// members): the key they were before. When an object stops being
    /// such an object (a probe sees another member, it or a link of its
    /// chain escapes), the side node gets the object itself, where `c`
    /// treats it as that general key (monotone: the name stays, the
    /// general key is added). A (key node, object) pair the side node
    /// answers for stays there. `PERRY_FACTS_SABOTAGE=keyobject`: off.
    pub(crate) fn key_objects(
        &mut self,
        n: NodeId,
        c: &Cons,
        toks: crate::solve::Tokens<'_>,
    ) -> Vec<Tok> {
        let mut rest = Vec::new();
        // Every rule of `n` is applied to each object of `n`, so a rule of
        // a key node that has a side node is the side node's as well.
        let mut routed = self.objkey_routed(n);
        let whole = toks.len() == self.nodes[n as usize].pts.len();
        let (mut general, mut open) = (None, Vec::new());
        for &t in toks {
            if self.objkey_done.contains(&(n, t)) {
                routed = true;
                continue;
            }
            if self.objkey_never(t) {
                general = Some(t);
                rest.push(t);
                continue;
            }
            match self.object_tag_chain_of(t, true) {
                Some(chain) => {
                    let k = match self.objkey_node.get(&n) {
                        Some(&k) => k,
                        None => {
                            let k = self.node_l("objkey");
                            self.nodes[k as usize].frame = self.nodes[n as usize].frame;
                            self.objkey_node.insert(n, k);
                            k
                        }
                    };
                    self.objkey_done.insert((n, t));
                    self.objtag_probe_of(t, true);
                    // `(n, t)` is done once, `k` is `n`'s alone and a chain
                    // names an object once: no list holds the pair yet.
                    // One registration per link, counted as work (R-WORK).
                    self.charge_step(chain.len() as u64);
                    for c in chain {
                        self.objkey_watch.entry(c).or_default().push((k, t));
                    }
                    let name = self.atom("[object Object]");
                    let strs = self.str_set(&[name]);
                    self.add_s(k, &[], prim::STR, strs);
                    // A probe that ran at once may have opened `t`.
                    if self.objkey_open.contains(&t) {
                        self.add_tok(k, t);
                    }
                    routed = true;
                }
                None => {
                    open.push(t);
                    rest.push(t);
                }
            }
        }
        if whole {
            let set = self.nodes[n as usize].pts.set_id();
            self.objkey_memo.insert(
                n,
                crate::model::ObjKeyMemo {
                    len: toks.len() as u32,
                    set,
                    general,
                    open,
                },
            );
        }
        if routed {
            let k = self.objkey_node[&n];
            self.cons(k, *c);
        }
        rest
    }

    /// Key node `n` has a side node (rule R-KEY-OBJECT).
    pub(crate) fn objkey_routed(&self, n: NodeId) -> bool {
        !matches!(self.key_replay_sabotage, 1 | 3) && self.objkey_node.contains_key(&n)
    }

    /// `t` is never the side node's key object (`object_tag_chain_of` with
    /// `key` is `None` for it from now on): ⊤, a marker, no ordinary
    /// program object, or itself escaped, hardened, relinked or opened.
    /// Each of these only ever becomes true.
    fn objkey_never(&self, t: Tok) -> bool {
        if t == TOP || self.is_marker(t) {
            return true;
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
        !ordinary
            || self.is_escaped(t)
            || self.hard.contains_key(&t)
            || self.super_relink.contains(&t)
            || self.objkey_open.contains(&t)
    }

    /// Rule KEY-REPLAY (ECMA-262 7.1.19 ToPropertyKey): the replay of a
    /// computed read's key rule (`Cons::IdxKey`) on key node `n`. The rule
    /// reads of its key objects only whether there is one that may be any
    /// key (`apply_idx_key`: every use of the tokens is "none or some"),
    /// and R-KEY-OBJECT (`key_objects`) takes the others to the side node,
    /// a pair (key node, object) once and for good. So a replay on a set
    /// that was looked at whole needs one object that is surely any key
    /// (`objkey_never`), the objects whose chain decided so far (looked at
    /// again, as before), and the side node; the objects of the side node
    /// are not walked again. A key node whose set changed since is replayed
    /// in full. `PERRY_FACTS_SABOTAGE=keyreplay`: every replay in full.
    pub(crate) fn key_replay_memo(&mut self, n: NodeId, c: &Cons, toks: &mut Vec<Tok>) -> bool {
        if self.key_replay_sabotage == 1
            || !matches!(c, Cons::IdxKey { .. })
            || !c.converts_key_at(n)
            || self.key_object_sabotage
            || self.to_prim_ret_nodes.contains(&n)
        {
            return false;
        }
        let pts = &self.nodes[n as usize].pts;
        let Some(m) = self.objkey_memo.get(&n) else {
            return false;
        };
        let same = m.len as usize == pts.len() && m.set == pts.set_id();
        if !same && self.key_replay_sabotage != 5 {
            return false;
        }
        if self.key_replay_sabotage != 2 {
            toks.extend(m.general);
        }
        if self.key_replay_sabotage != 4 {
            toks.extend_from_slice(&m.open);
        }
        toks.sort_unstable();
        self.key_replays += 1;
        true
    }

    /// Rule R-KEY-OBJECT: ToPropertyKey of object `t` may be any key: every
    /// side node that took "[object Object]" for a key object whose chain
    /// holds `t` gets that key object, the general key.
    pub(crate) fn objkey_widen(&mut self, t: Tok) {
        if !self.objkey_open.insert(t) {
            return;
        }
        for (k, o) in self.objkey_watch.remove(&t).unwrap_or_default() {
            self.add_tok(k, o);
        }
    }

    /// ToString of object `t` may be any string: every String node that
    /// took its "[object Object]" is any string.
    pub(crate) fn objtag_widen(&mut self, t: Tok) {
        if !self.objtag_open.insert(t) {
            return;
        }
        for d in self.objtag_watch.remove(&t).unwrap_or_default() {
            self.add_s(d, &[], prim::STR, STRS_ALL);
        }
    }

    fn excl_parts(&mut self, n: NodeId) -> Option<(Arc<[Part]>, bool)> {
        let (p, toks, strs, rg) = {
            let x = &self.nodes[n as usize];
            (x.prim, x.pts.to_sorted(), x.strs, x.range)
        };
        let mut out = Vec::new();
        // Rule NUM-TEXT, ECMA-262 6.1.6.1.20 Number::toString(x, 10): the
        // text is "NaN", "Infinity", "-Infinity" or digits with `-`, `.`,
        // `e` and `+`; for an integer of magnitude below 10^21 digits and
        // `-` alone. The interval (`range::Iv`, every Number an integer,
        // never NaN or an infinity) within ±2^53 says the latter.
        // 6.1.6.2.14 BigInt::toString: digits and `-`.
        if p & prim::NUM != 0 {
            let int = !rg.is_empty() && rg.lo >= -(1i64 << 53) && rg.hi <= 1i64 << 53;
            let chars = if int {
                INT_TEXT_CHARS
            } else if !self.nodes[n as usize].frac() {
                INT_NAN_TEXT_CHARS
            } else {
                NUM_TEXT_CHARS
            };
            out.push(Err((!ascii_mask(chars), Txt::Lit(""))));
        }
        if p & prim::BIGINT != 0 {
            out.push(Err((!ascii_mask(INT_TEXT_CHARS), Txt::Lit(""))));
        }
        let mut gated = false;
        // A large set's own parts are read only when the memo has no result
        // for it: it has one only for a set with parts (`None` below).
        let large = p & prim::STR != 0
            && strs >= STRS_SET0
            && self.strs_class(strs) & SET_SPAN == 0
            && self.str_atoms(strs).len() > PLUS_PREFIXES_K;
        let known = large && self.sum_memo.parts.contains_key(&strs);
        let before = out.len();
        if p & prim::STR != 0 && !known {
            if strs < STRS_SET0 {
                return None;
            }
            self.set_parts(strs, &mut out)?;
        }
        let after = out.len();
        for (bit, text) in [
            (prim::UNDEF, "undefined"),
            (prim::NULL, "null"),
            (prim::TRUE, "true"),
            (prim::FALSE, "false"),
        ] {
            if p & bit != 0 {
                out.push(Ok(Txt::Lit(text)));
            }
        }
        // Rule OBJECT-TO-STRING: an ordinary object whose ToPrimitive
        // reaches only %Object.prototype.toString% is "[object Object]"
        // (`object_tag_chain`); a builtin function its NativeFunction text.
        let (mut native, mut plain) = (false, false);
        for t in toks {
            if let Some(chain) = self
                .objtag_sink
                .and_then(|d| self.object_tag_chain(t).map(|c| (d, c)))
            {
                let (d, chain) = chain;
                self.objtag_probe(t);
                for c in chain {
                    let w = self.objtag_watch.entry(c).or_default();
                    if !w.contains(&d) {
                        w.push(d);
                    }
                }
                plain = true;
            } else if self.native_fn_text(t, false) {
                native = true;
            } else {
                return None;
            }
        }
        if native {
            out.push(Err((0, Txt::Lit(NATIVE_CODE_TAIL))));
            gated = true;
        }
        if plain {
            out.push(Ok(Txt::Lit("[object Object]")));
        }
        // A part whose strings another part all holds adds no string: `c`
        // is in `X·s` when `c` ends with `s` and its head holds no character
        // of E, `X1·s1` in `X2·s2` when `s1` is `h s2`, E1 holds E2 and `h`
        // holds no character of E2. Dropping it keeps the
        // same set of strings (equal parts: the first stays), so rule M8
        // sees one part where the strings are one entry's.
        let key = large.then(|| (out[..before].to_vec(), out[after..].to_vec()));
        if let Some((head, tail)) = &key {
            if let Some((_, _, ps)) = self
                .sum_memo
                .parts
                .get(&strs)
                .and_then(|v| v.iter().find(|x| x.0 == *head && x.1 == *tail))
            {
                return Some((ps.clone(), gated));
            }
            if known {
                out.truncate(before);
                self.set_parts(strs, &mut out)?;
                out.extend_from_slice(tail);
            }
        }
        let keep = canonical_keep(
            &out.iter()
                .map(|&p| match p {
                    Ok(t) => Ok(self.txt(t)),
                    Err((e, t)) => Err((e, self.txt(t))),
                })
                .collect::<Vec<_>>(),
        );
        let out: Arc<[Part]> = out
            .into_iter()
            .zip(keep)
            .filter_map(|(part, keep)| keep.then_some(part))
            .collect();
        // Kept only where it is much smaller than the set it is made of.
        if let Some((head, tail)) = key {
            if out.len() * 8 <= self.str_atoms(strs).len() {
                let of = self.sum_memo.parts.entry(strs).or_default();
                of.push((head, tail, out.clone()));
            }
        }
        Some((out, gated))
    }

    /// Appends the parts of the values of `strs` (`excl_parts`; `None`: one
    /// may be any string).
    fn set_parts(&mut self, strs: StrSet, out: &mut Vec<Part>) -> Option<()> {
        for a in self.flat_atoms(strs) {
            match self
                .atom_excl(a)
                .or_else(|| self.atom_suffix(a).map(|s| (0, s)))
            {
                Some((e, s)) => out.push(Err((e, self.txt_in(a, s)))),
                None if self.atom_is_mark(a) => return None,
                None => out.push(Ok(self.txt_of(a))),
            }
        }
        Some(())
    }

    /// `excl_parts` with its texts spelled out.
    #[cfg(test)]
    fn excl_parts_text(&mut self, n: NodeId) -> Option<(Vec<StringPart>, bool)> {
        let (parts, gated) = self.excl_parts(n)?;
        let parts = parts
            .iter()
            .map(|&p| match p {
                Ok(t) => Ok(self.txt(t).to_string()),
                Err((e, t)) => Err((e, self.txt(t).to_string())),
            })
            .collect();
        Some((parts, gated))
    }

    /// Rule M8, ECMA-262 13.15.3 (two Strings give their concatenation):
    /// with an exclusion entry on either side and only constants and
    /// exclusion entries on both, `X·s + t` is `X·(s t)`; `c + X·s` is
    /// `(c X)·s`, whose head holds no character of E that `c` lacks;
    /// `X1·s1 + X2·s2` is `(X1 s1 X2)·s2`, whose head holds no character
    /// excluded on both sides and absent from `s1`; `X·s + t` of a left
    /// operand with more values is `(X s)·t` likewise. Exact for the first,
    /// a superset for the others. Suffixes grow only from a left entry
    /// with an empty suffix or from the left operand's one value (a node
    /// holds one value alone during one stretch at most, sets only grow),
    /// so loops end; two constants are rule M5's, a pair of constants
    /// beside exclusion entries `c·t`.
    fn excl_plus(&mut self, l: NodeId, r: NodeId) -> Option<(StrSet, bool)> {
        let (lp, lg) = self.excl_parts(l)?;
        let (rp, rg) = self.excl_parts(r)?;
        self.charge_step(lp.len() as u64 * rp.len() as u64);
        // An operand holding a set a rule made of several strings (rule
        // M5b, below).
        let many_run = |m: &Self, n: NodeId| {
            let x = &m.nodes[n as usize];
            x.strs & STRS_RUN != 0 && (m.str_atoms(x.strs).len() > 1 || m.strs_has_span(x.strs))
        };
        let join = many_run(self, l) || many_run(self, r);
        if lp.iter().chain(rp.iter()).all(|p| p.is_ok()) {
            // Rule OBJECT-TO-STRING: constants beside an object's
            // "[object Object]" (`excl_parts`) are the concatenations of
            // the texts; constants alone are rule M3's (`plus_const`).
            if !lp
                .iter()
                .chain(rp.iter())
                .any(|&p| p.is_ok_and(|c| self.txt(c) == "[object Object]"))
            {
                return None;
            }
            // Under rule M5b's bound too: a sum beside its own earlier
            // results (`m = {}; m = m + " u"` in a loop) would spell one
            // longer text every round. Such a sum takes the entries below.
            if !join {
                let mut out = Vec::new();
                for a in lp.iter() {
                    for b in rp.iter() {
                        if let (&Ok(c), &Ok(t)) = (a, b) {
                            let k = format!("{}{}", self.txt(c), self.txt(t));
                            out.push(self.atom(&k));
                        }
                    }
                }
                out.sort_unstable();
                out.dedup();
                return Some((self.str_set(&out), lg || rg));
            }
        }
        // Rule M5b's bound on rule M8: beside an operand holding a set a
        // rule made (`STRS_RUN`) of several strings, the entries of one
        // suffix are one entry whose excluded set is what all of them
        // exclude (a superset: each entry's strings are that entry's). A
        // product of two exclusion entries mints the mask
        // `e1 & e2 & !mask(s1)`, so products of many entries mint ever more
        // masks (the suffix argument above bounds suffixes, not masks), and
        // a `+` beside its own earlier results would mint more every round.
        // Joined, the mask of a suffix only shrinks from round to round, so
        // loops end.
        let alone = lp.len() == 1;
        let mut out = Vec::new();
        for &a in lp.iter() {
            for &b in rp.iter() {
                let k = match (a, b) {
                    (Err((e, s)), Ok(t)) if self.txt(s).is_empty() || alone => {
                        excl_key(e, &format!("{}{}", self.txt(s), self.txt(t)))
                    }
                    (Err((e, s)), Ok(t)) => excl_key(e & !ascii_mask(self.txt(s)), self.txt(t)),
                    (Ok(c), Err((e, s))) => excl_key(e & !ascii_mask(self.txt(c)), self.txt(s)),
                    (Err((e1, s1)), Err((e2, s2))) => {
                        excl_key(e1 & e2 & !ascii_mask(self.txt(s1)), self.txt(s2))
                    }
                    // Two constants beside exclusion entries: `c t` is
                    // `c·t`, whose head `c` holds no character it lacks (a
                    // suffix only from a right constant, so loops end).
                    (Ok(c), Ok(t)) => excl_key(!ascii_mask(self.txt(c)), self.txt(t)),
                };
                out.push(self.atom(&k?));
            }
        }
        if join {
            let mut by_suffix: std::collections::BTreeMap<String, u128> = Default::default();
            for &a in &out {
                let (e, s) = self
                    .atom_excl(a)
                    .or_else(|| self.atom_suffix(a).map(|s| (0, s)))?;
                *by_suffix.entry(s.to_string()).or_insert(e) &= e;
            }
            out.clear();
            for (s, e) in by_suffix {
                out.push(self.excl_atom(e, &s)?);
            }
        }
        out.sort_unstable();
        out.dedup();
        Some((self.str_set(&out), lg || rg))
    }

    /// Is `t` an object of the RegExp family (a literal's or a
    /// constructor's)?
    pub(super) fn is_regexp_tok(&self, t: Tok) -> bool {
        t != TOP
            && matches!(self.toks[t as usize], TokKind::Obj(tm, _)
                if matches!(self.tmpls[tm as usize].kind, TmplKind::BObj { what: "RegExp", .. }))
    }

    /// Is `t` a native Error (a runtime ErrorHeader: `builtins::error_tok`,
    /// `Gen::error_obj`, `Model::runtime_error`)? A subclass instance, a
    /// Proxy, a marker and ⊤ are not.
    pub(super) fn native_error_tok(&self, t: Tok) -> bool {
        t != TOP
            && matches!(self.toks[t as usize], TokKind::Obj(tm, _)
                if matches!(self.tmpls[tm as usize].kind, TmplKind::BObj { what: "Error", .. }))
    }

    /// Rule M9, ECMA-262 22.2.6.11 RegExp.prototype[@@replace] with a
    /// global regex `t` whose pattern is one class (or character) C and a
    /// String replacement `r` with no `$` (GetSubstitution is `r` itself)
    /// and no ASCII character of C: every match is one C character, and
    /// each one is replaced, so the result holds no ASCII character of C
    /// (an exclusion entry). Only while no unknown code exists and nothing
    /// writes what @@replace reads (`REGEXP_REPLACE_READS`) on
    /// RegExp.prototype or `t`; else any string. `None` while an operand
    /// holds no value yet.
    pub(crate) fn class_replace_strs(&mut self, t: Tok, repl: NodeId) -> Option<StrSet> {
        let empty = |m: &Self, n: NodeId| {
            let x = &m.nodes[n as usize];
            x.prim == 0 && x.pts.is_empty()
        };
        if empty(self, repl) {
            return None;
        }
        if self.finite_fallback || self.unseen_builtin_writer() {
            return Some(STRS_TOP);
        }
        let lit = match self.toks[t as usize] {
            TokKind::Obj(tm, _) => self.regexp_class_of.get(&tm).copied(),
            _ => None,
        };
        let mask = match (lit, self.regexp_ctor_args.get(&t).copied()) {
            (Some(mk), _) => mk,
            (None, Some((p, f))) => {
                if empty(self, p) || empty(self, f) {
                    return None;
                }
                let (Some(pa), Some(fa)) = (self.one_str_const(p), self.one_str_const(f)) else {
                    return Some(STRS_TOP);
                };
                let (ps, fs) = (
                    self.atoms[pa as usize].clone(),
                    self.atoms[fa as usize].clone(),
                );
                match crate::builtins::regex_tail::global_class(&ps, &fs) {
                    Some(mk) => mk,
                    None => return Some(STRS_TOP),
                }
            }
            _ => return Some(STRS_TOP),
        };
        let np = crate::builtins::native_proto(self, "RegExp");
        for key in crate::builtins::string_methods::REGEXP_REPLACE_READS {
            let a = self.atom(key);
            let f = self.field(t, a);
            if crate::builtins::native_written(self, np, a) || !empty(self, f) {
                return Some(STRS_TOP);
            }
        }
        let Some(r) = self
            .one_str_const(repl)
            .map(|a| self.atoms[a as usize].clone())
        else {
            return Some(STRS_TOP);
        };
        if r.contains('$') || ascii_mask(&r) & mask != 0 {
            return Some(STRS_TOP);
        }
        match self.excl_atom(mask, "") {
            Some(a) => Some(self.str_set(&[a])),
            None => Some(STRS_TOP),
        }
    }

    /// Rule M4, ECMA-262 13.15.3: when the right operand `r` holds only
    /// Strings, each a non-empty constant or a known suffix, `l + r` is
    /// ToString(l) followed by one of them: it ends with it.
    fn suffix_strs(&mut self, r: NodeId) -> Option<StrSet> {
        let node = &self.nodes[r as usize];
        if node.prim != prim::STR || !node.pts.is_empty() || node.strs < STRS_SET0 {
            return None;
        }
        let mut out = Vec::new();
        for a in self.str_atoms(node.strs).to_vec() {
            if let Some(sp) = self.atom_span(a) {
                // R-SUBSTR-SPAN: "ends with m" for every member m is the
                // union, per end t, of "ends with" the shortest member
                // ending at t (a longer one ending there ends with it);
                // an empty member is no suffix (as a "" constant).
                if sp.may_empty() {
                    return None;
                }
                for (f, t) in self.span_shortest_by_end(&sp) {
                    let c = self.span_text(&sp, f, t).to_string();
                    out.push(self.suffix_atom(&c));
                }
                continue;
            }
            if self.atom_suffix(a).is_some() {
                out.push(a);
            } else if let Some((_, s)) = self.atom_excl(a).filter(|x| !x.1.is_empty()) {
                let s = s.to_string();
                out.push(self.suffix_atom(&s));
            } else if self.atom_is_mark(a) || self.atoms[a as usize].is_empty() {
                return None;
            } else {
                let c = self.atoms[a as usize].clone();
                out.push(self.suffix_atom(&c));
            }
        }
        out.sort_unstable();
        out.dedup();
        Some(self.str_set(&out))
    }

    /// The one constant a String-only node holds when it holds exactly one
    /// (no prefix, infix or suffix entry, no other value).
    pub(crate) fn one_str_const(&self, n: NodeId) -> Option<Atom> {
        self.one_str_const_but(n, 0)
    }

    /// `one_str_const` of the node's values other than the primitives
    /// `but` (values the caller's operation throws on).
    pub(crate) fn one_str_const_but(&self, n: NodeId, but: u16) -> Option<Atom> {
        let x = &self.nodes[n as usize];
        if x.prim & !but != prim::STR || !x.pts.is_empty() || x.strs < STRS_SET0 {
            return None;
        }
        match self.str_atoms(x.strs) {
            &[a] if !self.atom_is_mark(a) => Some(a),
            _ => None,
        }
    }

    /// Rule M5, ECMA-262 13.15.3 (ApplyStringOrNumericBinaryOperator: two
    /// Strings give their concatenation): a left operand that holds only
    /// the String `c` and a right operand that holds only the String `d`
    /// give the one String `cd`. Finite with no bound: sets only grow, so a
    /// node holds one constant alone during one stretch at most, and each
    /// `+` makes at most one constant by this rule; every other pair is
    /// rule M3's (prefixes) and M4's (suffixes).
    fn plus_const(&mut self, l: NodeId, r: NodeId) -> Option<StrSet> {
        let (a, b) = (self.one_str_const(l)?, self.one_str_const(r)?);
        let s = format!("{}{}", self.atoms[a as usize], self.atoms[b as usize]);
        let c = self.str_const_atom(&s)?;
        Some(self.str_set(&[c]))
    }

    /// The one integer Number `n` holds (nothing else), within ±2^53.
    fn one_int_point(&self, n: NodeId) -> Option<i64> {
        let x = &self.nodes[n as usize];
        let iv = x.range;
        (x.prim == prim::NUM
            && x.pts.is_empty()
            && !x.frac()
            && iv.lo == iv.hi
            && iv.lo >= -(1i64 << 53)
            && iv.lo <= 1i64 << 53)
            .then_some(iv.lo)
    }

    /// The String constants of `n` (no marks) when every other value is a
    /// primitive that is not a BigInt or a Symbol (no object).
    fn str_consts_prims(&mut self, n: NodeId) -> Option<Vec<Atom>> {
        let x = &self.nodes[n as usize];
        if !x.pts.is_empty()
            || x.prim & prim::STR == 0
            || x.strs < STRS_SET0
            || x.prim & (prim::BIGINT | prim::SYMBOL) != 0
        {
            return None;
        }
        let strs = x.strs;
        // The two tests below, without a copy of the set (no span: `v` is
        // the set itself).
        let class = self.strs_class(strs);
        if class & SET_SPAN == 0
            && (class & SET_ENTRY != 0 || strs & STRS_RUN != 0 && self.str_atoms(strs).len() > 1)
        {
            return None;
        }
        let v = self.flat_atoms(strs);
        // Rule M5b's bound: a set a rule made (`STRS_RUN`) folds only as one
        // constant (rule M5's argument: sets only grow, so a node holds one
        // constant alone during one stretch); a set of several constants
        // folds only when each is a copy of a program literal (finitely
        // many). A value that depends on itself through `+` (`s = s + 1`)
        // holds its own earlier result, a set a rule made, so it ends.
        if strs & STRS_RUN != 0 && v.len() > 1 {
            return None;
        }
        (!v.iter().any(|&a| self.atom_is_mark(a))).then_some(v)
    }

    /// Rule M5b, ECMA-262 13.15.3 ApplyStringOrNumericBinaryOperator
    /// (step 1.c/1.d): a left operand of String constants (beside primitives
    /// that are not Strings, BigInts or Symbols) and a right operand that is
    /// only the integer Number `k` give, as Strings, each constant followed
    /// by Number::toString(k) (6.1.6.1.20: decimal digits, `-` when
    /// negative, "0" for -0); the other primitives with `k` give Numbers.
    /// Finite: one String per constant.
    fn plus_const_num(&mut self, l: NodeId, r: NodeId) -> Option<StrSet> {
        let k = self.one_int_point(r)?;
        let left = self.str_consts_prims(l)?;
        let mut out = Vec::new();
        for a in left {
            let t = format!("{}{k}", self.atoms[a as usize]);
            out.push(self.str_const_atom(&t)?);
        }
        out.sort_unstable();
        out.dedup();
        Some(self.str_set(&out))
    }

    /// Rule M5b with the operands swapped: Number::toString(k) followed by
    /// each constant.
    fn plus_const_num_rev(&mut self, l: NodeId, r: NodeId) -> Option<StrSet> {
        let k = self.one_int_point(l)?;
        let right = self.str_consts_prims(r)?;
        let mut out = Vec::new();
        for a in right {
            let t = format!("{k}{}", self.atoms[a as usize]);
            out.push(self.str_const_atom(&t)?);
        }
        out.sort_unstable();
        out.dedup();
        Some(self.str_set(&out))
    }

    /// Rule M6, ECMA-262 22.1.3.19 `String.prototype.replace(searchValue,
    /// replaceValue)` on a String receiver with a String searchValue (a
    /// primitive has no own @@replace; a program @@replace on
    /// String.prototype is the `sym_call` result beside this) and a String
    /// replaceValue (not callable): the first occurrence of the search
    /// string (StringIndexOf from 0) replaced by GetSubstitution
    /// (22.1.3.19.1 with no captures and namedCaptures undefined: `$$`,
    /// `$&`, `` $` ``, `$'` substitute; every other `$` is itself); no
    /// occurrence gives the receiver. Exact when each operand holds one
    /// ASCII constant (code units are bytes); else any string. `None` while
    /// an operand holds no value yet (its arrival runs the rule again).
    pub(crate) fn replace_strs(
        &mut self,
        recv: NodeId,
        search: NodeId,
        repl: NodeId,
    ) -> Option<StrSet> {
        if [recv, search, repl].iter().any(|&n| {
            let x = &self.nodes[n as usize];
            x.prim == 0 && x.pts.is_empty()
        }) {
            return None;
        }
        // Step 2: a search value of RegExp objects only is their
        // @@replace's call (rule M9, `sym_call`), not this rule's.
        let sx = &self.nodes[search as usize];
        if sx.prim == 0
            && sx
                .pts
                .to_sorted()
                .into_iter()
                .all(|t| self.is_regexp_tok(t))
        {
            return None;
        }
        if self.finite_fallback {
            return Some(STRS_ALL);
        }
        // Step 1 RequireObjectCoercible: an undefined or null receiver
        // throws, it gives no result.
        // Rule R-STR-FINITE (ii): each operand as its finite set of ASCII
        // constants; the result is the replacement of every member triple
        // (22.1.3.19 runs on one receiver, one search string and one
        // replacement at a time), while the product stays within the
        // per-step limit `PLUS_PREFIXES_K`. Negative control `strfinite`:
        // one constant per operand only.
        let set = |m: &Self, n: NodeId, but: u16| match m.str_finite_sabotage {
            false => m.ascii_consts_but(n, but).flatten(),
            true => m
                .one_str_const_but(n, but)
                .map(|a| m.atoms[a as usize].clone())
                .filter(|s| s.is_ascii())
                .map(|s| vec![s]),
        };
        let nullish = prim::UNDEF | prim::NULL;
        let (Some(ss), Some(qs), Some(rs)) = (
            set(self, recv, nullish),
            set(self, search, 0),
            set(self, repl, 0),
        ) else {
            return Some(STRS_TOP);
        };
        if ss.len().saturating_mul(qs.len()).saturating_mul(rs.len()) > PLUS_PREFIXES_K {
            return Some(STRS_TOP);
        }
        let mut atoms: Vec<Atom> = Vec::new();
        for s in &ss {
            for q in &qs {
                for r in &rs {
                    match self.str_const_atom(&replace_first(s, q, r)) {
                        Some(a) if !atoms.contains(&a) => atoms.push(a),
                        Some(_) => {}
                        None => return Some(STRS_TOP),
                    }
                }
            }
        }
        Some(self.str_set(&atoms))
    }

    /// Rule R-SPLIT-CONST, ECMA-262 22.1.3.23 `String.prototype.split(
    /// separator, limit)` on a String receiver S with a String or absent
    /// separator (a primitive has no own @@split; a program @@split on
    /// String.prototype is the `sym_call` result beside this): the elements
    /// of the result Array. Step 8: an undefined separator gives [S]; step
    /// 10: an empty S gives [S] unless the separator is empty too; step 11:
    /// an empty separator gives the code units of S; steps 13-17: the
    /// substrings of S between the occurrences of the separator
    /// (StringIndexOf, searched from the end of the last one). A limit only
    /// truncates that list (steps 6, 9, 11, 15.c), so the pieces without a
    /// limit hold every element with one. Exact when receiver and separator
    /// hold ASCII constants only (code units are bytes): the union over
    /// every (S, separator) pair within the per-step limit
    /// `PLUS_PREFIXES_K`. `None` while an operand holds no value yet (its
    /// arrival runs the rule again), `Some(None)`: any String, as before.
    pub(crate) fn split_strs(&mut self, recv: NodeId, sep: NodeId) -> Option<Option<StrSet>> {
        if self.finite_fallback {
            return Some(None);
        }
        // Step 1 RequireObjectCoercible: an undefined or null receiver
        // throws, it gives no result.
        let ss = self.ascii_consts_but(recv, prim::UNDEF | prim::NULL)?;
        let (qs, undef) = match sep {
            NO_NODE => (Some(Vec::new()), true),
            q => {
                let x = &self.nodes[q as usize];
                let undef = x.prim & prim::UNDEF != 0;
                match x.prim == prim::UNDEF && x.pts.is_empty() {
                    true => (Some(Vec::new()), true),
                    false => (self.ascii_consts_but(q, prim::UNDEF)?, undef),
                }
            }
        };
        let (Some(ss), Some(qs)) = (ss, qs) else {
            return Some(None);
        };
        if ss.len().saturating_mul(qs.len() + 1) > PLUS_PREFIXES_K {
            return Some(None);
        }
        let mut atoms: Vec<Atom> = Vec::new();
        let mut put = |m: &mut Self, p: &str| -> bool {
            match m.str_const_atom(p) {
                Some(a) => {
                    if !atoms.contains(&a) {
                        atoms.push(a);
                    }
                    atoms.len() <= PLUS_PREFIXES_K
                }
                None => false,
            }
        };
        for s in &ss {
            if undef && !put(self, s) {
                return Some(None);
            }
            for q in &qs {
                let ok = match (s.is_empty(), q.is_empty()) {
                    (true, true) => true,
                    (true, false) => put(self, s),
                    (false, true) => (0..s.len()).all(|i| put(self, &s[i..i + 1])),
                    (false, false) => {
                        let mut pieces: Vec<&str> = s.split(q.as_str()).collect();
                        if self.split_const_sabotage {
                            pieces.pop();
                        }
                        pieces.into_iter().all(|p| put(self, p))
                    }
                };
                if !ok {
                    return Some(None);
                }
            }
        }
        // No pair has a piece: the result Array has no element yet.
        if atoms.is_empty() {
            return None;
        }
        Some(Some(self.str_set(&atoms)))
    }

    /// Rule R-STR-FINITE (i). ECMA-262 10.4.3.5 StringGetOwnProperty: an
    /// own property of a String under an integer index `i` is the String of
    /// its one code unit at `i` when `0 <= i < length`, and no property
    /// otherwise (the read then walks its prototype chain,
    /// `str_past_end`). `recv[key]` of a
    /// receiver node whose Strings are a finite set of ASCII constants
    /// (one code unit per byte; any other member reads as any String) and
    /// of a key that is one non-negative integer: `dst` holds the unit of
    /// each member at that index, and what `str_past_end` reads when a member is shorter.
    /// Any other receiver set or key: any one-unit String or `undefined`,
    /// as before the rule. Sets only grow, so a later member or key adds
    /// its units or that general result. The receiver's other values (an
    /// object, another primitive kind) are read by their own rules.
    pub(crate) fn str_at(&mut self, dst: NodeId, recv: NodeId, key: NodeId) {
        if self.nodes[recv as usize].prim & prim::STR == 0 {
            return;
        }
        let Some(i) = self.str_at_index(key) else {
            return;
        };
        let members = match i {
            Some(_) if !self.finite_fallback => self.ascii_str_members(recv),
            _ => None,
        };
        let (Some(i), Some(members)) = (i, members.filter(|m| m.len() <= PLUS_PREFIXES_K)) else {
            self.add_prim(dst, prim::STR);
            self.str_past_end(dst);
            return;
        };
        let mut atoms: Vec<Atom> = Vec::new();
        let mut undef = false;
        for s in &members {
            match s.as_bytes().get(i) {
                None => undef = true,
                Some(&b) => match self.str_const_atom(&char::from(b).to_string()) {
                    Some(a) if !atoms.contains(&a) => atoms.push(a),
                    Some(_) => {}
                    None => {
                        self.add_prim(dst, prim::STR);
                        self.str_past_end(dst);
                        return;
                    }
                },
            }
        }
        if undef {
            self.str_past_end(dst);
        }
        if !atoms.is_empty() {
            let set = self.str_set(&atoms);
            let set = self.generated_strs(set);
            self.add_s(dst, &[], prim::STR, set);
        }
    }

    /// `dst` reads an index a String has no unit at: its prototype chain
    /// (10.1.8.1 OrdinaryGet), which holds a Number key only where the
    /// program stored one; `undefined` otherwise.
    fn str_past_end(&mut self, dst: NodeId) {
        let num = self.atom(crate::model::NUM_KEY);
        self.with_b(|m| crate::builtins::prim_load(m, prim::STR, Key::Named(num), dst));
    }

    /// The index a key node names for `str_at`: `None` while it holds no
    /// Number or BigInt (a String's or an object's key is read under the
    /// general key, `builtins::prim_load`) or a Number whose interval has
    /// not arrived, `Some(None)` when it may be anything but one
    /// non-negative integer (a BigInt, another kind beside the Number, an
    /// object, an interval, a fraction), else that integer. A constant key
    /// (`key_nodes`) is an index when its name is one (7.1.21
    /// CanonicalNumericIndexString, `index_string`).
    fn str_at_index(&self, key: NodeId) -> Option<Option<usize>> {
        if let Some(&a) = self.key_nodes.get(&key) {
            let s = &self.atoms[a as usize];
            return Some(index_string(s).then(|| s.parse::<usize>().ok()).flatten());
        }
        let x = &self.nodes[key as usize];
        if x.prim & (prim::NUM | prim::BIGINT) == 0 {
            return None;
        }
        if x.prim != prim::NUM || !x.pts.is_empty() {
            return Some(None);
        }
        let iv = x.range;
        if iv.is_empty() {
            return None;
        }
        if iv.is_top() || iv.lo != iv.hi || iv.lo < 0 {
            return Some(None);
        }
        Some(usize::try_from(iv.lo).ok())
    }

    /// The String constants of node `n` when its Strings are a finite set
    /// of ASCII constants (code units are bytes only for ASCII); `None`
    /// for any other String set (unknown, a prefix / infix / suffix /
    /// exclusion entry, a constant that is not ASCII). The node's other
    /// values are not looked at.
    fn ascii_str_members(&self, n: NodeId) -> Option<Vec<String>> {
        let x = &self.nodes[n as usize];
        if x.strs < STRS_SET0 {
            return None;
        }
        let mut out = Vec::new();
        for &a in self.str_atoms(x.strs) {
            if let Some(sp) = self.atom_span(a) {
                // R-SUBSTR-SPAN: each member (of an ASCII receiver).
                out.extend(
                    sp.windows()
                        .map(|(f, t)| self.span_text(&sp, f, t).to_string()),
                );
                continue;
            }
            let s = &self.atoms[a as usize];
            if self.atom_is_mark(a) || !s.is_ascii() {
                return None;
            }
            out.push(s.clone());
        }
        Some(out)
    }
}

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
        let mut iv = if num { x.range } else { Iv::EMPTY };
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
        if self.finite_fallback {
            self.add_s(dst, &[], prim::STR, STRS_ALL);
            return;
        }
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

    fn plus_strs_m3(&mut self, l: NodeId, r: NodeId) -> (StrSet, bool) {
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
            // Both read back as exclusion entries (`atom_excl` folds `c`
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
