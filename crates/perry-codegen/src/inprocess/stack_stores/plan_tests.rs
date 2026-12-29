use super::*;

fn op(def: Option<Value>, uses: &[Value]) -> Inst {
    Inst {
        def,
        uses: uses.to_vec(),
        collects: false,
        holds: false,
    }
}

fn call(def: Option<Value>, uses: &[Value]) -> Inst {
    Inst {
        collects: true,
        ..op(def, uses)
    }
}

fn holding(def: Option<Value>, uses: &[Value]) -> Inst {
    Inst {
        holds: true,
        ..call(def, uses)
    }
}

#[test]
fn a_call_that_holds_its_operands_finds_them_stored_once() {
    // %2 = holding(%0, %1); holding(%2, %0); nothing is used after that.
    let made = |last: Inst| body(3, &[0, 1], line(vec![holding(Some(2), &[0, 1]), last]));
    let held = made(holding(None, &[2, 0, 0]));
    let plan_held = plan(&held);
    let stores: Vec<Vec<Value>> = plan_held
        .sites
        .iter()
        .map(|s| s.stores.iter().map(|&(v, _)| v).collect())
        .collect();
    // %0 stays where the first call put it.
    assert_eq!(stores, [vec![0, 1], vec![2]]);
    let slot_of = |site: usize, v: Value| {
        let (_, slot) = plan_held.sites[site]
            .stores
            .iter()
            .find(|s| s.0 == v)
            .unwrap();
        *slot
    };
    assert_ne!(slot_of(0, 0), slot_of(0, 1));
    assert_ne!(slot_of(1, 2), slot_of(0, 0));
    check_path(&held, &plan_held, &[0]);
    // Control: a callee that stores its own parameters leaves nothing to do.
    let plain = plan(&body(2, &[0, 1], line(vec![call(None, &[0, 1])])));
    assert_eq!(plain.slots, 0);
}

fn body(values: usize, params: &[Value], blocks: Vec<Block>) -> Body {
    Body {
        blocks,
        params: params.to_vec(),
        width: vec![1; values],
    }
}

fn line(insts: Vec<Inst>) -> Vec<Block> {
    vec![Block {
        insts,
        ..Block::default()
    }]
}

/// Runs `body` along `path` (blocks) on the plan's stores, and checks at every
/// collecting call what the scan would read.
fn check_path(body: &Body, plan: &Plan, path: &[u32]) {
    let live = liveness(body);
    // A value is its number and the count of its definitions so far.
    let mut round = vec![0u32; body.width.len()];
    let mut slots = vec![Some((NONE, 0)); plan.slots as usize];
    for &b in path {
        let block = &body.blocks[b as usize];
        block.phis.iter().for_each(|&v| round[v as usize] += 1);
        for (i, inst) in block.insts.iter().enumerate() {
            if inst.collects {
                let site = plan
                    .sites
                    .iter()
                    .find(|s| (s.block, s.inst) == (b, i as u32));
                if let Some(site) = site {
                    for &(v, first) in &site.stores {
                        for w in 0..body.width[v as usize] {
                            slots[(first + w) as usize] = Some((v, round[v as usize]));
                        }
                    }
                    site.clears.iter().for_each(|&s| slots[s as usize] = None);
                }
                let across = &live.calls[b as usize]
                    .iter()
                    .find(|(at, _)| *at == i as u32)
                    .unwrap()
                    .1;
                for &v in across {
                    let copies = slots
                        .iter()
                        .filter(|s| **s == Some((v, round[v as usize])))
                        .count();
                    assert_eq!(
                        copies, body.width[v as usize] as usize,
                        "value {v} in {b}:{i}"
                    );
                }
                for held in slots.iter().flatten() {
                    assert!(across.contains(&held.0), "stale {held:?} at {b}:{i}");
                }
            }
            if let Some(v) = inst.def {
                round[v as usize] += 1;
            }
        }
    }
}

#[test]
fn a_value_used_after_the_call_is_stored_and_an_argument_is_not() {
    let body = body(2, &[0, 1], line(vec![call(None, &[1]), op(None, &[0])]));
    let plan = plan(&body);
    assert_eq!(plan.slots, 1);
    assert_eq!(plan.sites.len(), 1);
    assert_eq!(plan.sites[0].stores, [(0, 0)]);
    check_path(&body, &plan, &[0]);
}

#[test]
fn a_value_is_stored_once_and_its_slot_cleared_after_its_last_use() {
    let body = body(
        1,
        &[0],
        line(vec![
            call(None, &[]),
            call(None, &[]),
            op(None, &[0]),
            call(None, &[]),
            call(None, &[]),
        ]),
    );
    let plan = plan(&body);
    let sites: Vec<_> = plan
        .sites
        .iter()
        .map(|s| (s.inst, s.stores.len(), s.clears.len()))
        .collect();
    assert_eq!(sites, [(0, 1, 0), (3, 0, 1)]);
    check_path(&body, &plan, &[0]);
}

#[test]
fn a_call_with_nothing_live_needs_no_slot() {
    let body = body(1, &[0], line(vec![op(None, &[0]), call(None, &[])]));
    assert_eq!(plan(&body), Plan::default());
}

/// entry -> loop(phi 1) -> loop | exit
#[test]
fn a_loop_value_is_stored_again_each_round() {
    let blocks = vec![
        Block {
            succs: vec![1],
            edge_uses: vec![0],
            ..Block::default()
        },
        Block {
            succs: vec![1, 2],
            phis: vec![1],
            insts: vec![call(None, &[]), op(Some(2), &[1])],
            edge_uses: vec![2],
        },
        Block::default(),
    ];
    let body = body(3, &[0], blocks);
    let plan = plan(&body);
    assert_eq!(plan.sites.len(), 1);
    assert_eq!(plan.sites[0].stores.len(), 1);
    check_path(&body, &plan, &[0, 1, 1, 1, 2]);
}

#[test]
fn a_call_result_is_not_live_across_its_own_call() {
    let body = body(1, &[], line(vec![call(Some(0), &[]), op(None, &[0])]));
    assert_eq!(plan(&body).slots, 0);
}

#[test]
fn the_unwind_successor_counts() {
    let blocks = vec![
        Block {
            succs: vec![1, 2],
            insts: vec![call(Some(1), &[])],
            ..Block::default()
        },
        Block {
            insts: vec![op(None, &[1])],
            ..Block::default()
        },
        Block {
            insts: vec![op(None, &[0])],
            ..Block::default()
        },
    ];
    let plan = plan(&body(2, &[0], blocks));
    assert_eq!(plan.sites[0].stores, [(0, 0)]);
}

#[test]
fn a_wide_value_gets_neighbouring_slots() {
    let mut body = body(
        3,
        &[0, 1, 2],
        line(vec![call(None, &[]), op(None, &[0, 1, 2])]),
    );
    body.width[1] = 3;
    let plan = plan(&body);
    assert_eq!(plan.slots, 5);
    check_path(&body, &plan, &[0]);
}

/// Bodies from a fixed generator: every value defined in a block is used only
/// where its block dominates, which holds along a chain with side arms.
#[test]
fn every_call_on_every_path_finds_its_live_values_and_nothing_else() {
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut roll = move |n: u32| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 33) as u32 % n
    };
    for _ in 0..400 {
        // Block 2k is on the chain, 2k + 1 an arm of it back to 2k + 2; a chain
        // block may also jump back to an earlier one.
        let links = 2 + roll(4);
        let mut width = vec![1u32; 2];
        let mut on_chain = vec![0, 1];
        let mut blocks: Vec<Block> = Vec::new();
        for b in 0..links * 2 + 1 {
            let arm = b % 2 == 1;
            let mut seen = on_chain.clone();
            let mut insts = Vec::new();
            for _ in 0..roll(7) {
                let uses = vec![seen[roll(seen.len() as u32) as usize]];
                let def = (roll(2) == 0).then(|| {
                    width.push(1 + roll(5) / 4);
                    width.len() as u32 - 1
                });
                let collects = roll(2) == 0;
                insts.push(Inst {
                    def,
                    uses,
                    collects,
                    holds: collects && roll(2) == 0,
                });
                seen.extend(def);
            }
            let succs = match (arm, b == links * 2) {
                (_, true) => vec![],
                (true, _) => vec![b + 1],
                (false, _) if b > 0 && roll(3) == 0 => vec![b + 1, b + 2, 2 * roll(b / 2 + 1)],
                (false, _) => vec![b + 1, b + 2],
            };
            let succs: Vec<u32> = succs.into_iter().filter(|&s| s != 0).collect();
            if !arm {
                on_chain = seen;
            }
            blocks.push(Block {
                succs,
                insts,
                ..Block::default()
            });
        }
        let body = Body {
            blocks,
            params: vec![0, 1],
            width,
        };
        let plan = plan(&body);
        for _ in 0..20 {
            let mut path = vec![0u32];
            while path.len() < 60 {
                let succs = &body.blocks[*path.last().unwrap() as usize].succs;
                if succs.is_empty() {
                    break;
                }
                path.push(succs[roll(succs.len() as u32) as usize]);
            }
            check_path(&body, &plan, &path);
        }
    }
}
