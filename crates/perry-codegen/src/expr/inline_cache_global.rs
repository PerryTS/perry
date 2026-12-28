//! Names of the globals a lowered function's sites own, and the definition of
//! an inline-cache slot.

use super::FnCtx;

impl FnCtx<'_> {
    /// Claim the next site ordinal of the function being lowered.
    pub(crate) fn next_site(&mut self) -> u32 {
        self.func.next_site()
    }

    /// The name of the global `site` of this function owns in `family`. A
    /// site with more than one global appends a role to it.
    pub(crate) fn site_global(&self, family: &str, site: u32) -> String {
        site_global_name(family, self.strings.module_prefix(), &self.func.name, site)
    }
}

/// `<family><function>__<site>`.
///
/// The name is a function of the callable alone: its symbol and the ordinal
/// of the site in it. A site added elsewhere in the module leaves it alone, so
/// the text of the other functions stays as it was. Two sites cannot share a
/// name: a module defines one body per symbol, the body's ordinals differ, and
/// `LlModule::check_site_globals` fails the build otherwise.
///
/// Codegen units can promote a private global for cross-unit use, so the name
/// must also be unique in the program. A symbol that does not carry the module
/// prefix (`main`) gets it here; `$` keeps the two spellings apart, because no
/// module prefix contains one.
fn site_global_name(family: &str, module_prefix: &str, function: &str, site: u32) -> String {
    if module_prefix.is_empty() || function.contains(module_prefix) {
        format!("{family}{function}__{site}")
    } else {
        format!("{family}{module_prefix}${function}__{site}")
    }
}

/// Build a linker-unique inline-cache global name.
pub(crate) fn inline_cache_global_name(ctx: &FnCtx<'_>, site: u32) -> String {
    ctx.site_global("perry_ic_", site)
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

#[cfg(test)]
mod site_name_tests {
    use super::site_global_name;

    #[test]
    fn a_site_is_named_by_its_callable_and_ordinal() {
        assert_eq!(
            site_global_name("perry_ic_", "a_ts", "perry_fn_a_ts__f", 7),
            "perry_ic_perry_fn_a_ts__f__7"
        );
    }

    #[test]
    fn site_names_are_unique_across_source_modules() {
        assert_eq!(
            site_global_name("perry_ic_", "a_ts", "main", 7),
            "perry_ic_a_ts$main__7"
        );
        assert_ne!(
            site_global_name("perry_ic_", "a_ts", "main", 7),
            site_global_name("perry_ic_", "b_ts", "main", 7)
        );
    }
}
