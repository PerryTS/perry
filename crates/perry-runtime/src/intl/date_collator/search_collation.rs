//! CLDR `search` collations for `Intl.Collator` with `usage: "search"`.
//!
//! V8 builds a search collator by adding `-u-co-search` to the resolved locale
//! (replacing any `co` keyword) and ICU then loads the `search` tailoring of the
//! nearest locale in the fallback chain that has one, ending at the root search
//! collation. So German and Danish get their own search tailorings
//! (`de`: ä/ö/ü as secondary variants of ae/oe/ue; `da`: no `caseFirst upper`),
//! while e.g. `cs`, `et`, `th`, `ja` or `zh` use the root search collation and
//! not their standard tailorings.
//!
//! ICU4X's compiled collation data leaves the search collations out, so
//! `icu_collator` silently fell back to the locale's standard tailoring. The
//! search tables are generated here from the same ICU export data
//! (`search_data/`, about 80 KB) and served by [`SearchCollationProvider`];
//! every other request goes to ICU4X's compiled data.
//!
//! The perry-intl-data README records the data sources and generator command.

use icu_collator::provider::{
    CollationDiacriticsV1, CollationJamoV1, CollationMetadataV1, CollationReorderingV1,
    CollationRootV1, CollationSpecialPrimariesV1, CollationTailoringV1,
};
use icu_normalizer::provider::{NormalizerNfdDataV1, NormalizerNfdTablesV1};
use icu_provider::prelude::*;

/// The `search` collation attribute (`-u-co-search`).
pub(super) const SEARCH: &str = "search";

use perry_intl_data::SearchBaked;

/// Serves the `search` collation data from [`SearchBaked`] and
/// everything else (root, jamo, normalization, standard tailorings) from
/// ICU4X's compiled data.
pub(super) struct SearchCollationProvider;

macro_rules! search_or_compiled {
    ($($marker:ty),* $(,)?) => {$(
        impl DataProvider<$marker> for SearchCollationProvider {
            fn load(&self, req: DataRequest) -> Result<DataResponse<$marker>, DataError> {
                if req.id.marker_attributes.as_str() == SEARCH {
                    SearchBaked.load(req)
                } else {
                    icu_collator::provider::Baked.load(req)
                }
            }
        }
    )*};
}
search_or_compiled!(
    CollationTailoringV1,
    CollationMetadataV1,
    CollationReorderingV1,
    CollationDiacriticsV1,
);

macro_rules! compiled {
    ($baked:path => $($marker:ty),* $(,)?) => {$(
        impl DataProvider<$marker> for SearchCollationProvider {
            fn load(&self, req: DataRequest) -> Result<DataResponse<$marker>, DataError> {
                $baked.load(req)
            }
        }
    )*};
}
compiled!(icu_collator::provider::Baked => CollationRootV1, CollationJamoV1, CollationSpecialPrimariesV1);
compiled!(icu_normalizer::provider::Baked => NormalizerNfdDataV1, NormalizerNfdTablesV1);
