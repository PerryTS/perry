//! Which atom records one name may have in a linked wasm image.
//!
//! A program module emits a weak record for a name a site of it uses, and a
//! colour record beside it for a coloured name. A name the runtime declares has
//! its record in the runtime's own list, outside the program's section, and may
//! have a program record too. So a name has at most one record in each place, and
//! which places are filled says nothing. What must hold is that all of them name
//! one string, and that a record a layout key points at is one of them.
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Place {
    /// The program's section: the record its sites name.
    Site,
    /// The program's section: only the name's colour.
    Colour,
    /// The runtime's list.
    Runtime,
}

/// The records of one name, each with the address of its string.
pub(super) fn check_name(records: &[(Place, usize)]) -> Result<(), String> {
    let places: BTreeSet<Place> = records.iter().map(|record| record.0).collect();
    if places.len() != records.len() {
        return Err(format!("two records in one place: {records:x?}"));
    }
    if records.iter().any(|record| record.1 != records[0].1) {
        return Err(format!("records with different strings: {records:x?}"));
    }
    Ok(())
}

/// The first record a layout key points at that no walk of the image finds.
pub(super) fn missing_record(
    named: impl IntoIterator<Item = usize>,
    records: &BTreeSet<usize>,
) -> Option<usize> {
    named.into_iter().find(|atom| !records.contains(atom))
}

#[cfg(test)]
mod tests {
    use super::*;
    use Place::*;

    #[test]
    fn a_name_has_one_record_in_each_place() {
        for good in [
            &[(Site, 8)][..],
            &[(Colour, 8)],
            &[(Runtime, 8)],
            &[(Site, 8), (Runtime, 8)],
            &[(Colour, 8), (Runtime, 8)],
            &[(Site, 8), (Colour, 8), (Runtime, 8)],
        ] {
            assert_eq!(check_name(good), Ok(()));
        }
        for place in [Site, Colour, Runtime] {
            assert!(check_name(&[(place, 8), (place, 8)]).is_err());
        }
    }

    #[test]
    fn the_records_of_a_name_share_one_string() {
        assert!(check_name(&[(Site, 8), (Runtime, 16)]).is_err());
        assert!(check_name(&[(Site, 8), (Colour, 16)]).is_err());
    }

    #[test]
    fn a_layout_key_points_at_a_record_of_the_image() {
        let records = BTreeSet::from([8, 16]);
        assert_eq!(missing_record([16, 8, 8], &records), None);
        assert_eq!(missing_record([8, 24], &records), Some(24));
    }
}
