//! Linker-unique names and definitions of inline-cache globals.

/// Build a linker-unique inline-cache global name.
///
/// `ic_site_counter` is only module-wide. LLVM codegen-unit splitting can
/// promote a private global for cross-unit use, so the source-module prefix is
/// also required to keep separately compiled modules from defining the same
/// `perry_ic_N` symbol at the final application link.
pub(crate) fn inline_cache_global_name(ctx: &super::FnCtx<'_>, site_id: u32) -> String {
    inline_cache_global_name_for_prefix(ctx.strings.module_prefix(), site_id)
}

/// The definition emitted for every name in `FnCtx::ic_globals`.
///
/// #9708: an inline-cache site owns an 8-byte pointer **slot**, not its cache
/// words. The slot is zero-initialised (so it lands in `__bss` and costs
/// nothing until touched) and stays null until the runtime's miss handler
/// primes the site, at which point it publishes a cache allocated from the
/// runtime's IC arena (`perry_runtime::object::pic_slot_resolve`). A site
/// the program never executes therefore costs 8 bytes of zero-fill instead
/// of a 96-byte cache that dirtied a resident page on first touch. Every
/// inline hit path loads the slot through the inline-cache slot loader and
/// proves it non-null before reading a cache word; every runtime miss entry
/// takes the slot's address.
pub(crate) fn inline_cache_global_definition(name: &str) -> String {
    format!("@{name} = private global ptr null")
}

fn inline_cache_global_name_for_prefix(module_prefix: &str, site_id: u32) -> String {
    if module_prefix.is_empty() {
        format!("perry_ic_{site_id}")
    } else {
        format!("perry_ic_{module_prefix}__{site_id}")
    }
}

#[cfg(test)]
mod inline_cache_name_tests {
    use super::inline_cache_global_name_for_prefix;

    #[test]
    fn cache_symbols_are_unique_across_source_modules() {
        assert_eq!(
            inline_cache_global_name_for_prefix("packages_a_ts", 7),
            "perry_ic_packages_a_ts__7"
        );
        assert_eq!(
            inline_cache_global_name_for_prefix("packages_b_ts", 7),
            "perry_ic_packages_b_ts__7"
        );
        assert_ne!(
            inline_cache_global_name_for_prefix("packages_a_ts", 7),
            inline_cache_global_name_for_prefix("packages_b_ts", 7)
        );
    }
}
