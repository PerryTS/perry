//! Static locale tables selected by the embedding runtime.
#![deny(unsafe_code)]
#![no_std]

#[cfg(feature = "display-names")]
pub mod display_names;
#[cfg(feature = "intervals")]
pub mod intervals;

/// CLDR parent locales that are not truncation parents.
#[cfg(any(feature = "display-names", feature = "intervals"))]
pub static PARENTS: &str = include_str!("../cldr/parents.txt");
#[cfg(feature = "full")]
pub mod full;

#[cfg(feature = "collation")]
#[expect(
    unsafe_code,
    reason = "generated ICU data builds its tries and data refs with unchecked constructors"
)]
mod search_data;
#[cfg(feature = "collation")]
pub use search_data::SearchBaked;
