//! CLDR Gregorian date-time interval patterns `Intl.DateTimeFormat#formatRange`
//! reads: packed UTF-8 rows and little-endian offsets, including an end sentinel.

pub static INTERVALS: &str = include_str!("../cldr/intervals.txt");
pub static INTERVALS_OFFSETS: &[u8] = include_bytes!("../cldr/intervals.idx");
