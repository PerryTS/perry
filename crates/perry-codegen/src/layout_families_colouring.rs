use super::*;

pub(super) fn colouring(
    modules: &[(&str, &HirModule)],
    census: &dyn ModuleCensus,
) -> ProgramLayouts {
    if colouring_disabled() {
        return ProgramLayouts::default();
    }
    let mut used = KeyUse::default();
    let mut by_id: HashMap<u32, &Class> = HashMap::new();
    for (_, hir) in modules {
        for c in &hir.classes {
            by_id.insert(c.id, c);
        }
    }
    for (path, hir) in modules {
        used.add(&census.key_use(path, hir));
        for c in &hir.classes {
            let keys = class_keys(c, &by_id);
            if !keys.is_empty() {
                used.layouts.push(keys);
            }
        }
    }
    let KeyUse {
        reads,
        stores,
        global_reads,
        layouts,
    } = used;
    // Per key: how many layouts hold it at each position.
    let mut positions: HashMap<&str, BTreeMap<u32, u32>> = HashMap::new();
    for l in &layouts {
        for (pos, k) in l.iter().enumerate() {
            // A key a layout holds twice (a redeclared field) has no one
            // position there.
            if l.iter().filter(|x| *x == k).count() != 1
                || !(reads.contains_key(k) || stores.contains(k))
            {
                continue;
            }
            if k.is_empty() || k.len() > 64 || k == "__proto__" || k == "length" || k == "size" {
                continue;
            }
            *positions
                .entry(k.as_str())
                .or_default()
                .entry(pos as u32)
                .or_default() += 1;
        }
    }
    // A prototype contributes one layout for each of its named own reads,
    // and so do the builtin constructors' bags (`prototype`).
    // The usual site ranking and slot vote also account for user layouts.
    for key in reads.keys() {
        if let Some(slot) = perry_abi::realm_own_member_slot(key)
            .or_else(|| perry_abi::realm_constructor_member_slot(key))
        {
            *positions.entry(key).or_default().entry(slot).or_default() += 1;
        }
    }
    for (k, n) in &global_reads {
        if let Some(pos) = perry_abi::realm_data_global(k) {
            *positions
                .entry(k.as_str())
                .or_default()
                .entry(pos)
                .or_default() += n;
        }
    }
    let candidates = colour_candidates(&positions, &reads);
    let mut out = ProgramLayouts {
        layout_count: layouts.len() as u32,
        read_keys: reads.len() as u32,
        ..Default::default()
    };
    let mut chosen: Vec<(&str, u32)> = candidates
        .iter()
        .map(|k| {
            let slot = positions[k]
                .iter()
                .max_by(|a, b| a.1.cmp(b.1).then_with(|| b.0.cmp(a.0)))
                .map(|(p, _)| *p)
                .unwrap_or(0);
            (*k, slot)
        })
        .collect();
    chosen.sort();
    for (bit, (k, slot)) in chosen.iter().enumerate() {
        out.colored.insert((*k).to_string(), (bit as u32, *slot));
    }
    out.mask_words = if out.colored.is_empty() { 0 } else { 2 };
    if explain() {
        for (k, (bit, slot)) in &out.colored {
            eprintln!(
                "perry: colour {k} bit {bit} slot {slot} reads {}",
                reads.get(k).copied().unwrap_or(0)
            );
        }
    }
    out
}

/// The keys that get a colour, at most [`MAX_COLOURED_KEYS`]: the most read
/// first (a key only stored counts as read zero times, so it never takes a
/// read key's colour); among keys read as often, the one more layouts hold (a colour pays
/// once per layout holding the key at its slot), then the name.
pub(super) fn colour_candidates<'a>(
    positions: &HashMap<&'a str, BTreeMap<u32, u32>>,
    reads: &HashMap<String, u64>,
) -> Vec<&'a str> {
    let mut ranked: Vec<(&str, u64, u32)> = positions
        .iter()
        .map(|(k, at)| (*k, reads.get(*k).copied().unwrap_or(0), at.values().sum()))
        .collect();
    ranked.sort_by(|a, b| {
        b.1.cmp(&a.1)
            .then_with(|| b.2.cmp(&a.2))
            .then_with(|| a.0.cmp(b.0))
    });
    ranked.truncate(MAX_COLOURED_KEYS);
    ranked.into_iter().map(|(k, _, _)| k).collect()
}

/// The slot of every key of every family layout, in key order. Slots are a
/// permutation of the layout's key positions and agree along a parent chain:
/// an inherited key takes its parent's slot. A coloured key takes its colour
/// slot when that is free and inside the layout; every other key the lowest
/// free slot.
pub fn assign_slots(
    raw: &[(u32, u32, Vec<FamilyKey>, usize)],
    colored: &BTreeMap<String, (u32, u32)>,
) -> Vec<Vec<u32>> {
    let by_class: HashMap<u32, usize> = raw
        .iter()
        .enumerate()
        .map(|(i, (c, _, _, _))| (*c, i))
        .collect();
    let mut done: Vec<Option<Vec<u32>>> = vec![None; raw.len()];
    fn assign(
        i: usize,
        raw: &[(u32, u32, Vec<FamilyKey>, usize)],
        by_class: &HashMap<u32, usize>,
        colored: &BTreeMap<String, (u32, u32)>,
        done: &mut Vec<Option<Vec<u32>>>,
        depth: u32,
    ) -> Vec<u32> {
        if let Some(s) = &done[i] {
            return s.clone();
        }
        let (_, parent, keys, own) = &raw[i];
        let (n, own) = (keys.len(), *own);
        // Two tiers: the constructor keys take slots `0..own` (the birth key
        // list's permutation), the late keys `own..n`.
        let tier = |pos: usize| if pos < own { 0..own } else { own..n };
        let mut slots: Vec<Option<u32>> = vec![None; n];
        let mut taken = vec![false; n];
        // Inherited keys: the parent's slots where they fall in the key's
        // tier (a subclass's constructor keys extend its parent's, so the
        // parent's constructor slots agree; its late keys follow).
        if let Some(&p) = by_class.get(parent).filter(|_| depth < 32) {
            let ps = assign(p, raw, by_class, colored, done, depth + 1);
            for (pk, s) in raw[p].2.iter().zip(ps) {
                if let Some(pos) = keys.iter().position(|k| k == pk) {
                    if tier(pos).contains(&(s as usize))
                        && !taken[s as usize]
                        && slots[pos].is_none()
                    {
                        slots[pos] = Some(s);
                        taken[s as usize] = true;
                    }
                }
            }
        }
        for (pos, k) in keys.iter().enumerate() {
            if slots[pos].is_some() {
                continue;
            }
            if let Some(&(_, c)) = k.name().and_then(|n| colored.get(n)) {
                if tier(pos).contains(&(c as usize)) && !taken[c as usize] {
                    slots[pos] = Some(c);
                    taken[c as usize] = true;
                }
            }
        }
        let mut out: Vec<u32> = Vec::with_capacity(n);
        for (pos, s) in slots.into_iter().enumerate() {
            let s = s.unwrap_or_else(|| {
                let s = tier(pos)
                    .find(|s| !taken[*s])
                    .expect("a tier has a free slot for each of its keys");
                taken[s] = true;
                s as u32
            });
            out.push(s);
        }
        done[i] = Some(out.clone());
        out
    }
    (0..raw.len())
        .map(|i| assign(i, raw, &by_class, colored, &mut done, 0))
        .collect()
}

/// Build the program's layouts from the families' keys and the colouring.
pub(super) fn layouts_of(
    raw: Vec<(u32, u32, Vec<FamilyKey>, usize)>,
    mut variants: HashMap<u32, (u32, Vec<(f64, Vec<FamilyKey>)>)>,
    mut layouts: ProgramLayouts,
) -> ProgramLayouts {
    let slots = assign_slots(&raw, layouts.colored.unnoted());
    for ((class_id, parent_class_id, keys, own), slots) in raw.into_iter().zip(slots) {
        let slot_count = keys.len() as u32;
        layouts.key_total += keys.len() as u32;
        layouts.slot_total += slot_count;
        for (k, s) in keys.iter().zip(&slots) {
            if let Some(&(_, c)) = k.name().and_then(|n| layouts.colored.get(n)) {
                layouts.coloured_family_keys += 1;
                layouts.coloured_placed += u32::from(c == *s);
            }
        }
        if explain() {
            let shown: Vec<String> = keys
                .iter()
                .zip(&slots)
                .map(|(k, s)| format!("{k}@{s}"))
                .collect();
            eprintln!(
                "perry: layout family slots: class {class_id}: {}",
                shown.join(",")
            );
        }
        let keys: Vec<(FamilyKey, u32)> = keys.into_iter().zip(slots).collect();
        let (discriminant, split) = variants.remove(&class_id).unwrap_or_default();
        let split: Vec<FamilyVariant> = split
            .into_iter()
            .map(|(k, vkeys)| {
                let vslots = variant_slots(&vkeys, own, &keys, layouts.colored.unnoted());
                layouts.variant_total += 1;
                layouts.variant_slot_total += vkeys.len() as u32;
                if explain() {
                    let shown: Vec<String> = vkeys
                        .iter()
                        .zip(&vslots)
                        .map(|(k, s)| format!("{k}@{s}"))
                        .collect();
                    eprintln!(
                        "perry: layout family variant: class {class_id} arg{discriminant}={k}: {}",
                        shown.join(",")
                    );
                }
                FamilyVariant {
                    key_bits: k.to_bits(),
                    slot_count: vkeys.len() as u32,
                    keys: vkeys.into_iter().zip(vslots).collect(),
                }
            })
            .collect();
        layouts.families.insert(
            class_id,
            FamilyLayout {
                class_id,
                parent_class_id,
                keys,
                slot_count,
                own_count: own as u32,
                init_count: own as u32,
                discriminant,
                variants: split,
                born_with_keys: false,
            },
        );
    }
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for f in layouts.families.values() {
        f.hash(&mut h);
    }
    layouts.colored.hash(&mut h);
    layouts.digest = h.finish();
    layouts
}
