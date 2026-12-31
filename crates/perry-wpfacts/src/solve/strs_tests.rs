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
    let (result, gated) = m.plus_strs(left, right, [false; 2]);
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
    println!(
        "COVERAGE_FACTS parts={count} prefix={prefix} excluded={excluded:032x} suffix={suffix:?} checks={work}"
    );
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
fn joining_constants_preserves_spelling_without_interning_more_atoms() {
    let mut m = Model::default();
    let a = m.atom("a");
    let b = m.atom("b");
    let sa = m.str_set(&[a]);
    let sb = m.str_set(&[b]);
    let atoms = m.atoms.len();
    let ab = m.strs_join(sa, sb);
    assert_eq!(m.str_atoms(ab), &[a, b]);
    assert!(!m.strs_can_spell(ab, "prototype"));
    assert_eq!(m.strs_join(ab, sa), ab);
    assert_eq!(m.strs_join(ab, STRS_TOP), STRS_TOP);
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
    let (s, _) = m.plus_strs(l, r, [false; 2]);
    assert_eq!(
        texts(&m, s),
        ["$p$a", "$p$false", "$p$null", "$p$true", "$p$undefined"]
    );
    let l2 = model_node(&mut m, vec![a], prim::STR | prim::UNDEF);
    let r2 = model_node(&mut m, vec![], prim::NULL);
    let (s, _) = m.plus_strs(l2, r2, [false; 2]);
    assert_eq!(texts(&m, s), ["anull"]);
    // `"" + x` (a template part) gives x's texts, a set a rule made; its
    // texts are literals or the names, so `"$p$" + ("" + x)` folds too.
    let e = m.atom("");
    let empty = model_node(&mut m, vec![e], prim::STR);
    let lit = m.node_l("lit");
    m.str_literals.insert(a, lit);
    let (s, _) = m.plus_strs(empty, r, [false; 2]);
    assert_eq!(texts(&m, s), ["a", "false", "null", "true", "undefined"]);
    let v = m.str_atoms(s).to_vec();
    let id = model_node(&mut m, v, prim::STR);
    let run = m.nodes[id as usize].strs | STRS_RUN;
    m.nodes[id as usize].strs = run;
    let (s, _) = m.plus_strs(l, id, [false; 2]);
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
    let (s, _) = m.plus_strs(grown, u, [false; 2]);
    assert!(!texts(&m, s).iter().any(|t| t == "aundefinedundefined"));
    let num = model_node(&mut m, vec![a], prim::STR | prim::UNDEF | prim::NUM);
    let (s, _) = m.plus_strs(l, num, [false; 2]);
    // Rule R-SUM-CONST-PART: a constant part gives its concatenation, the
    // Number part keeps an entry of its own, which may hold `$p$a` too (the
    // letters of "NaN").
    let all = texts(&m, s);
    let (open, consts): (Vec<&String>, Vec<&String>) = all
        .iter()
        .partition(|&t| m.atom_is_mark(m.atoms.iter().position(|x| x == t).unwrap() as Atom));
    assert_eq!(consts, ["$p$undefined"], "{all:?}");
    assert!(!open.is_empty(), "{all:?}");
    for t in ["$p$a", "$p$7", "$p$undefined"] {
        assert!(m.strs_can_spell(s, t), "{t} {all:?}");
    }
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
        let mut a: Vec<Atom> = (0..span)
            .filter(|_| next(3) != 0)
            .map(|v| v as Atom)
            .collect();
        let b: Vec<Atom> = (0..span)
            .filter(|_| next(5) == 0)
            .map(|v| v as Atom)
            .collect();
        let mut want: Vec<Atom> = a.iter().chain(&b).copied().collect();
        want.sort_unstable();
        want.dedup();
        let mut got = Vec::new();
        let added = sorted_union_into(&a, &b, &mut got);
        assert_eq!(got, want);
        let hash = |v: &[Atom]| {
            v.iter()
                .fold(0u64, |h, &t| h.wrapping_add(crate::pts::mix(t)))
        };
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

/// R-SUBSTR-SPAN oracle: for every receiver, operand interval pair and
/// `undefined` mix, the span set KEY2b makes stands for exactly the
/// substrings one per pair (ECMA-262 22.1.3.25 clamp and swap), and each
/// reader answers on the span as on the listed set (`flat_strs`).
#[test]
fn substring_span_is_the_listed_set_for_every_reader() {
    use crate::model::Iv;
    let recvs = ["ab%o#c", "x.y:z", "q@@__perry_z", "Ab_$-9", ""];
    let ivs: Vec<Option<(i64, i64)>> = vec![
        None,
        Some((-3, -1)),
        Some((1, 1)),
        Some((0, 2)),
        Some((1, 3)),
        Some((-2, 9)),
    ];
    let set = |v: &mut Vec<String>| {
        v.sort();
        v.dedup();
    };
    let mut cases = 0;
    for r in recvs {
        for &ia in &ivs {
            for &ib in &ivs {
                for (ua, ub) in [(false, false), (true, false), (false, true), (true, true)] {
                    if (ia.is_none() && !ua) || (ib.is_none() && !ub) {
                        continue;
                    }
                    let mut m = Model::default();
                    let ra = m.atom(r);
                    let recv = model_node(&mut m, vec![ra], prim::STR);
                    let len = r.len() as i64;
                    let mk =
                        |m: &mut Model, iv: Option<(i64, i64)>, u: bool, name: &'static str| {
                            let n = m.node_l(name);
                            let mut p = 0;
                            if let Some((lo, hi)) = iv {
                                p |= prim::NUM;
                                m.nodes[n as usize].set_range(Iv::int(lo, hi));
                            }
                            if u {
                                p |= prim::UNDEF;
                            }
                            m.nodes[n as usize].prim = p;
                            n
                        };
                    let start = mk(&mut m, ia, ua, "start");
                    let end = mk(&mut m, ib, ub, "end");
                    // The listed set, one substring per pair.
                    let vals = |iv: Option<(i64, i64)>, u: bool, d: i64| {
                        let mut v: Vec<i64> = Vec::new();
                        if u {
                            v.push(d);
                        }
                        if let Some((lo, hi)) = iv {
                            v.extend(lo.clamp(0, len)..=hi.clamp(0, len));
                        }
                        v
                    };
                    let mut want = Vec::new();
                    let mut top = false;
                    for x in vals(ia, ua, 0) {
                        for y in vals(ib, ub, len) {
                            let t = &r[x.min(y) as usize..x.max(y) as usize];
                            if perry_hir::realm_manifest::representable_string_literal(t) {
                                want.push(t.to_string());
                            } else {
                                top = true;
                            }
                        }
                    }
                    set(&mut want);
                    let dst = m.node_l("substring-result");
                    m.str_substring(dst, recv, start, end);
                    let got = m.nodes[dst as usize].strs;
                    cases += 1;
                    if top {
                        assert_eq!(got, STRS_ALL, "{r:?} {ia:?}/{ua} {ib:?}/{ub}");
                        continue;
                    }
                    let flat = m.flat_strs(got);
                    assert_eq!(texts(&m, flat), want, "{r:?} {ia:?}/{ua} {ib:?}/{ub}");
                    assert_eq!(flat & STRS_RUN, got & STRS_RUN);
                    let fl = model_node(&mut m, vec![], prim::STR);
                    m.nodes[fl as usize].strs = flat;
                    // Membership and containment.
                    let mut probes: Vec<String> = Vec::new();
                    for i in 0..=r.len() {
                        for j in i..=r.len() {
                            probes.push(r[i..j].to_string());
                        }
                    }
                    probes.extend(["zz", "prototype", "%", "%o", "."].map(String::from));
                    for p in &probes {
                        assert_eq!(
                            m.strs_can_spell(got, p),
                            want.contains(p),
                            "{r:?} spell {p:?}"
                        );
                    }
                    let (s1, s2) = (m.suffix_strs(dst), m.suffix_strs(fl));
                    assert_eq!(s1.is_none(), s2.is_none(), "{r:?} M4");
                    if let (Some(s1), Some(s2)) = (s1, s2) {
                        for p in &probes {
                            let q = format!("Q{p}");
                            assert_eq!(
                                m.strs_can_spell(s1, &q),
                                m.strs_can_spell(s2, &q),
                                "{r:?} M4 {q:?}"
                            );
                        }
                    }
                    assert_eq!(m.may_hold_percent(dst), m.may_hold_percent(fl), "{r:?} %");
                    assert_eq!(m.may_hold_pct_o(dst), m.may_hold_pct_o(fl), "{r:?} %o");
                    assert_eq!(m.strs_any(got), m.strs_any(flat));
                    assert_eq!(m.const_str_key(dst), m.const_str_key(fl));
                    // K7, the case maps and `+` give the same set.
                    let (k1, k2) = (m.infix_strs(dst), m.infix_strs(fl));
                    assert_eq!(k1, k2, "{r:?} {ia:?}/{ua} {ib:?}/{ub} K7");
                    for upper in [false, true] {
                        let c1 = m.case_map_strs(dst, upper);
                        let c2 = m.case_map_strs(fl, upper);
                        let (c1, c2) = (m.flat_strs(c1), m.flat_strs(c2));
                        assert_eq!(texts(&m, c1), texts(&m, c2), "{r:?} case {upper}");
                    }
                    let k = m.atom("k");
                    let kn = model_node(&mut m, vec![k], prim::STR);
                    for (l, rr, l2, r2) in
                        [(dst, kn, fl, kn), (kn, dst, kn, fl), (dst, dst, fl, fl)]
                    {
                        let (p1, g1) = m.plus_strs(l, rr, [false; 2]);
                        let (p2, g2) = m.plus_strs(l2, r2, [false; 2]);
                        let (p1, p2) = (m.flat_strs(p1), m.flat_strs(p2));
                        assert_eq!(g1, g2);
                        if p1 < STRS_SET0 || p2 < STRS_SET0 {
                            assert_eq!(p1, p2, "{r:?} plus");
                        } else {
                            assert_eq!(texts(&m, p1), texts(&m, p2), "{r:?} plus");
                        }
                    }
                }
            }
        }
    }
    assert!(cases > 300, "{cases}");
}

/// The 4-line AWFY fixture's step: a counter start over a long constant
/// gives one span, no listed substring.
#[test]
fn substring_of_a_long_constant_by_a_counter_is_one_entry() {
    use crate::model::Iv;
    let mut m = Model::default();
    let long = "{\"ab\":[1,\"x\"],\"c\":true}".repeat(1000);
    let ra = m.atom(&long);
    let recv = model_node(&mut m, vec![ra], prim::STR);
    let (start, end) = (m.node_l("start"), m.node_l("end"));
    for (n, lo) in [(start, -1), (end, 0)] {
        m.nodes[n as usize].prim = prim::NUM;
        m.nodes[n as usize].set_range(Iv::int(lo, 1_i64 << 40));
    }
    let atoms = m.atoms.len();
    let dst = m.node_l("substring-result");
    m.str_substring(dst, recv, start, end);
    let got = m.nodes[dst as usize].strs;
    assert_eq!(m.str_atoms(got).len(), 1);
    assert_eq!(m.atoms.len(), atoms + 1);
    assert!(m.strs_can_spell(got, "\"x\""));
    assert!(!m.strs_can_spell(got, "\"y\""));
}

// Rule R-PFX-COMMON-HEAD: the product `left + ':'` of more than
// `PLUS_PREFIXES_K` left entries. `heads[i % heads.len()]` is the prefix of
// entry i; entry 0 has no suffix, the others a two-digit one, X free of
// every ASCII character. Returns the result entries as
// (known prefix, PREFIX-AND-FREE parts, exclusion parts, key shape).
type HeadEntry = (
    Option<String>,
    Option<(String, u128, String)>,
    Option<(u128, String)>,
    KeyShapeId,
);
fn head_product(m: &mut Model, heads: &[&str], extra: &[Atom]) -> Vec<HeadEntry> {
    let mut atoms = extra.to_vec();
    for i in 0..=PLUS_PREFIXES_K {
        let suffix = if i == 0 {
            String::new()
        } else {
            format!("{:02x}", i - 1)
        };
        atoms.push(m.pfx_excl_atom(heads[i % heads.len()], !0, &suffix));
    }
    let left = model_node(m, atoms, prim::STR);
    assert!(m.str_atoms(m.nodes[left as usize].strs).len() > PLUS_PREFIXES_K);
    let colon = m.atom(":");
    let right = model_node(m, vec![colon], prim::STR);
    let (result, gated) = m.plus_strs(left, right, [false; 2]);
    assert!(!gated);
    assert!(result >= STRS_SET0 && result != STRS_TOP);
    let atoms = m.str_atoms(result).to_vec();
    atoms
        .into_iter()
        .map(|a| {
            (
                m.atom_prefix(a).map(str::to_string),
                m.atom_pfx_excl(a)
                    .map(|(p, e, s)| (p.to_string(), e, s.to_string())),
                m.atom_excl(a).map(|(e, s)| (e, s.to_string())),
                m.entry_key_shape(a),
            )
        })
        .collect()
}
// The exclusion parts alone: what the product is with no head kept.
fn bare(entries: &[HeadEntry]) -> Vec<(u128, String)> {
    let mut out: Vec<_> = entries.iter().map(|e| e.2.clone().unwrap()).collect();
    out.sort();
    out.dedup();
    out
}

#[test]
fn product_past_the_prefix_limit_keeps_the_common_head() {
    let mut m = Model::default();
    let entries = head_product(&mut m, &["C:"], &[]);
    // One entry per (E, s2), as without the rule: the 256 suffixes spell
    // 16 one-digit and 120 two-digit sets, plus the entry of no suffix.
    assert_eq!(entries.len(), 137);
    for (prefix, _, _, _) in &entries {
        assert_eq!(prefix.as_deref(), Some("C:"));
    }
    let parts: Vec<_> = entries.iter().map(|e| e.1.clone().unwrap()).collect();
    // `C: X` + ':' is `C: (X R)`, R free of what ':' lacks.
    assert!(parts.contains(&("C:".into(), !ascii_mask(":"), "".into())));
    // `C: X 0a` + ':' is `C: (X 0a) :`.
    assert!(parts.contains(&("C:".into(), !ascii_mask("0a"), ":".into())));
    assert!(parts.iter().all(|(_, _, s)| s.is_empty() || s == ":"));

    // The control: no head kept, the bare (E, ":") entries, which no
    // longer start with `C:`.
    let mut control = Model {
        pfx_head_sabotage: true,
        ..Model::default()
    };
    let lost = head_product(&mut control, &["C:"], &[]);
    assert_eq!(lost.len(), entries.len());
    assert_eq!(lost.iter().filter(|e| e.0.is_none()).count(), 136);
    assert!(
        lost.iter()
            .any(|e| e.0.is_none() && e.2 == Some((!ascii_mask("0a:C"), ":".into())))
    );
    // Same (E, s) parts either way: the rule only adds the head.
    assert_eq!(bare(&lost), bare(&entries));
}

#[test]
fn product_of_no_common_head_is_unchanged() {
    for (heads, with_infix) in [(&["Ca:", "Db:"][..], false), (&["C:"][..], true)] {
        let run = |sabotage: bool| {
            let mut m = Model {
                pfx_head_sabotage: sabotage,
                ..Model::default()
            };
            let extra = if with_infix {
                vec![m.infix_atom('#')]
            } else {
                vec![]
            };
            let mut out: Vec<_> = head_product(&mut m, heads, &extra)
                .into_iter()
                .map(|e| (e.0, e.1, e.2))
                .collect();
            out.sort();
            out
        };
        let (rule, control) = (run(false), run(true));
        assert_eq!(rule, control);
        // Every entry that had a suffix is a bare exclusion entry.
        assert!(
            rule.iter()
                .any(|e| e.0.is_none() && e.2.as_ref().is_some_and(|x| x.1 == ":"))
        );
        assert!(
            rule.iter()
                .all(|e| e.1.as_ref().is_none_or(|(_, _, s)| s.is_empty()))
        );
    }
}

#[test]
fn product_of_a_partial_common_head_keeps_the_shared_part() {
    let mut m = Model::default();
    // A constant and a prefix entry on the left start with their own text.
    let extra = vec![m.atom("Cz"), m.prefix_atom("Cy")];
    let entries = head_product(&mut m, &["Ca:", "Cb:"], &extra);
    let suffixed: Vec<_> = entries
        .iter()
        .filter_map(|e| e.1.clone())
        .filter(|(_, _, s)| s == ":")
        .collect();
    assert!(!suffixed.is_empty());
    assert!(suffixed.iter().all(|(p, _, _)| p == "C"));
    // `Ca: X 01` + ':' is `C (a: X 01) :`: the cut part's characters are free.
    assert!(suffixed.contains(&("C".into(), !ascii_mask("01a:"), ":".into())));
    assert!(suffixed.contains(&("C".into(), !ascii_mask("00b:"), ":".into())));
    // Untouched entries keep their own start.
    for (prefix, _, _, _) in &entries {
        assert!(prefix.as_deref().is_some_and(|p| p.starts_with('C')));
    }

    // Whole characters: `é` and `è` share their first UTF-8 byte only.
    let mut m = Model::default();
    let entries = head_product(&mut m, &["Cé:", "Cè:"], &[]);
    let heads: Vec<_> = entries
        .iter()
        .filter_map(|e| e.1.clone())
        .filter(|(_, _, s)| s == ":")
        .map(|(p, _, _)| p)
        .collect();
    assert!(!heads.is_empty() && heads.iter().all(|p| p == "C"));
    let mut m = Model::default();
    let entries = head_product(&mut m, &["é:", "è:"], &[]);
    assert!(entries.iter().any(|e| e.0.is_none()));
}

#[test]
fn headed_product_key_never_meets_a_read_of_another_head() {
    let meets = |sabotage: bool| {
        let mut m = Model {
            pfx_head_sabotage: sabotage,
            ..Model::default()
        };
        let entries = head_product(&mut m, &["ClonedMaterial:"], &[]);
        let exact = m.atom("node:0");
        let glob = m.prefix_atom("node:");
        let free = m.pfx_excl_atom("node:", !ascii_mask("0123456789"), "");
        let same = m.pfx_excl_atom("ClonedMaterial:", 0, ":");
        let reads: Vec<KeyShapeId> = [exact, glob, free, same]
            .into_iter()
            .map(|a| m.entry_key_shape(a))
            .collect();
        assert!(reads.iter().all(|&s| s != 0));
        reads
            .iter()
            .map(|&r| entries.iter().filter(|e| m.shapes_meet(e.3, r)).count())
            .collect::<Vec<_>>()
    };
    // No entry of the key meets `node:0`, `node:*` or `node: X`; each
    // meets a read of its own head that ends with `:`.
    let rule = meets(false);
    assert_eq!(rule[..3], [0, 0, 0]);
    assert_eq!(rule[3], 137);
    // The control: the bare (E, ":") entries meet every `node:` read.
    let control = meets(true);
    assert!(control[..3].iter().all(|&n| n > 0), "{control:?}");
}

// An entry's key reads back as it was written, for digits of every value.
#[test]
fn excluded_set_key_reads_back() {
    let mut m = Model::default();
    for e in [
        1,
        0xf,
        !0,
        0x0123_4567_89ab_cdef_fedc_ba98_7654_3210,
        1 << 127,
    ] {
        for (p, s) in [("", "x"), ("p\u{e9}", ""), ("0123456789abcdef", "\u{1}s")] {
            let a = m.pfx_excl_atom(p, e, s);
            assert_eq!(m.atom_pfx_excl(a), Some((p, e, s)));
            assert_eq!(
                m.atoms[a as usize],
                format!("{PFXEXCL_MARK}{e:032x}{:08x}{p}{s}", p.len())
            );
        }
    }
    assert_eq!(read_hex("0g"), None);
    assert_eq!(
        ascii_mask("a\u{e9}\u{1f600}\u{7f}\0"),
        1 << 97 | 1 << 127 | 1
    );
}

// Sums of large sets: a copy of a sum, the sum after its left operand grew,
// and one whose right operand holds another value beside the same set give
// what a model that computed nothing before gives.
#[test]
fn large_sums_are_the_same_after_earlier_ones() {
    // The spellings of `left + right`: `n` entries of 7 excluded sets, and
    // two constants, with `undefined` beside them when `undef`.
    let sum = |m: &mut Model, n: usize, undef: bool, flip: bool| {
        let mut atoms: Vec<_> = (0..n)
            .map(|i| m.pfx_excl_atom("head", !(1u128 << (65 + i % 7)), &format!("{i:03}")))
            .collect();
        if flip {
            // On the right: any string of no newline, which holds the rest.
            atoms.extend(m.excl_atom(1 << 10, ""));
        }
        let big = model_node(m, atoms, prim::STR);
        let (x, y) = (m.atom("A;"), m.atom("z"));
        let extra = if undef { prim::UNDEF } else { 0 };
        let small = model_node(m, vec![x, y], prim::STR | extra);
        let (l, r) = if flip { (small, big) } else { (big, small) };
        let (s, gated) = m.plus_strs(l, r, [false; 2]);
        assert!(s >= STRS_SET0 && !gated);
        let mut out: Vec<_> = m
            .str_atoms(s)
            .iter()
            .map(|&a| m.atoms[a as usize].clone())
            .collect();
        out.sort();
        out
    };
    let mut used = Model::default();
    for flip in [false, true] {
        for (n, undef) in [
            (300, false),
            (300, false),
            (400, false),
            (400, true),
            (300, true),
        ] {
            let fresh = sum(&mut Model::default(), n, undef, flip);
            assert_eq!(sum(&mut used, n, undef, flip), fresh, "{n} {undef} {flip}");
        }
    }
    // The memo answered: the first case has one result for its two sums.
    assert!(used.sum_memo.sums.values().all(|v| v.len() <= 2));
    assert!(!used.sum_memo.sums.is_empty() && !used.sum_memo.parts.is_empty());
}

// Rule SUM-ONE-MASK. The names of the units below: `n` and one letter.
fn name_mask(i: usize) -> u128 {
    !ascii_mask(&format!("n{}", (b'a' + i as u8) as char))
}

/// The entries of `n` as (prefix, excluded set, suffix), each prefix entry
/// that another of the same prefix and suffix covers left out: the
/// language, whatever finer entries stayed on the way.
fn maximal(m: &Model, set: StrSet) -> Vec<(String, u128, String)> {
    let all: Vec<_> = m
        .str_atoms(set)
        .iter()
        .filter_map(|&a| m.atom_pfx_excl(a))
        .map(|(p, e, s)| (p.to_string(), e, s.to_string()))
        .collect();
    let mut out: Vec<_> = all
        .iter()
        .filter(|(p, e, s)| {
            !all.iter()
                .any(|(q, f, t)| (p, s) == (q, t) && e != f && e & f == *f)
        })
        .cloned()
        .collect();
    out.sort();
    out
}

/// `C: X 1..1` for each mask (every entry its own suffix), plus ':'.
fn masks_product(masks: &[u128], sabotage: bool) -> Vec<(String, u128, String)> {
    let mut m = Model {
        one_mask_sabotage: sabotage,
        ..Model::default()
    };
    let atoms = masks
        .iter()
        .enumerate()
        .map(|(i, &e)| m.pfx_excl_atom("C:", e, &"1".repeat(i + 1)))
        .collect();
    let left = model_node(&mut m, atoms, prim::STR);
    let colon = m.atom(":");
    let right = model_node(&mut m, vec![colon], prim::STR);
    let (set, _) = m.plus_strs(left, right, [false; 2]);
    m.str_atoms(set)
        .iter()
        .map(|&a| m.atom_pfx_excl(a).unwrap())
        .map(|(p, e, s)| (p.to_string(), e, s.to_string()))
        .collect()
}

/// Set `i` of the letters `a` to `i`.
fn letters_mask(i: usize) -> u128 {
    let letters: String = (0..9)
        .filter(|b| i >> b & 1 == 1)
        .map(|b| (b'a' + b) as char)
        .collect();
    !ascii_mask(&letters)
}

#[test]
fn a_result_inside_the_limit_keeps_each_mask() {
    // 256 masks and one of them twice: past the product limit (257 left
    // entries), a result of 256 entries, each as it was.
    let mut masks: Vec<u128> = (0..PLUS_PREFIXES_K).map(letters_mask).collect();
    masks.push(letters_mask(0));
    let exact = masks_product(&masks, false);
    assert_eq!(exact.len(), PLUS_PREFIXES_K);
    let one = ascii_mask("1");
    for &e in &masks {
        assert!(exact.contains(&("C:".to_string(), e & !one, ":".to_string())));
    }
}

#[test]
fn a_result_past_the_limit_holds_one_mask_per_head_and_suffix() {
    let masks: Vec<u128> = (0..=PLUS_PREFIXES_K).map(letters_mask).collect();
    let joined = masks_product(&masks, false);
    let all = !ascii_mask("abcdefghi1");
    assert_eq!(joined, [("C:".to_string(), all, ":".to_string())]);
    // The control excludes the characters of one product as well.
    let wrong = masks_product(&masks, true);
    assert_eq!(wrong.len(), 1);
    assert!(wrong[0].1 & all == all && wrong[0].1 != all);
}

/// `flow += <text of a name>` in a loop: the `rounds` of right operands
/// arrive one after the other, the sum feeds its own left operand until it
/// is stable. Returns the flow's language, its entry count and the
/// evaluations it took.
fn self_fed(rounds: &[Vec<usize>]) -> (Vec<(String, u128, String)>, usize, usize) {
    let mut m = Model::default();
    let start = m.atom("// code\n\n");
    let flow = model_node(&mut m, vec![start], prim::STR);
    let (mut names, mut turns) = (Vec::new(), 0);
    for round in rounds {
        for &i in round {
            names.push(m.pfx_excl_atom("\t// ", name_mask(i), "\n"));
            names.push(m.excl_atom(name_mask(i), "\n\t").unwrap());
        }
        let right = model_node(&mut m, names.clone(), prim::STR);
        loop {
            turns += 1;
            assert!(turns < 1000, "no end");
            let (sum, _) = m.plus_strs(flow, right, [false; 2]);
            assert!(sum >= STRS_SET0 && sum != STRS_TOP);
            if !m.join_strs(flow, sum) {
                break;
            }
        }
    }
    let set = m.nodes[flow as usize].strs;
    (maximal(&m, set), m.str_atoms(set).len(), turns)
}

#[test]
fn a_self_fed_sum_ends_with_one_entry_per_head_and_suffix() {
    let (flow, entries, turns) = self_fed(&[(0..24).collect()]);
    // More than 24 * 24 products per suffix; every mask joined allows the
    // letters of all names. The start's own products are cut to no suffix.
    let suffixes: Vec<_> = flow.iter().map(|(_, _, s)| s.as_str()).collect();
    assert_eq!(suffixes, ["", "\n", "\n\t"], "{flow:?}");
    let letters = (0..24).fold(!0, |e, i| e & name_mask(i));
    assert!(flow.iter().all(|(_, e, _)| e & !letters == 0), "{flow:?}");
    assert!(entries < 2 * PLUS_PREFIXES_K, "{entries}");
    assert!(turns < 10, "{turns}");
}

#[test]
fn a_self_fed_sum_does_not_depend_on_the_order_of_its_names() {
    let all = self_fed(&[(0..24).collect()]);
    let up: Vec<_> = (0..24).map(|i| vec![i]).collect();
    let down: Vec<_> = (0..24).rev().map(|i| vec![i]).collect();
    let halves = [(12..24).collect(), (0..12).collect::<Vec<_>>()];
    for order in [&up[..], &down[..], &halves[..]] {
        let one = self_fed(order);
        assert_eq!(one.0, all.0);
        // At most 2 exact results of the limit and a mask per letter stay.
        assert!(one.1 < 4 * PLUS_PREFIXES_K, "{}", one.1);
    }
}

/// Every String over `letters` of at most `n` units.
fn words(letters: &[char], n: usize) -> Vec<String> {
    let mut all = vec![String::new()];
    let mut from = 0;
    for _ in 0..n {
        let to = all.len();
        for i in from..to {
            for c in letters {
                all.push(format!("{}{c}", all[i]));
            }
        }
        from = to;
    }
    all
}

/// Rule REPLACE-ENTRY against ECMA-262 22.1.3.19 run on the texts: for
/// each entry `p X s` (X free of E, maybe empty), search and replacement
/// over two letters, the result entry admits what `replace` gives for every
/// X of up to three units. Returns (exact entries, texts not admitted).
fn replace_entry_check(control: Option<&'static str>) -> (usize, Vec<String>) {
    let mut m = Model {
        replace_sabotage: control,
        ..Model::default()
    };
    let ends = words(&['a', 'b'], 2);
    let searches = words(&['a', 'b'], 3);
    let (mut exact, mut missed) = (0, Vec::new());
    for e in ["a", "b", "ab", "c", ""] {
        let free: Vec<char> = "abc\u{e9}".chars().filter(|&c| !e.contains(c)).collect();
        let inner = words(&free, 3);
        for (p, s) in ends.iter().flat_map(|p| ends.iter().map(move |s| (p, s))) {
            let mask = ascii_mask(e);
            let entry = match p.is_empty() {
                true => m.excl_atom(mask, s),
                false => Some(m.pfx_excl_atom(p, mask, s)),
            };
            let Some(entry) = entry else { continue };
            for q in &searches {
                for r in ["", "a", "bb", "c"] {
                    let Some(out) = m.replace_entry(entry, q, r) else {
                        continue;
                    };
                    exact += 1;
                    let set = m.str_set(&[out]);
                    for x in &inner {
                        let text = format!("{p}{x}{s}");
                        let got = text.replacen(q.as_str(), r, 1);
                        if !m.strs_can_spell(set, &got) {
                            missed.push(format!("{p}[{x}]{s} {q}->{r}: {got}"));
                        }
                    }
                }
            }
        }
    }
    (exact, missed)
}

#[test]
fn a_replaced_entry_admits_every_text() {
    let (exact, missed) = replace_entry_check(None);
    assert!(missed.is_empty(), "{:?}", &missed[..missed.len().min(9)]);
    assert!(exact > 1000, "{exact}");
    // Control `replentry`: a match that touches X is overlooked.
    let (_, missed) = replace_entry_check(Some("replentry"));
    assert!(!missed.is_empty());
}

#[test]
fn a_replaced_entry_by_place_of_the_match() {
    let mut m = Model::default();
    let digits = !ascii_mask("0123456789");
    let no_a = ascii_mask("a");
    let show = |m: &Model, a: Option<Atom>| {
        let a = a?;
        let (p, _, s) = m.atom_pfx_excl(a).unwrap_or(("", 0, ""));
        let s = if p.is_empty() { m.atom_excl(a)?.1 } else { s };
        Some(format!("{p}*{s}"))
    };
    for (p, e, s, q, r, want) in [
        ("", digits, "mat4", "mat", "vec", Some("*vec4")),
        ("", digits, "mat4mat", "mat", "vec", Some("*vec4mat")),
        ("mat", digits, "mat", "mat", "vec", Some("vec*mat")),
        ("x", digits, "y", "mat", "vec", Some("x*y")),
        ("x", digits, "y", "", "v", Some("vx*y")),
        ("", digits, "y", "", "v", Some("v*y")),
        ("a", digits, "y", "a", "", Some("*y")),
        // X may be empty: the match lies across both known parts.
        ("m", digits, "at4", "mat", "vec", None),
        ("ma", no_a, "t", "mat", "vec", None),
        // X may hold the search string, or a part of it.
        ("", no_a, "4", "tt", "v", None),
        ("", no_a, "at4", "mat", "vec", None),
        ("ma", no_a, "4", "mat", "vec", None),
        ("", digits, "mat4", "mat", "$&", None),
        ("", digits, "m\u{e9}", "m", "v", None),
        ("\u{e9}", digits, "m", "m", "v", None),
    ] {
        let a = match p {
            "" => m.excl_atom(e, s).unwrap(),
            _ => m.pfx_excl_atom(p, e, s),
        };
        let got = m.replace_entry(a, q, r);
        assert_eq!(show(&m, got).as_deref(), want, "{p}*{s} {q} {r}");
    }
    // A known start, end or character alone says nothing of the first match.
    for a in [
        m.prefix_atom("mat"),
        m.suffix_atom("mat"),
        m.infix_atom('m'),
    ] {
        assert_eq!(m.replace_entry(a, "mat", "vec"), None);
    }
    let a = m.atom("mat4");
    let got = m.replace_entry(a, "mat", "$&$&").unwrap();
    assert_eq!(m.atoms[got as usize], "matmat4");
}
