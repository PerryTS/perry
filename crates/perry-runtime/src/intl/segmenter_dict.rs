//! Dictionary-based word breaking for `Intl.Segmenter` (granularity "word").
//!
//! UAX #29 alone has no rule for scripts written without spaces: it breaks
//! between every Han / Hiragana character and every Thai grapheme. V8 uses
//! ICU's RuleBasedBreakIterator, whose word rules keep such runs together and
//! then hand each run to a dictionary break engine. This module is a port of
//! those engines from ICU4C 78.2 (`common/dictbe.cpp`), driven the way
//! `RuleBasedBreakIterator::DictionaryCache::populateDictionary`
//! (`common/rbbi_cache.cpp`) drives them:
//!
//! * `CjkBreakEngine` (Han, Hiragana, Katakana; `cjdict.txt`): the NFKC
//!   input is segmented by dynamic programming over the dictionary word
//!   costs, with ICU's Katakana-run heuristic.
//! * The Thai / Lao / Khmer / Burmese engines (`thaidict.txt`, `laodict.txt`,
//!   `khmerdict.txt`, `burmesedict.txt`): ICU's three-word lookahead over
//!   dictionary candidates, resynchronisation at plausible word starts and the
//!   Thai PAIYANNOI / MAIYAMOK suffixes. The Khmer thresholds are Chromium's
//!   (third_party/icu/patches/khmer-dictbe.patch), which Electron ships.
//!
//! Hangul has no dictionary in ICU's data, so (as in ICU) it keeps its rule
//! boundaries. The sorted dictionaries and CJK costs are generated from ICU 78.2.

use super::static_rows::Rows;
use perry_intl_data::full as data;

use icu_properties::CodePointMapData;
use icu_properties::props::{GeneralCategory, GeneralCategoryGroup, LineBreak, Script, WordBreak};

// ---------------------------------------------------------------- properties

fn script(c: char) -> Script {
    CodePointMapData::<Script>::new().get(c)
}

fn word_break(c: char) -> WordBreak {
    CodePointMapData::<WordBreak>::new().get(c)
}

fn complex_context(c: char) -> bool {
    CodePointMapData::<LineBreak>::new().get(c) == LineBreak::ComplexContext
}

fn is_mark(c: char) -> bool {
    GeneralCategoryGroup::Mark.contains(CodePointMapData::<GeneralCategory>::new().get(c))
}

/// ICU word.txt `$KanaKanji = [$Han $Hiragana $Katakana]` (`$Katakana` is
/// `Word_Break=Katakana`).
fn is_kana_kanji(c: char) -> bool {
    let s = script(c);
    s == Script::Han || s == Script::Hiragana || word_break(c) == WordBreak::Katakana
}

fn is_hangul_syllable(c: char) -> bool {
    ('\u{AC00}'..='\u{D7A3}').contains(&c)
}

/// ICU word.txt `$dictionary = [$ComplexContext $KanaKanji $HangulSyllable]`:
/// the characters whose runs the rule-based pass hands to a break engine.
fn is_dictionary_char(c: char) -> bool {
    complex_context(c) || is_kana_kanji(c) || is_hangul_syllable(c)
}

/// The Complex_Context part of ICU's `$ALetterPlus`
/// (`[$ComplexContext-$Extend-$Control]`).
fn is_complex_letter(c: char) -> bool {
    complex_context(c) && word_break(c) != WordBreak::Extend
}

/// Characters a Complex_Context letter chains with under ICU's word rules
/// 5, 9, 10 and 13a/b (`$ALetterPlus`, `$Hebrew_Letter`, `$Numeric`,
/// `$ExtendNumLet`); UAX #29 itself breaks around Complex_Context.
fn joins_complex_letter(c: char) -> bool {
    if is_complex_letter(c) {
        return true;
    }
    let wb = word_break(c);
    (wb == WordBreak::ALetter && !is_kana_kanji(c) && !is_hangul_syllable(c))
        || wb == WordBreak::HebrewLetter
        || wb == WordBreak::Numeric
        || wb == WordBreak::ExtendNumLet
}

/// WB4: the last character of a segment that is not Extend / Format / ZWJ.
fn last_base(segment: &str) -> Option<char> {
    segment
        .chars()
        .rev()
        .find(|&c| {
            let wb = word_break(c);
            wb != WordBreak::Extend && wb != WordBreak::Format && wb != WordBreak::ZWJ
        })
        .or_else(|| segment.chars().next_back())
}

/// Whether ICU's word rules keep the UAX #29 boundary between `left` and
/// `right` closed: `$KanaKanji $KanaKanji` (the chain kept for dictionary
/// segmentation) and Complex_Context letters as `$ALetterPlus`.
fn rules_chain(left: &str, right: &str) -> bool {
    let (Some(l), Some(r)) = (last_base(left), right.chars().next()) else {
        return false;
    };
    (is_kana_kanji(l) && is_kana_kanji(r))
        || (is_complex_letter(l) && joins_complex_letter(r))
        || (joins_complex_letter(l) && is_complex_letter(r))
}

// ---------------------------------------------------------------- dictionaries

/// A break-iterator dictionary: its words in code point order with their
/// values (the CJK word costs; 0 for the valueless SEA word lists).
struct WordDict {
    words: Rows,
    costs: &'static [u8],
}

enum Step {
    /// No dictionary word starts with the text read so far (trie NO_MATCH).
    NoMatch,
    /// Some longer word starts with it, but it is not a word (NO_VALUE).
    Prefix,
    /// It is a word; `longer`: a longer word continues it (INTERMEDIATE_VALUE
    /// vs FINAL_VALUE).
    Word { value: u32, longer: bool },
}

impl WordDict {
    fn step(&self, prefix: &str) -> Step {
        let index = self.words.lower_bound(|word| word < prefix);
        match self.words.get(index) {
            Some(word) if word.starts_with(prefix) => {
                if word == prefix {
                    let longer = self
                        .words
                        .get(index + 1)
                        .is_some_and(|next| next.starts_with(prefix));
                    let value = self
                        .costs
                        .get(index * 4..index * 4 + 4)
                        .map_or(0, |bytes| u32::from_le_bytes(bytes.try_into().unwrap()));
                    Step::Word { value, longer }
                } else {
                    Step::Prefix
                }
            }
            _ => Step::NoMatch,
        }
    }

    /// ICU `DictionaryMatcher::matches` at `text[start..]`: the dictionary
    /// words that prefix the text, shortest first (at most `limit`), as
    /// (length in code points, value), reading at most `max_units` UTF-16
    /// code units. Returns the code points read, ICU's `prefix` out-value
    /// (which counts the character that left the dictionary, too).
    fn matches(
        &self,
        text: &[char],
        start: usize,
        max_units: usize,
        limit: usize,
        out: &mut Vec<(usize, u32)>,
    ) -> usize {
        out.clear();
        let mut prefix = String::new();
        let mut units = 0usize;
        let mut read = 0usize;
        for &c in &text[start..] {
            prefix.push(c);
            units += c.len_utf16();
            read += 1;
            match self.step(&prefix) {
                Step::NoMatch => break,
                Step::Prefix => {}
                Step::Word { value, longer } => {
                    if out.len() < limit {
                        out.push((read, value));
                    }
                    if !longer {
                        break;
                    }
                }
            }
            if units >= max_units {
                break;
            }
        }
        read
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Engine {
    Cjk,
    Thai,
    Lao,
    Khmer,
    Burmese,
}

fn dictionary(engine: Engine) -> &'static WordDict {
    static CJ: WordDict = WordDict {
        words: Rows {
            text: data::CJ,
            offsets: data::CJ_OFFSETS,
        },
        costs: data::CJ_COST,
    };
    static THAI: WordDict = WordDict {
        words: Rows {
            text: data::THAI,
            offsets: data::THAI_OFFSETS,
        },
        costs: &[],
    };
    static KHMER: WordDict = WordDict {
        words: Rows {
            text: data::KHMER,
            offsets: data::KHMER_OFFSETS,
        },
        costs: &[],
    };
    static LAO: WordDict = WordDict {
        words: Rows {
            text: data::LAO,
            offsets: data::LAO_OFFSETS,
        },
        costs: &[],
    };
    static BURMESE: WordDict = WordDict {
        words: Rows {
            text: data::BURMESE,
            offsets: data::BURMESE_OFFSETS,
        },
        costs: &[],
    };
    match engine {
        Engine::Cjk => &CJ,
        Engine::Thai => &THAI,
        Engine::Khmer => &KHMER,
        Engine::Lao => &LAO,
        Engine::Burmese => &BURMESE,
    }
}

impl Engine {
    /// ICULanguageBreakFactory::loadEngineFor: the engine for the script of
    /// the first character of a dictionary run.
    fn for_char(c: char) -> Option<Engine> {
        let s = script(c);
        if s == Script::Thai {
            Some(Engine::Thai)
        } else if s == Script::Lao {
            Some(Engine::Lao)
        } else if s == Script::Khmer {
            Some(Engine::Khmer)
        } else if s == Script::Myanmar {
            Some(Engine::Burmese)
        } else if s == Script::Han || s == Script::Hiragana || s == Script::Katakana {
            Some(Engine::Cjk)
        } else {
            None
        }
    }

    fn sea_script(self) -> Script {
        match self {
            Engine::Thai => Script::Thai,
            Engine::Lao => Script::Lao,
            Engine::Khmer => Script::Khmer,
            Engine::Burmese => Script::Myanmar,
            Engine::Cjk => unreachable!("the CJK engine has no SEA script"),
        }
    }

    /// The engine's character set (`DictionaryBreakEngine::fSet`).
    fn handles(self, c: char) -> bool {
        match self {
            // [[:Han:][:Hiragana:][:Katakana:]ーｰﾞﾟ]
            Engine::Cjk => {
                let s = script(c);
                s == Script::Han
                    || s == Script::Hiragana
                    || s == Script::Katakana
                    || matches!(c, '\u{30FC}' | '\u{FF70}' | '\u{FF9E}' | '\u{FF9F}')
            }
            // [[:<script>:]&[:LineBreak=SA:]]
            sea => script(c) == sea.sea_script() && complex_context(c),
        }
    }
}

// ---------------------------------------------------------------- CJK engine

const CJK_MAX_WORD_SIZE: usize = 20;
const MAX_SNLP: u32 = 255;
const MAX_KATAKANA_LENGTH: usize = 8;
const MAX_KATAKANA_GROUP_LENGTH: usize = 20;

fn katakana_cost(length: usize) -> u32 {
    const COST: [u32; MAX_KATAKANA_LENGTH + 1] = [8192, 984, 408, 240, 204, 252, 300, 372, 480];
    if length > MAX_KATAKANA_LENGTH {
        8192
    } else {
        COST[length]
    }
}

fn is_katakana(c: char) -> bool {
    let v = c as u32;
    (0x30A1..=0x30FE).contains(&v) && v != 0x30FB || (0xFF66..=0xFF9F).contains(&v)
}

/// Normalizer2::hasBoundaryBefore for NFKC over the CJK engine's characters
/// (Han, kana, U+30FC, U+FF70, U+FF9E, U+FF9F): a boundary unless the
/// compatibility decomposition starts with a combining mark (the halfwidth
/// voiced sound marks decompose to U+3099 / U+309A).
fn nfkc_boundary_before(c: char) -> bool {
    let mut first = None;
    unicode_normalization::char::decompose_compatible(c, |d| {
        if first.is_none() {
            first = Some(d);
        }
    });
    first.is_none_or(|d| unicode_normalization::char::canonical_combining_class(d) == 0)
}

/// The run NFKC-normalized as CjkBreakEngine does, with the map from each
/// normalized code point (and the end) to its index in `run`; `None` when the
/// run is already NFKC (the identity map).
fn nfkc_with_map(run: &[char]) -> Option<(Vec<char>, Vec<usize>)> {
    use unicode_normalization::UnicodeNormalization;
    let text: String = run.iter().collect();
    if unicode_normalization::is_nfkc(&text) {
        return None;
    }
    let mut chars = Vec::with_capacity(run.len());
    let mut map = Vec::with_capacity(run.len() + 1);
    let mut i = 0;
    while i < run.len() {
        let fragment_start = i;
        let mut fragment = String::new();
        fragment.push(run[i]);
        i += 1;
        while i < run.len() && !nfkc_boundary_before(run[i]) {
            fragment.push(run[i]);
            i += 1;
        }
        for c in fragment.nfkc() {
            chars.push(c);
            map.push(fragment_start);
        }
    }
    map.push(run.len());
    Some((chars, map))
}

/// CjkBreakEngine::divideUpDictionaryRange (word breaking, not phrase
/// breaking): pushes the breaks strictly inside `run` (indices into `run`).
fn divide_cjk(run: &[char], out: &mut Vec<usize>) {
    if run.is_empty() {
        return;
    }
    let normalized = nfkc_with_map(run);
    let (chars, map): (&[char], Option<&[usize]>) = match &normalized {
        Some((chars, map)) => (chars, Some(map)),
        None => (run, None),
    };
    let n = chars.len();
    let dict = dictionary(Engine::Cjk);
    let mut best = vec![u32::MAX; n + 1];
    best[0] = 0;
    let mut prev = vec![usize::MAX; n + 1];
    let mut found: Vec<(usize, u32)> = Vec::new();
    let mut is_prev_katakana = false;
    for i in 0..n {
        if best[i] == u32::MAX {
            continue;
        }
        dict.matches(chars, i, CJK_MAX_WORD_SIZE, n, &mut found);
        // No single-character word here: treat the character as a word of
        // the highest cost. (ICU exempts Hangul, which this engine never sees.)
        if found.first().is_none_or(|&(length, _)| length != 1) {
            found.push((1, MAX_SNLP));
        }
        for &(length, value) in &found {
            let snlp = best[i].wrapping_add(value);
            if snlp < best[i + length] {
                best[i + length] = snlp;
                prev[i + length] = i;
            }
        }
        // Katakana: a whole run is a candidate word with a length-based cost.
        let katakana = is_katakana(chars[i]);
        if !is_prev_katakana && katakana {
            let mut j = i + 1;
            let mut run_length = 1;
            while j < n && run_length < MAX_KATAKANA_GROUP_LENGTH && is_katakana(chars[j]) {
                j += 1;
                run_length += 1;
            }
            if run_length < MAX_KATAKANA_GROUP_LENGTH {
                let snlp = best[i].wrapping_add(katakana_cost(run_length));
                if snlp < best[i + run_length] {
                    best[i + run_length] = snlp;
                    prev[i + run_length] = i;
                }
            }
        }
        is_prev_katakana = katakana;
    }

    let mut boundaries = Vec::new();
    if best[n] == u32::MAX {
        boundaries.push(n);
    } else {
        let mut i = n;
        while i > 0 {
            boundaries.push(i);
            i = prev[i];
        }
    }
    let mut previous: Option<usize> = None;
    let start = out.len();
    for &position in boundaries.iter().rev() {
        let original = map.map_or(position, |map| map[position]);
        if previous.is_none_or(|p| original > p) {
            // (A normalization expansion can map two boundaries to one
            // original index; ICU keeps the first.)
            if original != 0 {
                out.push(original);
            }
        }
        previous = Some(original);
    }
    if out.len() > start && out.last() == Some(&run.len()) {
        out.pop();
    }
}

// ---------------------------------------------------------------- SEA engines

const POSSIBLE_WORD_LIST_MAX: usize = 20;
const LOOKAHEAD: usize = 3;
const MIN_WORD_SPAN: usize = 4;
const THAI_PAIYANNOI: char = '\u{0E2F}';
const THAI_MAIYAMOK: char = '\u{0E46}';

/// ICU's PossibleWord: the dictionary candidates at one text position.
#[derive(Default)]
struct PossibleWord {
    count: usize,
    prefix: usize,
    offset: Option<usize>,
    mark: usize,
    current: isize,
    lengths: Vec<usize>,
}

impl PossibleWord {
    fn candidates(
        &mut self,
        text: &[char],
        dict: &WordDict,
        range_end: usize,
        pos: &mut usize,
    ) -> usize {
        let start = *pos;
        if self.offset != Some(start) {
            self.offset = Some(start);
            let mut found = Vec::new();
            self.prefix = dict.matches(
                &text[..range_end],
                start,
                range_end - start,
                POSSIBLE_WORD_LIST_MAX,
                &mut found,
            );
            self.lengths = found.into_iter().map(|(length, _)| length).collect();
            self.count = self.lengths.len();
        }
        *pos = if self.count > 0 {
            start + self.lengths[self.count - 1]
        } else {
            start
        };
        self.current = self.count as isize - 1;
        self.mark = self.current.max(0) as usize;
        self.count
    }

    fn accept_marked(&self, pos: &mut usize) -> usize {
        let length = self.lengths[self.mark];
        *pos = self
            .offset
            .expect("accepted a candidate without candidates")
            + length;
        length
    }

    fn back_up(&mut self, pos: &mut usize) -> bool {
        if self.current > 0 {
            self.current -= 1;
            *pos = self.offset.expect("backed up without candidates")
                + self.lengths[self.current as usize];
            true
        } else {
            false
        }
    }

    fn mark_current(&mut self) {
        self.mark = self.current.max(0) as usize;
    }

    fn marked_length(&self) -> usize {
        self.lengths[self.mark]
    }
}

struct SeaParams {
    root_combine_threshold: usize,
    prefix_combine_threshold: usize,
    /// Thai checks the span by moving four code points (a run of exactly four
    /// is not divided); Lao / Khmer / Burmese compare the length (`< 4`).
    span_inclusive: bool,
    suffixes: bool,
}

impl Engine {
    fn sea_params(self) -> SeaParams {
        match self {
            Engine::Thai => SeaParams {
                root_combine_threshold: 3,
                prefix_combine_threshold: 3,
                span_inclusive: true,
                suffixes: true,
            },
            Engine::Khmer => SeaParams {
                root_combine_threshold: 10,
                prefix_combine_threshold: 5,
                span_inclusive: false,
                suffixes: false,
            },
            Engine::Lao | Engine::Burmese => SeaParams {
                root_combine_threshold: 3,
                prefix_combine_threshold: 3,
                span_inclusive: false,
                suffixes: false,
            },
            Engine::Cjk => unreachable!("the CJK engine has no SEA parameters"),
        }
    }

    /// `fMarkSet`: the engine's combining marks, plus U+0020.
    fn sea_mark(self, c: char) -> bool {
        c == ' ' || (self.handles(c) && is_mark(c))
    }

    /// `fEndWordSet`: characters that can end a word.
    fn sea_end_word(self, c: char) -> bool {
        let v = c as u32;
        self.handles(c)
            && match self {
                Engine::Thai => v != 0x0E31 && !(0x0E40..=0x0E44).contains(&v),
                Engine::Lao => !(0x0EC0..=0x0EC4).contains(&v),
                Engine::Khmer => v != 0x17D2,
                _ => true,
            }
    }

    /// `fBeginWordSet`: characters that can begin a word.
    fn sea_begin_word(self, c: char) -> bool {
        let v = c as u32;
        match self {
            Engine::Thai => (0x0E01..=0x0E2E).contains(&v) || (0x0E40..=0x0E44).contains(&v),
            Engine::Lao => {
                (0x0E81..=0x0EAE).contains(&v)
                    || (0x0EDC..=0x0EDD).contains(&v)
                    || (0x0EC0..=0x0EC4).contains(&v)
            }
            Engine::Khmer => (0x1780..=0x17B3).contains(&v),
            Engine::Burmese => ('\u{1000}'..='\u{102A}').contains(&c),
            Engine::Cjk => false,
        }
    }
}

fn is_thai_suffix(c: char) -> bool {
    c == THAI_PAIYANNOI || c == THAI_MAIYAMOK
}

/// Thai/Lao/Khmer/BurmeseBreakEngine::divideUpDictionaryRange over the whole
/// `text` (one run of the engine's characters): pushes the word ends strictly
/// inside the run. The SEA sets are all in the BMP, so code points and UTF-16
/// code units coincide, as ICU's mixed use of both assumes.
fn divide_sea(engine: Engine, text: &[char], out: &mut Vec<usize>) {
    let p = engine.sea_params();
    let range_end = text.len();
    if range_end < MIN_WORD_SPAN || (p.span_inclusive && range_end == MIN_WORD_SPAN) {
        return; // Not enough characters for two words.
    }
    let dict = dictionary(engine);
    let mut words: [PossibleWord; LOOKAHEAD] = Default::default();
    let mut words_found = 0usize;
    let mut pos = 0usize;
    let mut breaks: Vec<usize> = Vec::new();
    while pos < range_end {
        let current = pos;
        let mut cp_length = 0usize;
        let mut cu_length = 0usize;
        let w0 = words_found % LOOKAHEAD;
        let candidates = words[w0].candidates(text, dict, range_end, &mut pos);
        if candidates == 1 {
            cu_length = words[w0].accept_marked(&mut pos);
            cp_length = words[w0].marked_length();
            words_found += 1;
        } else if candidates > 1 {
            // See which candidate takes us forward the most words.
            let w1 = (words_found + 1) % LOOKAHEAD;
            let w2 = (words_found + 2) % LOOKAHEAD;
            'found_best: {
                if pos >= range_end {
                    break 'found_best;
                }
                loop {
                    if words[w1].candidates(text, dict, range_end, &mut pos) > 0 {
                        // Followed by another dictionary word.
                        words[w0].mark_current();
                        if pos >= range_end {
                            break 'found_best;
                        }
                        loop {
                            if words[w2].candidates(text, dict, range_end, &mut pos) > 0 {
                                words[w0].mark_current();
                                break 'found_best;
                            }
                            if !words[w1].back_up(&mut pos) {
                                break;
                            }
                        }
                    }
                    if !words[w0].back_up(&mut pos) {
                        break;
                    }
                }
            }
            cu_length = words[w0].accept_marked(&mut pos);
            cp_length = words[w0].marked_length();
            words_found += 1;
        }

        // A following non-word is combined with the word just found when
        // that word is short and the non-word shares little with a word.
        if pos < range_end && cp_length < p.root_combine_threshold {
            let wn = words_found % LOOKAHEAD;
            if words[wn].candidates(text, dict, range_end, &mut pos) == 0
                && (cu_length == 0 || words[wn].prefix < p.prefix_combine_threshold)
            {
                // Look for a plausible word boundary.
                let mut remaining = range_end as isize - (current + cu_length) as isize;
                let mut chars = 0usize;
                loop {
                    let pc = text[pos];
                    pos += 1;
                    chars += 1;
                    remaining -= 1;
                    if remaining <= 0 {
                        break;
                    }
                    let uc = text[pos];
                    if engine.sea_end_word(pc) && engine.sea_begin_word(uc) {
                        let next = (words_found + 1) % LOOKAHEAD;
                        let found = words[next].candidates(text, dict, range_end, &mut pos);
                        pos = current + cu_length + chars;
                        if found > 0 {
                            break;
                        }
                    }
                }
                if cu_length == 0 {
                    words_found += 1;
                }
                cu_length += chars;
            } else {
                pos = current + cu_length;
            }
        }

        // Never stop before a combining mark.
        while pos < range_end && engine.sea_mark(text[pos]) {
            pos += 1;
            cu_length += 1;
        }

        // Thai suffixes, when no dictionary word follows.
        if p.suffixes && pos < range_end && cu_length > 0 {
            let wn = words_found % LOOKAHEAD;
            if words[wn].candidates(text, dict, range_end, &mut pos) == 0
                && is_thai_suffix(text[pos])
            {
                let mut uc = Some(text[pos]);
                if uc == Some(THAI_PAIYANNOI) {
                    if !is_thai_suffix(text[pos - 1]) {
                        // Add PAIYANNOI to the word.
                        pos += 1;
                        cu_length += 1;
                        uc = text.get(pos).copied();
                    }
                }
                if uc == Some(THAI_MAIYAMOK) && text[pos - 1] != THAI_MAIYAMOK {
                    // Add MAIYAMOK to the word.
                    pos += 1;
                    cu_length += 1;
                }
            } else {
                pos = current + cu_length;
            }
        }

        if cu_length > 0 {
            breaks.push(current + cu_length);
        }
    }
    // No break for the end of the range.
    if breaks.last().is_some_and(|&b| b >= range_end) {
        breaks.pop();
    }
    out.extend(breaks);
}

// ---------------------------------------------------------------- driver

/// RuleBasedBreakIterator::DictionaryCache::populateDictionary over one rule
/// segment: the breaks the engines find in its dictionary runs (indices into
/// `segment`, strictly inside it, ascending).
fn dictionary_breaks(segment: &[char]) -> Vec<usize> {
    let mut breaks = Vec::new();
    let mut i = 0;
    while i < segment.len() {
        if !is_dictionary_char(segment[i]) {
            i += 1;
            continue;
        }
        // Dictionary characters without an engine (Hangul, Complex_Context
        // scripts without a dictionary) go to ICU's UnhandledEngine: no breaks.
        let Some(engine) = Engine::for_char(segment[i]) else {
            i += 1;
            continue;
        };
        let start = i;
        let mut end = i;
        while end < segment.len() && engine.handles(segment[end]) {
            end += 1;
        }
        if end == start {
            i += 1;
            continue;
        }
        let mut local = Vec::new();
        match engine {
            Engine::Cjk => divide_cjk(&segment[start..end], &mut local),
            sea => divide_sea(sea, &segment[start..end], &mut local),
        }
        for b in local {
            let b = start + b;
            if b > breaks.last().copied().unwrap_or(0) && b < segment.len() {
                breaks.push(b);
            }
        }
        i = end;
    }
    breaks
}

/// Refines UAX #29 word segments of `input` the way V8's ICU word break
/// iterator does: the segments ICU's rules keep together are joined, and
/// each joined segment with dictionary characters is divided by the
/// dictionary engines (kept whole when they find no break).
pub(super) fn refine_word_bounds<'a>(input: &'a str, segments: Vec<&'a str>) -> Vec<&'a str> {
    if !input.chars().any(is_dictionary_char) {
        return segments;
    }
    let mut out = Vec::with_capacity(segments.len());
    let mut offset = 0usize;
    let mut i = 0;
    while i < segments.len() {
        let group_start = offset;
        let mut group_end = offset + segments[i].len();
        let mut j = i;
        while j + 1 < segments.len() && rules_chain(segments[j], segments[j + 1]) {
            j += 1;
            group_end += segments[j].len();
        }
        let group = &input[group_start..group_end];
        if group.chars().any(is_dictionary_char) {
            let chars: Vec<char> = group.chars().collect();
            let breaks = dictionary_breaks(&chars);
            if breaks.is_empty() {
                out.push(group);
            } else {
                let byte_at: Vec<usize> = group
                    .char_indices()
                    .map(|(b, _)| b)
                    .chain(std::iter::once(group.len()))
                    .collect();
                let mut last = 0;
                for b in breaks {
                    out.push(&group[byte_at[last]..byte_at[b]]);
                    last = b;
                }
                out.push(&group[byte_at[last]..]);
            }
        } else {
            out.extend_from_slice(&segments[i..=j]);
        }
        offset = group_end;
        i = j + 1;
    }
    out
}

/// Segments observed in Electron 44 (V8 + ICU 78.2) for the same inputs
/// (the intl-full fixture's Segmenter lines, #26).
#[cfg(test)]
mod tests {
    use super::*;
    use unicode_segmentation::UnicodeSegmentation;

    fn words(input: &str) -> Vec<&str> {
        refine_word_bounds(input, input.split_word_bounds().collect())
    }

    #[test]
    fn dictionaries_parse() {
        for (engine, min_words) in [
            (Engine::Cjk, 300_000),
            (Engine::Thai, 20_000),
            (Engine::Lao, 10_000),
            (Engine::Khmer, 10_000),
            (Engine::Burmese, 30_000),
        ] {
            let dict = dictionary(engine);
            assert!(
                dict.words.len() >= min_words,
                "{engine:?}: {} words",
                dict.words.len()
            );
            assert!(
                (1..dict.words.len()).all(|i| dict.words.get(i - 1) < dict.words.get(i)),
                "{engine:?}: sorted, no duplicates"
            );
        }
        // Chromium's cjdict.patch lines use spaces, not a tab, before the cost.
        assert!(matches!(
            dictionary(Engine::Cjk).step("七国集团"),
            Step::Word { value: 126, .. }
        ));
        assert!(matches!(
            dictionary(Engine::Thai).step("สวัสดี"),
            Step::Word { value: 0, .. }
        ));
    }

    #[test]
    fn segmenter_word_dictionary_matches_electron() {
        assert_eq!(
            words("你好世界，今天天气很好。"),
            ["你好", "世界", "，", "今天", "天气", "很好", "。"]
        );
        assert_eq!(
            words("今日は良い天気です。東京へ行きます"),
            [
                "今日", "は", "良い", "天気", "です", "。", "東京", "へ", "行き", "ます"
            ]
        );
        assert_eq!(
            words("สวัสดีครับ ยินดีต้อนรับ"),
            ["สวัสดี", "ครับ", " ", "ยินดี", "ต้อนรับ"]
        );
    }

    #[test]
    fn segmenter_word_without_dictionary_chars_keeps_uax29() {
        assert_eq!(
            words("Hello, world! It's 3.14."),
            [
                "Hello", ",", " ", "world", "!", " ", "It's", " ", "3.14", "."
            ]
        );
        // Hangul has no ICU dictionary: rule boundaries only.
        assert_eq!(words("안녕하세요 세계"), ["안녕하세요", " ", "세계"]);
    }

    #[test]
    fn segmenter_word_short_runs_stay_whole() {
        // One Han character, and a Thai run too short for two words.
        assert_eq!(words("猫"), ["猫"]);
        assert_eq!(words("ดี"), ["ดี"]);
    }
}
