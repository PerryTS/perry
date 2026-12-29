//! Validation of an explicit `--target` name before anything is compiled.

use crate::commands::install::scanner::typosquat::levenshtein;
use anyhow::{Result, bail};

/// `--target` names routed to a dedicated codegen backend by the dispatch
/// arms inside [`super::run_with_parse_cache`], instead of going through the
/// [`perry_codegen::resolve_target_triple`] alias table. Each literal appears
/// exactly once, here; the dispatch and [`validate_explicit_target`] both read
/// these lists so backend target coverage cannot drift (#13717).
pub(super) const WEB_LEGACY_TARGET_NAMES: &[&str] = &[super::super::web_target::WEB_LEGACY];
pub(super) const WEB_PAGE_TARGET: &str = super::super::web_target::WEB;

/// Which `perry-host.js` the module of a web page needs.
#[derive(Clone, Copy)]
pub(super) enum WebHost {
    #[cfg_attr(not(feature = "target-wasi"), expect(dead_code))]
    Plain,
    /// The program draws through `perry/ui`.
    Dom,
    /// The program is constant output (`tiny_program`).
    Tiny,
}
pub(super) const IOS_WIDGET_TARGET_NAMES: &[&str] = &["ios-widget", "ios-widget-simulator"];
pub(super) const WATCHOS_WIDGET_TARGET_NAMES: &[&str] =
    &["watchos-widget", "watchos-widget-simulator"];
pub(super) const ANDROID_WIDGET_TARGET_NAMES: &[&str] = &["android-widget"];
pub(super) const WEAROS_TILE_TARGET_NAMES: &[&str] = &["wearos-tile"];

const BACKEND_TARGET_NAME_GROUPS: &[&[&str]] = &[
    WEB_LEGACY_TARGET_NAMES,
    &[WEB_PAGE_TARGET],
    IOS_WIDGET_TARGET_NAMES,
    WATCHOS_WIDGET_TARGET_NAMES,
    ANDROID_WIDGET_TARGET_NAMES,
    WEAROS_TILE_TARGET_NAMES,
];

/// #13717: reject an unknown explicit `--target NAME` before anything is
/// compiled. `resolve_target_triple` returns `None` for unrecognized names, and
/// every consumer then fell through to the host triple (e.g. a misspelled
/// Linux target on an arm64 Mac emitted Mach-O arm64 objects). A name is
/// accepted when it is a `perry_codegen::TARGET_NAMES` alias (a feature-gated
/// one like `wasi` is still known; the resolver rejects it later, with the
/// right diagnostic) or is dispatched to a dedicated backend. Absence of
/// `--target` keeps the host default, unchanged.
pub(super) fn validate_explicit_target(target: Option<&str>) -> Result<()> {
    let Some(name) = target else {
        return Ok(());
    };
    let is_backend_target = BACKEND_TARGET_NAME_GROUPS
        .iter()
        .flat_map(|group| group.iter())
        .any(|known| *known == name);
    if is_backend_target || perry_codegen::TARGET_NAMES.contains(&name) {
        return Ok(());
    }
    let mut supported = perry_codegen::TARGET_NAMES.to_vec();
    supported.extend(
        BACKEND_TARGET_NAME_GROUPS
            .iter()
            .flat_map(|group| group.iter())
            .copied(),
    );
    let close = supported
        .iter()
        .map(|known| (levenshtein(name, known), known))
        .min()
        .filter(|(edits, _)| *edits <= 2)
        .map_or(String::new(), |(_, known)| {
            format!(" Did you mean `{known}`?")
        });
    bail!(
        "--target '{name}': unknown target name.{close}\nSupported targets: {}.",
        supported.join(", "),
    )
}

/// `--brotli` writes `.br` copies of a web page and nothing else.
pub(super) fn validate_brotli(brotli: bool, target: Option<&str>) -> Result<()> {
    match target {
        _ if !brotli => Ok(()),
        Some(WEB_PAGE_TARGET) => Ok(()),
        other => bail!(
            "--brotli only applies to --target {WEB_PAGE_TARGET}, but --target is '{}'. \
             Drop --brotli, or build a web page.",
            other.unwrap_or("the host default")
        ),
    }
}

#[cfg(test)]
mod explicit_target_validation_tests {
    use super::{BACKEND_TARGET_NAME_GROUPS, validate_brotli, validate_explicit_target};

    #[test]
    fn brotli_is_only_accepted_for_a_web_runtime_page() {
        assert!(validate_brotli(false, Some("linux")).is_ok());
        assert!(validate_brotli(true, Some("web")).is_ok());
        for target in [Some("web-legacy"), Some("linux"), None] {
            let err = validate_brotli(true, target).unwrap_err().to_string();
            assert!(
                err.contains("--brotli") && err.contains("--target web,"),
                "{err}"
            );
        }
    }

    // Issue #13717: an unrecognized explicit --target must not fall through to
    // the host triple (e.g. Mach-O arm64 objects for linux-x86_64 misspellings
    // on an arm64 Mac). Misspellings must be rejected independently of what
    // the compile host happens to be — hence no host-related assumptions here.
    #[test]
    fn unknown_explicit_target_names_are_rejected() {
        for bad in [
            "linux-x86_64-typo",
            "linuxx",
            "linux_win64",
            "macoz",
            "windows11",
        ] {
            let err = validate_explicit_target(Some(bad)).unwrap_err().to_string();
            assert!(err.contains(bad), "error must name the bad value: {err}");
            // The diagnostic must list the accepted names, so a typo can be
            // self-corrected without reading docs.
            assert!(
                err.contains("linux-x86_64"),
                "error must list targets: {err}"
            );
        }
    }

    // Union pin: every name on either side of the gate (resolver aliases and
    // backend dispatch names) must be accepted. A target added to one side
    // without the other then fails here instead of silently turning into "an
    // unknown target at the CLI".
    #[test]
    fn every_documented_target_name_is_accepted_by_the_gate() {
        for name in perry_codegen::TARGET_NAMES.iter().chain(
            BACKEND_TARGET_NAME_GROUPS
                .iter()
                .flat_map(|group| group.iter()),
        ) {
            assert!(validate_explicit_target(Some(*name)).is_ok(), "{name}");
        }
    }

    // Regression specific to this fix: dispatch-only targets resolve to `None`
    // in `resolve_target_triple` and must NOT be rejected for it.
    #[test]
    fn dispatch_only_target_names_are_not_rejected() {
        assert!(validate_explicit_target(Some("web")).is_ok());
        assert!(validate_explicit_target(Some("web-legacy")).is_ok());
        assert!(validate_explicit_target(Some("wearos-tile")).is_ok());
    }

    // The gate sees resolved names; every name `web_target` knows must resolve
    // to one the gate accepts.
    #[test]
    fn every_browser_spelling_resolves_to_a_name_the_gate_accepts() {
        for typed in ["web", "web-runtime", "wasm", "web-legacy"] {
            let resolved = crate::commands::compile::web_target::resolve(typed).unwrap();
            assert!(
                validate_explicit_target(Some(resolved.name)).is_ok(),
                "{typed}"
            );
        }
        for old in ["web-runtime", "wasm"] {
            assert!(validate_explicit_target(Some(old)).is_err(), "{old}");
        }
    }

    #[test]
    fn web_never_dispatches_to_the_previous_backend() {
        assert_eq!(super::WEB_LEGACY_TARGET_NAMES, ["web-legacy"]);
        let needs = super::super::WEB_NEEDS_WASI;
        assert!(needs.contains("target-wasi") && needs.contains("npm install -g @perryts/perry"));
        assert!(needs.contains("cargo build --release -p perry --features target-wasi"));
    }

    #[test]
    fn absent_and_known_target_names_are_accepted() {
        assert!(validate_explicit_target(None).is_ok());
        for name in [
            "linux",
            "linux-x86_64",
            "linux-arm64",
            "wasi",
            "wasip1",
            "web",
            "web-legacy",
            "ios-widget",
            "watchos-widget-simulator",
            "wearos-tile",
        ] {
            assert!(validate_explicit_target(Some(name)).is_ok(), "{name}");
        }
    }
}
