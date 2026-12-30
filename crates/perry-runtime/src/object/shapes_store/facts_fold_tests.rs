//! SEEDLINK S3: the exact-facts fold moved to `perry_abi::facts` gives the
//! values the runtime's own fold gave. `old_*` is the fold as it was before
//! the move (head 7a67430afc), kept here verbatim as the oracle.
use super::*;
use crate::object::shapes::LaneFacts;
use crate::object::shapes::LayoutFacts;

fn old_list_identity(node: u32, keys: u64) -> u64 {
    const LIST_NODE_DOMAIN: u64 = 0x4c4e_4f44 << 32;
    if node == u32::MAX {
        keys
    } else if node == 0 {
        0
    } else {
        LIST_NODE_DOMAIN | u64::from(node)
    }
}

fn old_identity_with_special(rep: u64) -> u64 {
    const LANE_HIGH: u64 = 0xAAAA_AAAA_AAAA_AAAA;
    let deprecated = rep & LANE_HIGH & !(rep << 1);
    (rep & !deprecated) | (deprecated >> 1)
}

fn old_integrity_facts_key(facts: u64, flags: u16) -> u64 {
    if flags == 0 {
        facts
    } else {
        (facts ^ (0x494e_5445_4752_0000 | u64::from(flags))).wrapping_mul(0x9e37_79b9_7f4a_7c15)
    }
}

fn old_facts_key(
    list: u64,
    LayoutFacts {
        logical_key_count,
        live_inline_slot_count,
        semantic_generation,
        object_kind,
        hole_count,
        proto_id,
    }: LayoutFacts,
    LaneFacts {
        summary,
        rep,
        infos,
        brands,
    }: LaneFacts<'_>,
) -> u64 {
    const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;
    let fold = |acc: u64, word: u64| (acc ^ word).wrapping_mul(FNV_PRIME);
    let mut h = fold(FNV_OFFSET_BASIS, list);
    h = fold(h, u64::from(logical_key_count));
    h = fold(h, u64::from(live_inline_slot_count));
    h = fold(h, semantic_generation);
    h = fold(h, u64::from(hole_count));
    h = fold(h, object_kind.code());
    h = fold(h, proto_id);
    if summary != 0 {
        h = fold(h, 0x5_0000 | u64::from(summary));
    }
    let rep = old_identity_with_special(rep);
    if rep != 0 {
        h = fold(h, 0x6_0000);
        h = fold(h, rep);
    }
    if !infos.is_empty() {
        h = fold(h, 0x0743_464e);
        for entry in infos {
            h = fold(h, u64::from(entry.slot));
            h = fold(
                h,
                crate::builtins::fn_metadata_owner::info_identity_word(entry.info),
            );
        }
    }
    if !brands.is_empty() {
        h = fold(h, 0x8_4252_4e44);
        for &brand in brands {
            h = fold(h, brand);
        }
    }
    h ^ (h >> 32)
}

#[test]
fn shared_facts_fold_gives_the_runtime_values() {
    let kinds = [
        ShapeObjectKind::Ordinary,
        ShapeObjectKind::Class,
        ShapeObjectKind::OrdinaryUnmarked,
        ShapeObjectKind::NativeNamespace,
    ];
    let nodes = [u32::MAX, 0, 1, 7, 300, (1 << 24) - 2];
    let reps = [0u64, 0b01, 0b10, 0b11, 0b0111_0110, 0xAAAA, u64::MAX];
    let infos = [
        ConstFnSlotInfo { slot: 1, info: 0 },
        ConstFnSlotInfo { slot: 3, info: 0 },
    ];
    let brands = [5u64, 9];
    let mut checked = 0u32;
    for &node in &nodes {
        let list = list_identity(node, 0x7f00_1000);
        assert_eq!(list, old_list_identity(node, 0x7f00_1000));
        for &kind in &kinds {
            for &(count, live) in &[(0u32, 0u32), (1, 1), (3, 8), (40, 40), (12, 4)] {
                for &rep in &reps {
                    assert_eq!(
                        crate::object::field_rep::identity_with_special(rep),
                        old_identity_with_special(rep)
                    );
                    for &(generation, holes, proto, summary) in &[
                        (0u64, 0u32, 0u64, 0u8),
                        (2, 1, 0x1234_5678, 3),
                        (1, 0, 4, 0),
                    ] {
                        for (i, b) in [
                            (&[][..], &[][..]),
                            (&infos[..], &[][..]),
                            (&[][..], &brands[..]),
                            (&infos[..], &brands[..]),
                        ] {
                            let new = facts_key_proto_with_special(
                                list,
                                LayoutFacts {
                                    logical_key_count: count,
                                    live_inline_slot_count: live,
                                    semantic_generation: generation,
                                    object_kind: kind,
                                    hole_count: holes,
                                    proto_id: proto,
                                },
                                LaneFacts {
                                    summary,
                                    rep,
                                    infos: i,
                                    brands: b,
                                },
                            );
                            let old = old_facts_key(
                                list,
                                LayoutFacts {
                                    logical_key_count: count,
                                    live_inline_slot_count: live,
                                    semantic_generation: generation,
                                    object_kind: kind,
                                    hole_count: holes,
                                    proto_id: proto,
                                },
                                LaneFacts {
                                    summary,
                                    rep,
                                    infos: i,
                                    brands: b,
                                },
                            );
                            assert_eq!(new, old);
                            for flags in [0u16, 1, 2, 4] {
                                assert_eq!(
                                    integrity_facts_key(new, flags),
                                    old_integrity_facts_key(old, flags)
                                );
                            }
                            checked += 1;
                        }
                    }
                }
            }
        }
    }
    assert!(checked > 1000);
}
