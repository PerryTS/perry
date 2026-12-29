//! The tables `Intl.DisplayNames` reads, and the percent patterns of
//! `Intl.NumberFormat` without the full tables: packed UTF-8 rows and
//! little-endian offsets, including an end sentinel.

pub static DATE_FIELDS: &str = include_str!("../cldr/date_fields.txt");
pub static DATE_FIELDS_OFFSETS: &[u8] = include_bytes!("../cldr/date_fields.idx");
pub static DISPLAY_NAMES: &str = include_str!("../cldr/display_names.txt");
pub static DISPLAY_NAMES_OFFSETS: &[u8] = include_bytes!("../cldr/display_names.idx");
pub static PERCENT: &str = include_str!("../cldr/percent.txt");
pub static PERCENT_OFFSETS: &[u8] = include_bytes!("../cldr/percent.idx");
