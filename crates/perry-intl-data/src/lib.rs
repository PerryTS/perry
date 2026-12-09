//! Static locale tables selected by the embedding runtime.
#![no_std]

#[cfg(feature = "display-names")]
pub mod display_names;
#[cfg(feature = "full")]
pub mod full;

#[cfg(feature = "collation")]
mod search_data;
#[cfg(feature = "collation")]
pub use search_data::SearchBaked;
