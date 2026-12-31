# Perry Intl data

This workspace crate supplies read-only locale data for the optional Intl runtime features.
The crate has no default features. The runtime's intl-collation feature selects collation,
intl-display-names selects display-names (the display-name and date-field tables), intl-datetime
selects intervals (the date-time patterns and their interval forms), either of them carries the parent locales,
and intl-full-data selects full, which implies display-names. Collation and full do not require
each other.

| Directory | Source | Representation |
| --- | --- | --- |
| cldr | Unicode CLDR JSON 48.0.0, including numbers, units, dates, date-time intervals, locale names and parent locales | Sorted UTF-8 rows with little-endian 32-bit offsets. Lookups follow the CLDR parent chain. |
| cldr/supported_values.txt | Intl.supportedValuesOf from Electron 44 with ICU 78.2 and CLDR 48 | One row per property |
| dictionaries | Chromium's ICU 78.2 break dictionaries, including its CJK additions | Sorted UTF-8 words, offsets and CJK costs. Each source's notices accompany its data. |
| src/search_data | ICU4X datagen 2.3.0, CLDR 48.2.1, ICU export release-78.1rc | Four baked search collation markers. ICU4X supplies standard collation and normalization from its compiled data. |

The initial tables reproduce Feather runtime revision 05ed61bcc08a33687f61c5090603d2c83923e672.
Its original dictionary inputs are under crates/perry-runtime/src/intl/segmenter_dict at that revision.
Unicode data is covered by LICENSE-UNICODE and the accompanying dictionary notices.

From this directory, regenerate the CLDR text, supported values, word lists and offset files with

    python3 tools/gen_intl_cldr_data.py /path/to/cldr-json
    python3 tools/gen_intl_supported_values.py /path/to/electron-lines.txt
    python3 tools/index_tables.py /path/to/icu/source/data/brkitr/dictionaries

(`index_tables.py` without an argument indexes only the CLDR tables.)

The CLDR generator expects the full JSON packages. The supported-values generator reads the
output of Feather's tools/semantics-libs/repro-intl-full.js run in Electron 44. The indexer
sorts dictionary words in Unicode code-point order. Each offset file ends with the byte length
of its UTF-8 file. LF line endings are part of the representation.

Rebuild the four generated search marker files with

    icu4x-datagen --format baked --use-separate-crates --pretty -W \
      --cldr-tag 48.2.1 --icuexport-tag release-78.1rc \
      --attribute-filter 'collator=/^search$/' \
      -m CollationTailoringV1 CollationMetadataV1 CollationReorderingV1 CollationDiacriticsV1 \
      -l full -o /tmp/perry-search-data
    cp /tmp/perry-search-data/*.rs.data src/search_data/

The provider wrapper in src/search_data/mod.rs instantiates those markers for the runtime.
