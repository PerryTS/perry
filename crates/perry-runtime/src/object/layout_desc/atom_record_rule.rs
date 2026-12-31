//! Which atom records one name may have in a linked wasm image.
//!
//! The record of a name is the symbol `perry_atom_<name>`. Every module that names
//! it defines it weakly, and so does the runtime for the names it declares. The
//! linker keeps one definition. A program's lies in the atom section, the runtime's
//! own does not, and the runtime's list points at the one that was kept: a name is
//! found in the section, in the list or in both, but always at one address. Beside
//! it a coloured name has one colour record in the section, and that may be all a
//! name has. Both records name one string.
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Record {
    pub(super) colour: bool,
    pub(super) at: usize,
    pub(super) string: usize,
}

/// The records of one name in the section and in the runtime's list.
pub(super) fn check_name(section: &[Record], list: &[Record]) -> Result<(), String> {
    let of_section: BTreeSet<&Record> = section.iter().collect();
    let of_list: BTreeSet<&Record> = list.iter().collect();
    let all: BTreeSet<&Record> = of_section.union(&of_list).copied().collect();
    let faults = [
        (
            of_section.len() != section.len() || of_list.len() != list.len(),
            "one record listed twice",
        ),
        (
            all.iter().filter(|record| !record.colour).count() > 1,
            "two atom records",
        ),
        (
            all.iter().filter(|record| record.colour).count() > 1,
            "two colour records",
        ),
        (
            all.iter()
                .map(|record| record.string)
                .collect::<BTreeSet<_>>()
                .len()
                > 1,
            "records with different strings",
        ),
    ];
    match faults.iter().find(|fault| fault.0) {
        Some((_, fault)) => Err(format!("{fault}: section {section:x?}, list {list:x?}")),
        None => Ok(()),
    }
}

/// The first key of a linked layout whose name has no record, or whose string is not
/// the record's. A key may point at a view of the runtime's (`runtime_atom!(reuse ..)`),
/// so the string is compared, not the address of the atom.
pub(super) fn missing_record<'a>(
    keys: impl IntoIterator<Item = (&'a [u8], usize)>,
    records: &BTreeMap<&[u8], usize>,
) -> Option<(&'a [u8], usize)> {
    keys.into_iter()
        .find(|(name, string)| records.get(name) != Some(string))
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn atom(at: usize, string: usize) -> Record {
        let colour = false;
        Record { colour, at, string }
    }
    const fn colour(at: usize, string: usize) -> Record {
        let colour = true;
        Record { colour, at, string }
    }

    #[test]
    fn a_name_is_in_the_section_in_the_list_or_in_both_at_one_address() {
        let (a, c) = (atom(8, 1), colour(32, 1));
        for section in [&[][..], &[a], &[c], &[a, c]] {
            for list in [&[][..], &[a]] {
                assert_eq!(check_name(section, list), Ok(()));
            }
        }
    }

    #[test]
    fn a_second_record_of_a_name_is_found() {
        for (section, list) in [
            (&[atom(8, 1), atom(16, 1)][..], &[][..]),
            (&[atom(8, 1)], &[atom(16, 1)]),
            (&[], &[atom(8, 1), atom(16, 1)]),
            (&[], &[atom(8, 1), atom(8, 1)]),
            (&[colour(8, 1), colour(16, 1)], &[]),
        ] {
            assert!(check_name(section, list).is_err(), "{section:?} {list:?}");
        }
    }

    #[test]
    fn the_records_of_a_name_share_one_string() {
        assert!(check_name(&[atom(8, 1), colour(16, 2)], &[]).is_err());
        assert!(check_name(&[colour(16, 2)], &[atom(8, 1)]).is_err());
    }

    #[test]
    fn a_layout_key_names_the_string_of_a_record() {
        let records = BTreeMap::from([(&b"a"[..], 8), (b"b", 16)]);
        assert_eq!(missing_record([(&b"b"[..], 16), (b"a", 8)], &records), None);
        let lost = (&b"c"[..], 24);
        assert_eq!(missing_record([(&b"a"[..], 8), lost], &records), Some(lost));
        let other = (&b"a"[..], 16);
        assert_eq!(missing_record([other], &records), Some(other));
    }
}
