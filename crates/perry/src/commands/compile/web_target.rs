//! The browser target's names. Every command that takes one asks `resolve`.

/// The page target: a directory holding `index.html`, `perry-host.js` and the module.
pub const WEB: &str = "web";
/// The deprecated previous backend, removed in the next release.
pub const WEB_LEGACY: &str = "web-legacy";

/// A browser-target name as the compiler understands it.
#[derive(Debug, PartialEq, Eq)]
pub struct Resolved {
    pub name: &'static str,
    /// Printed on stderr whenever the name was typed.
    pub warning: Option<&'static str>,
}

/// `None` when `name` is not a browser-target name.
pub fn resolve(name: &str) -> Option<Resolved> {
    let (name, warning) = match name {
        "web" => (WEB, None),
        "web-runtime" => (
            WEB,
            Some(
                "warning: `web-runtime` is now called `web`; the old name still works and will be removed in a later release.",
            ),
        ),
        "wasm" => (
            WEB,
            Some(
                "warning: `wasm` is now called `web` and writes a page directory; the old name still works and will be removed in a later release.",
            ),
        ),
        "web-legacy" => (
            WEB_LEGACY,
            Some(
                "warning: `web-legacy` is the previous browser backend and goes away in the next release; use `web`.",
            ),
        ),
        _ => return None,
    };
    Some(Resolved { name, warning })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_is_the_page_target_and_the_old_spellings_resolve_to_it_with_a_warning() {
        assert_eq!(
            resolve("web"),
            Some(Resolved {
                name: WEB,
                warning: None
            })
        );
        for old in ["web-runtime", "wasm"] {
            let resolved = resolve(old).unwrap();
            assert_eq!(resolved.name, WEB, "{old}");
            assert!(resolved.warning.unwrap().contains("`web`"), "{old}");
        }
    }

    #[test]
    fn web_legacy_is_its_own_backend_and_says_it_goes_away() {
        let resolved = resolve("web-legacy").unwrap();
        assert_eq!(resolved.name, WEB_LEGACY);
        assert!(resolved.warning.unwrap().contains("next release"));
    }

    #[test]
    fn other_names_are_not_browser_targets() {
        for name in ["linux", "wasi", "wasip1", "wasm32-wasip1", "Web", ""] {
            assert_eq!(resolve(name), None, "{name}");
        }
    }

    // Name-keyed opt-outs apply to the previous backend only: a page is
    // compiled as the WASI target it is rewritten to, so none of them match it.
    #[test]
    fn name_keyed_opt_outs_follow_the_previous_backend_only() {
        use super::super::{build_cache, host_config, typed_feedback_profile};
        for page in [WEB, "wasm", "web-runtime", "wasm32-wasip1"] {
            assert!(!build_cache::is_non_native_target(Some(page)), "{page}");
            assert!(
                !typed_feedback_profile::is_non_llvm_target(Some(page)),
                "{page}"
            );
            assert!(!host_config::native_addons_unsupported(page), "{page}");
        }
        assert!(build_cache::is_non_native_target(Some(WEB_LEGACY)));
        assert!(typed_feedback_profile::is_non_llvm_target(Some(WEB_LEGACY)));
        assert!(host_config::native_addons_unsupported(WEB_LEGACY));
    }

    // The page and the previous backend never share a cached artifact: the
    // page is cached under the WASI triple, the previous backend never is.
    #[test]
    fn the_object_cache_never_holds_a_previous_backend_artifact() {
        assert!(super::super::build_cache::is_non_native_target(Some(
            WEB_LEGACY
        )));
        assert!(!super::super::build_cache::is_non_native_target(Some(
            "wasm32-wasip1"
        )));
    }
}
