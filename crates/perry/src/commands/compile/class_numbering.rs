//! Which numbering a program's classes take ([`perry_hir::ClassIds`]).

use super::CompileArgs;
use perry_hir::ClassIds;

/// Replaces the size of the band of named class ids, for tests: a power of two
/// up to `2^16`.
pub(super) const BAND_VARIABLE: &str = "PERRY_CLASS_ID_BAND";

/// Are the ids of this build's classes named by the classes?
///
/// A debug build's are, so that an edit that adds a class leaves the objects of
/// the other modules valid. The builds are the ones that name layout words by
/// cells. A native class image numbers its own interval in sequence.
fn named(args: &CompileArgs) -> bool {
    let triple = args
        .target
        .as_deref()
        .and_then(perry_codegen::resolve_target_triple);
    args.native_host.native_class_id_start.is_none()
        && perry_codegen::layout_ordinals::names_words_by_cell(
            args.output_type == "executable",
            triple.as_deref(),
        )
}

/// The numbering of the first walk. `entry` is the entry module's name.
pub(super) fn first_walk(args: &CompileArgs, entry: &str) -> ClassIds {
    if named(args) {
        ClassIds::first_walk(entry)
    } else {
        sequential(args)
    }
}

/// From 1 on (0 is "no parent"), or from this native image's first class id.
pub(super) fn sequential(args: &CompileArgs) -> ClassIds {
    ClassIds::sequential(args.native_host.native_class_id_start.unwrap_or(1))
}

/// The band size [`BAND_VARIABLE`] asks for.
pub(super) fn forced_band() -> anyhow::Result<Option<u32>> {
    let Ok(value) = std::env::var(BAND_VARIABLE) else {
        return Ok(None);
    };
    match value.trim().parse::<u32>() {
        Ok(size) if size.is_power_of_two() && size <= 1 << 16 => Ok(Some(size)),
        _ => anyhow::bail!("{BAND_VARIABLE} must be a power of two up to 65536, not {value:?}"),
    }
}
