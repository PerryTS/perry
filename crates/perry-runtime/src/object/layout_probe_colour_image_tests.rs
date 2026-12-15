//! R-COLOUR-CONST: the colouring the driver emits is the one the agent's seed
//! computes from the coloured atom records.
use super::*;

fn on_a_fresh_thread<T: Send + 'static>(body: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(body)
        .expect("spawn colour image test thread")
        .join()
        .expect("colour image test thread panicked")
}

type Record = (&'static [u8], u64, u32, u32, *const crate::StringHeader);

/// Coloured atom records (`layout_desc::coloured_atoms`' form) of two keys
/// whose agent atoms are runtime image strings without colour flags: the
/// flagless case, where the colour lives beside the atom.
fn records() -> Vec<Record> {
    use crate::object::runtime_layouts::{BP_ATOM_APPLY, BP_ATOM_CALL};
    vec![
        (
            b"call",
            BP_ATOM_CALL.hash,
            70,
            perry_abi::FUNCTION_PROTO_CALL_SLOT,
            BP_ATOM_CALL.string,
        ),
        (
            b"apply",
            BP_ATOM_APPLY.hash,
            71,
            perry_abi::FUNCTION_PROTO_APPLY_SLOT,
            BP_ATOM_APPLY.string,
        ),
    ]
}

/// The driver's image of `records` (`link_stage/static_seeds.rs` decides,
/// `stubs::atom_image_ll` emits): each bit's atom is the key's image string;
/// a string without the colour in its flags is flagless (slot plus one, and
/// indexed by hash in the seed's order).
fn driver_image(records: &[Record]) -> perry_abi::PerryColourImageV1 {
    let mut image = perry_abi::PerryColourImageV1 {
        atoms: [std::ptr::null(); perry_abi::facts::COLOUR_BITS as usize],
        slots: [0; perry_abi::facts::COLOUR_BITS as usize],
        by_hash: [0; perry_abi::COLOUR_INDEX_SLOTS],
    };
    let mut flagless = Vec::new();
    for &(_, hash, bit, slot, string) in records {
        image.atoms[bit as usize] = string.cast();
        // SAFETY: an immutable runtime image string.
        if unsafe { crate::string::atom_colour(string) } != Some((bit, slot)) {
            image.slots[bit as usize] = slot + 1;
            flagless.push((hash, bit));
        }
    }
    image.by_hash = perry_abi::colour_index(flagless);
    image
}

/// The adopted colouring answers as the computed one for every bit, gives
/// each key its colour, and every agent (a worker included) holds the same.
#[test]
fn colour_tables_are_the_drivers() {
    let agent = || {
        let records = records();
        adopt_colours(&driver_image(&records));
        colouring_equals_computed(&records).expect("the driver's colouring");
        for &(_, _, bit, slot, string) in &records {
            // SAFETY: a key word of an immutable image string.
            let colour = unsafe { agent_key_colour(STRING_TAG | string as u64) };
            assert_eq!(colour, Some((bit, slot)));
        }
        agent_colouring()
    };
    let primary = on_a_fresh_thread(agent);
    let worker = on_a_fresh_thread(agent);
    assert_eq!(primary, worker, "a worker agent holds the same colouring");
    assert_eq!(primary.iter().filter(|(a, _)| *a != 0).count(), 2);
}

/// Sabotage twin: one slot bit flipped in the driver's image is not the
/// computed colouring (verify mode aborts on it).
#[test]
fn a_flipped_colour_slot_is_not_the_computed_colouring() {
    on_a_fresh_thread(|| {
        let records = records();
        let mut image = driver_image(&records);
        image.slots[70] ^= 1;
        adopt_colours(&image);
        let difference = colouring_equals_computed(&records).expect_err("a flipped slot");
        assert!(difference.starts_with("colour bit 70:"), "{difference}");
    });
}
