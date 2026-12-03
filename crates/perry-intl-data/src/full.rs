//! Packed UTF-8 rows and little-endian offsets, including an end sentinel.

pub static NUMBERS: &str = include_str!("../cldr/numbers.txt");
pub static NUMBERS_OFFSETS: &[u8] = include_bytes!("../cldr/numbers.idx");
pub static UNITS: &str = include_str!("../cldr/units.txt");
pub static UNITS_OFFSETS: &[u8] = include_bytes!("../cldr/units.idx");
pub static DATE_FIELDS: &str = include_str!("../cldr/date_fields.txt");
pub static DATE_FIELDS_OFFSETS: &[u8] = include_bytes!("../cldr/date_fields.idx");
pub static DISPLAY_NAMES: &str = include_str!("../cldr/display_names.txt");
pub static DISPLAY_NAMES_OFFSETS: &[u8] = include_bytes!("../cldr/display_names.idx");
pub static PARENTS: &str = include_str!("../cldr/parents.txt");
pub static SUPPORTED_VALUES: &str = include_str!("../cldr/supported_values.txt");
pub static CJ: &str = include_str!("../dictionaries/cj.txt");
pub static CJ_OFFSETS: &[u8] = include_bytes!("../dictionaries/cj.idx");
pub static THAI: &str = include_str!("../dictionaries/thai.txt");
pub static THAI_OFFSETS: &[u8] = include_bytes!("../dictionaries/thai.idx");
pub static LAO: &str = include_str!("../dictionaries/lao.txt");
pub static LAO_OFFSETS: &[u8] = include_bytes!("../dictionaries/lao.idx");
pub static KHMER: &str = include_str!("../dictionaries/khmer.txt");
pub static KHMER_OFFSETS: &[u8] = include_bytes!("../dictionaries/khmer.idx");
pub static BURMESE: &str = include_str!("../dictionaries/burmese.txt");
pub static BURMESE_OFFSETS: &[u8] = include_bytes!("../dictionaries/burmese.idx");
pub static CJ_COST: &[u8] = include_bytes!("../dictionaries/cj.cost");
