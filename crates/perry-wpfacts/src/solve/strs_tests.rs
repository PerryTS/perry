use super::*;
use std::cell::Cell;

thread_local! { static CHECKS: Cell<usize> = const { Cell::new(0) }; }
pub(super) fn coverage_check() {
    CHECKS.with(|count| count.set(count.get() + 1));
}
fn reset_checks() {
    CHECKS.with(|count| count.set(0));
}
fn checks() -> usize {
    CHECKS.with(Cell::get)
}

// Denotation oracle: empty and one-character prefixes witness every ASCII
// exclusion difference; non-ASCII prefixes witness the non-singleton language.
fn contains(part: &StringPart, word: &str) -> bool {
    match part {
        Ok(exact) => exact == word,
        Err((excluded, suffix)) => word.strip_suffix(suffix).is_some_and(|prefix| {
            prefix
                .chars()
                .all(|c| !c.is_ascii() || excluded & (1u128 << c as u32) == 0)
        }),
    }
}
fn language_covers(a: &StringPart, b: &StringPart) -> bool {
    match b {
        Ok(word) => contains(a, word),
        Err((_, suffix)) => std::iter::once(String::new())
            .chain((0..128u8).map(|c| (c as char).to_string()))
            .chain(["é".to_string(), "😀".to_string()])
            .map(|prefix| prefix + suffix)
            .all(|word| !contains(b, &word) || contains(a, &word)),
    }
}
fn reference(parts: &[StringPart]) -> Vec<StringPart> {
    parts
        .iter()
        .enumerate()
        .filter(|(i, b)| {
            !parts.iter().enumerate().any(|(j, a)| {
                i != &j && language_covers(a, b) && (j < *i || !language_covers(b, a))
            })
        })
        .map(|(_, part)| part.clone())
        .collect()
}
fn sample_parts() -> Vec<StringPart> {
    vec![
        Ok("".into()),
        Ok("a".into()),
        Ok("é".into()),
        Ok("e\u{301}".into()),
        Err((0, "".into())),
        Err((1 << b'a', "".into())),
        Err((1 << b'b', "a".into())),
        Err(((1 << b'a') | (1 << b'b'), "é".into())),
        Err((0, "😀".into())),
        Ok("a😀".into()),
    ]
}
#[test]
fn coverage_matches_independent_language_oracle() {
    let universe = sample_parts();
    let mut digest = 0xcbf29ce484222325u64;
    for bits in 0..(1usize << universe.len()) {
        let mut parts: Vec<_> = universe
            .iter()
            .enumerate()
            .filter(|(i, _)| bits & (1 << i) != 0)
            .map(|(_, p)| p.clone())
            .collect();
        if bits & 1 != 0 {
            parts.reverse();
        }
        if let Some(part) = parts.first().cloned() {
            parts.push(part);
        }
        let actual = canonical_parts(parts.clone());
        assert_eq!(actual, reference(&parts), "subset {bits}");
        assert_eq!(
            canonical_parts(actual.clone()),
            actual,
            "idempotence {bits}"
        );
        for byte in format!("{actual:?}").bytes() {
            digest = (digest ^ byte as u64).wrapping_mul(0x100000001b3);
        }
    }
    println!("COVERAGE_ORACLE cases=1024 digest={digest:016x}");
}
fn model_node(m: &mut Model, atoms: Vec<Atom>, primitive: u16) -> NodeId {
    let n = m.node_l("coverage-repro");
    let mut atoms = atoms;
    atoms.sort_unstable();
    atoms.dedup();
    let strings = m.str_set(&atoms);
    m.nodes[n as usize].strs = strings;
    m.nodes[n as usize].prim = primitive;
    n
}
fn ranked_case(suffix_count: usize) -> (usize, usize) {
    let mut m = Model::default();
    let chars: Vec<u8> = (b'A'..b'I').collect();
    let mut masks = Vec::new();
    for (i, &a) in chars.iter().enumerate() {
        masks.push(!(1u128 << a));
        for &b in &chars[i + 1..] {
            masks.push(!((1u128 << a) | (1u128 << b)));
        }
    }
    let mut atoms = Vec::new();
    for c in b'A'..b'A' + suffix_count as u8 {
        for &mask in &masks {
            atoms.push(m.excl_atom(mask, &(c as char).to_string()).unwrap());
        }
    }
    let count = atoms.len();
    let right = model_node(&mut m, atoms, prim::STR);
    let left_atom = m.atom("fixed");
    let left = model_node(&mut m, vec![left_atom], prim::STR);
    reset_checks();
    let (result, gated) = m.plus_strs(left, right);
    let work = checks();
    assert!(!gated);
    let result_atoms = m.str_atoms(result);
    assert_eq!(result_atoms.len(), 1);
    let (prefix, excluded, suffix) = m.atom_pfx_excl(result_atoms[0]).unwrap();
    let suffix_mask = (b'A'..b'A' + suffix_count as u8).fold(0u128, |a, b| a | (1u128 << b));
    let alphabet_mask = chars.iter().fold(0u128, |a, &b| a | (1u128 << b));
    assert_eq!(
        (prefix, excluded, suffix),
        ("fixed", !(alphabet_mask | suffix_mask), "")
    );
    println!("COVERAGE_FACTS parts={count} prefix={prefix} excluded={excluded:032x} suffix={suffix:?} checks={work}");
    (count, work)
}
#[test]
fn base64_parts_avoid_quadratic_coverage() {
    let results = [ranked_case(8), ranked_case(16)];
    for (parts, work) in results {
        assert!(
            work <= parts * 8,
            "{parts} parts perform {work} coverage checks"
        );
    }
}
#[test]
fn coverage_preserves_top_empty_and_primitive_duplicate() {
    let mut m = Model::default();
    let empty = m.node_l("empty");
    assert_eq!(m.excl_parts_text(empty), Some((vec![], false)));
    m.nodes[empty as usize].prim = prim::STR;
    m.nodes[empty as usize].strs = STRS_TOP;
    assert_eq!(m.excl_parts_text(empty), None);
    let atom = m.atom("undefined");
    let duplicate = model_node(&mut m, vec![atom], prim::STR | prim::UNDEF);
    assert_eq!(
        m.excl_parts_text(duplicate),
        Some((vec![Ok("undefined".into())], false))
    );
}

#[test]
fn coverage_keeps_unicode_boundaries_and_extreme_masks() {
    let parts = vec![
        Err((u128::MAX, "é".into())),
        Ok("😀é".into()),
        Ok("aé".into()),
        Err((0, "\u{301}".into())),
        Ok("e\u{301}".into()),
        Err((u128::MAX, "".into())),
        Ok("".into()),
    ];
    assert_eq!(canonical_parts(parts.clone()), reference(&parts));
}

fn base64_shape(suffixes: &[u8], alphabet: &[u8], pairs: bool) -> Vec<StringPart> {
    let mut masks = Vec::new();
    for (i, &a) in alphabet.iter().enumerate() {
        masks.push(!(1u128 << a));
        if pairs {
            for &b in &alphabet[i + 1..] {
                masks.push(!((1u128 << a) | (1u128 << b)));
            }
        }
    }
    suffixes
        .iter()
        .flat_map(|&c| {
            masks
                .iter()
                .map(move |&mask| Err((mask, (c as char).to_string())))
        })
        .collect()
}

#[test]
fn observed_base64_dimensions_keep_every_incomparable_pair() {
    let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let parts = base64_shape(alphabet, alphabet, true);
    assert_eq!(parts.len(), 133_120);
    // The two-character allowed alphabets strictly contain the one-character
    // alphabets. Distinct pairs have equal rank and are incomparable; different
    // one-character suffixes cannot cover each other.
    let expected: Vec<_> = parts
        .iter()
        .filter(|p| p.as_ref().err().unwrap().0.count_ones() == 126)
        .cloned()
        .collect();
    reset_checks();
    let actual = canonical_parts(parts);
    let work = checks();
    assert_eq!(actual, expected);
    assert_eq!(actual.len(), 129_024);
    assert!(
        work <= 133_120 * 64,
        "observed shape uses {work} comparisons"
    );
    println!(
        "COVERAGE_REAL_SHAPE parts=133120 kept={} checks={work}",
        actual.len()
    );
}

#[test]
fn fallback_tag_join_settles_without_growing_the_atom_table() {
    let mut m = Model::default();
    m.finite_fallback = true;
    let tag = m.atom("[object Object]");
    let suffix = m.atom("x");
    let left = model_node(&mut m, vec![tag], prim::STR | prim::UNDEF);
    let right = model_node(&mut m, vec![suffix], prim::STR);
    let atoms = m.atoms.len();
    let (first, _) = m.plus_strs(left, right);
    assert!(m.join_strs(left, first));
    let (next, _) = m.plus_strs(left, right);
    assert!(!m.join_strs(left, next));
    assert!(m.strs_can_spell(next, "prototype"));
    assert_eq!(m.atoms.len(), atoms);
}

#[test]
fn fallback_doubling_and_substring_never_materialize_prefixes() {
    use crate::model::Iv;
    let mut m = Model::default();
    m.finite_fallback = true;
    let a = m.atom("a");
    let mut recv = model_node(&mut m, vec![a], prim::STR);
    let atoms = m.atoms.len();
    for _ in 0..32 {
        let (s, _) = m.plus_strs(recv, recv);
        recv = model_node(&mut m, vec![], prim::STR);
        m.nodes[recv as usize].strs = s;
    }
    let start = m.node_l("start");
    let end = m.node_l("end");
    let dst = m.node_l("substring-result");
    for (n, hi) in [(start, 0), (end, 1_i64 << 32)] {
        m.nodes[n as usize].prim = prim::NUM;
        m.nodes[n as usize].range = Iv::int(0, hi);
    }
    m.str_substring(dst, recv, start, end);
    assert_eq!(m.nodes[dst as usize].strs, STRS_ALL);
    assert_eq!(m.atoms.len(), atoms);
}

#[test]
fn fallback_join_keeps_the_spellings_of_both_sides() {
    let mut m = Model::default();
    m.finite_fallback = true;
    let a = m.atom("a");
    let b = m.atom("b");
    let sa = m.str_set(&[a]);
    let sb = m.str_set(&[b]);
    let atoms = m.atoms.len();
    let ab = m.strs_join(sa, sb);
    assert_eq!(m.str_atoms(ab), &[a, b]);
    assert!(!m.strs_can_spell(ab, "prototype"));
    assert_eq!(m.strs_join(ab, sa), ab);
    assert_eq!(m.strs_join(ab, STRS_TOP), STRS_ALL);
    assert_eq!(m.atoms.len(), atoms);
}
fn texts(m: &Model, s: StrSet) -> Vec<String> {
    let mut v: Vec<String> = m
        .str_atoms(s)
        .iter()
        .map(|&a| m.atoms[a as usize].clone())
        .collect();
    v.sort();
    v
}
/// Rule PLUS-NAMED (ECMA-262 13.15.3, 7.1.17): `undefined`, `null` and the
/// booleans beside String constants are their texts; a pair of no String
/// is a Number; a Number part stays open.
#[test]
fn named_primitive_parts_are_their_texts() {
    let mut m = Model::default();
    let (p, a) = (m.atom("$p$"), m.atom("a"));
    let l = model_node(&mut m, vec![p], prim::STR);
    let r = model_node(
        &mut m,
        vec![a],
        prim::STR | prim::UNDEF | prim::NULL | prim::BOOL | prim::SYMBOL,
    );
    let (s, _) = m.plus_strs(l, r);
    assert_eq!(
        texts(&m, s),
        ["$p$a", "$p$false", "$p$null", "$p$true", "$p$undefined"]
    );
    let l2 = model_node(&mut m, vec![a], prim::STR | prim::UNDEF);
    let r2 = model_node(&mut m, vec![], prim::NULL);
    let (s, _) = m.plus_strs(l2, r2);
    assert_eq!(texts(&m, s), ["anull"]);
    // `"" + x` (a template part) gives x's texts, a set a rule made; its
    // texts are literals or the names, so `"$p$" + ("" + x)` folds too.
    let e = m.atom("");
    let empty = model_node(&mut m, vec![e], prim::STR);
    let lit = m.node_l("lit");
    m.str_literals.insert(a, lit);
    let (s, _) = m.plus_strs(empty, r);
    assert_eq!(texts(&m, s), ["a", "false", "null", "true", "undefined"]);
    let v = m.str_atoms(s).to_vec();
    let id = model_node(&mut m, v, prim::STR);
    let run = m.nodes[id as usize].strs | STRS_RUN;
    m.nodes[id as usize].strs = run;
    let (s, _) = m.plus_strs(l, id);
    assert_eq!(
        texts(&m, s),
        ["$p$a", "$p$false", "$p$null", "$p$true", "$p$undefined"]
    );
    // A set a rule made with a text that is no literal (`s = s + x` in a
    // loop) stays rule M3's: no constant grows.
    let au = m.atom("aundefined");
    let grown = model_node(&mut m, vec![a, au], prim::STR);
    let run = m.nodes[grown as usize].strs | STRS_RUN;
    m.nodes[grown as usize].strs = run;
    let u = model_node(&mut m, vec![], prim::UNDEF);
    let (s, _) = m.plus_strs(grown, u);
    assert!(!texts(&m, s).iter().any(|t| t == "aundefinedundefined"));
    let num = model_node(&mut m, vec![a], prim::STR | prim::UNDEF | prim::NUM);
    let (s, _) = m.plus_strs(l, num);
    assert!(texts(&m, s)
        .iter()
        .all(|t| m.atom_is_mark(m.atoms.iter().position(|x| x == t).unwrap() as Atom)));
}

/// The galloping union and the chunked shared-run walk give what a merge
/// step by step gives, on lists that share long runs and on disjoint ones.
#[test]
fn union_and_shared_run_match_the_step_merge() {
    let mut x = 0x2545_f491_4f6c_dd1du64;
    let mut next = |m: u64| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x % m
    };
    for round in 0..2000 {
        let span = 1 + next(if round % 2 == 0 { 40 } else { 400 });
        let mut a: Vec<Atom> = (0..span).filter(|_| next(3) != 0).map(|v| v as Atom).collect();
        let b: Vec<Atom> = (0..span).filter(|_| next(5) == 0).map(|v| v as Atom).collect();
        let mut want: Vec<Atom> = a.iter().chain(&b).copied().collect();
        want.sort_unstable();
        want.dedup();
        let mut got = Vec::new();
        let added = sorted_union_into(&a, &b, &mut got);
        assert_eq!(got, want);
        let hash = |v: &[Atom]| v.iter().fold(0u64, |h, &t| h.wrapping_add(crate::pts::mix(t)));
        assert_eq!(hash(&a).wrapping_add(added), hash(&got));
        let n = common_prefix(&a, &want);
        let step = a.iter().zip(&want).take_while(|(p, q)| p == q).count();
        assert_eq!(n, step);
        a.truncate(next(a.len() as u64 + 1) as usize);
        assert_eq!(
            common_prefix(&a, &want),
            a.iter().zip(&want).take_while(|(p, q)| p == q).count()
        );
    }
}
