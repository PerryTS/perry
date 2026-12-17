//! The two WASI flavours behind `--target wasi` and `--wasi-preview`.
//!
//! One helper owns the CLI name and the Rust/clang triple, so every driver
//! arm asks `Flavour::from_target` instead of matching target literals.
//! [`resolve`] folds every spelling and `--wasi-preview` into those two
//! names before the driver reads `--target`.

/// Which WASI generation a build targets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Flavour {
    /// `--target wasi`: a WASI 0.2 component.
    P2,
    /// `--target wasi --wasi-preview 1`: a WASI preview1 core module.
    P1,
}

impl Flavour {
    /// The flavour a `--target` name selects; `None` for every other target.
    pub(crate) fn from_target(target: &str) -> Option<Self> {
        match target {
            "wasi" => Some(Self::P2),
            "wasip1" => Some(Self::P1),
            _ => None,
        }
    }

    /// The `--target` name.
    #[cfg(feature = "target-wasi")]
    pub(crate) fn target(self) -> &'static str {
        self.cli_name()
    }

    /// The `--target` name, in every build: [`resolve`] folds
    /// spellings into it even when the compiler lacks `target-wasi`, so such a
    /// build reports the same "not compiled in" error for every spelling.
    fn cli_name(self) -> &'static str {
        match self {
            Self::P2 => "wasi",
            Self::P1 => "wasip1",
        }
    }

    /// The preview number `--wasi-preview` names.
    fn preview(self) -> u8 {
        match self {
            Self::P2 => 2,
            Self::P1 => 1,
        }
    }

    /// The Rust and clang target triple. The runtime archive is built for it
    /// and found under `target/<triple>/release`, so the flavours never share
    /// an artifact directory.
    pub(crate) fn triple(self) -> &'static str {
        match self {
            Self::P2 => "wasm32-wasip2",
            Self::P1 => "wasm32-wasip1",
        }
    }
}

/// A compiler built without `target-wasi` cannot emit or link a WASI module:
/// the triple does not resolve, so the driver would compile for the host and
/// fail at link. Every target [`Flavour::from_target`] names needs the feature,
/// so this is the one place that says so. Call it with the resolved target.
pub(crate) fn require_support(target: Option<&str>) -> anyhow::Result<()> {
    require_support_for(target, cfg!(feature = "target-wasi"))
}

fn require_support_for(target: Option<&str>, compiled_in: bool) -> anyhow::Result<()> {
    match target.filter(|_| !compiled_in) {
        Some(name) if Flavour::from_target(name).is_some() => anyhow::bail!(
            "--target {name} needs a Perry build with WASI support (the `target-wasi` feature), \
             and this one has none. Install the npm package (`npm install -g @perryts/perry`), \
             or rebuild with `cargo build --release -p perry --features target-wasi`."
        ),
        _ => Ok(()),
    }
}

/// What `--target` and `--wasi-preview` select, as the driver reads it.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Resolved {
    /// The target the driver sees: `wasi` or `wasip1` for a WASI build, the
    /// typed name for any other target.
    pub(crate) target: Option<String>,
    /// Printed on stderr whenever the name was typed.
    pub(crate) warning: Option<&'static str>,
}

const WASIP1_WARNING: &str = "warning: `--target wasip1` is now `--target wasi --wasi-preview 1`; the old name still works and goes away in the next release.";

/// Fold the WASI target spellings and `--wasi-preview` into the two driver
/// names, in one place. `wasi` is WASI 0.2 unless `--wasi-preview 1` selects
/// the preview 1 module; `wasip2` and `wasm32-wasip2` mean `wasi`, and
/// `wasm32-wasip1` means `wasi --wasi-preview 1`, without a warning. The older
/// `wasip1` still means preview 1, with one. A name that contradicts the
/// preview is refused, and so is `--wasi-preview` on any other target. WASI 0.3
/// has no command output yet, so its names fail with a pointer to the outputs
/// that exist instead of being linked as a host executable (#13953).
pub(crate) fn resolve(target: Option<String>, preview: Option<&str>) -> anyhow::Result<Resolved> {
    let wanted = match preview {
        None => None,
        Some("1") => Some(Flavour::P1),
        Some("2") => Some(Flavour::P2),
        Some(other) => anyhow::bail!("--wasi-preview {other}: expected 1 or 2"),
    };
    let (typed, flavour, warning) = match target.as_deref() {
        Some(name @ "wasi") => (name, wanted.unwrap_or(Flavour::P2), None),
        Some(name @ ("wasip2" | "wasm32-wasip2")) => (name, Flavour::P2, None),
        Some(name @ "wasm32-wasip1") => (name, Flavour::P1, None),
        Some(name @ "wasip1") => (name, Flavour::P1, Some(WASIP1_WARNING)),
        Some(name @ ("wasip3" | "wasm32-wasip3")) => anyhow::bail!(
            "--target {name}: Perry cannot emit WASI 0.3 commands yet. Use \
             --target wasi for a WASI 0.2 component, or --target wasi --wasi-preview 1 \
             for a WASI preview 1 module."
        ),
        other => {
            if wanted.is_some() {
                let given = other.map_or("no --target was given".to_string(), |name| {
                    format!("--target is '{name}'")
                });
                anyhow::bail!(
                    "--wasi-preview only applies to --target wasi, but {given}. \
                     Drop --wasi-preview, or build for wasi."
                );
            }
            return Ok(Resolved {
                target,
                warning: None,
            });
        }
    };
    match wanted {
        Some(wanted) if wanted != flavour => anyhow::bail!(
            "--target {typed} is WASI preview {} and contradicts --wasi-preview {}. \
             Use --target wasi --wasi-preview {}, or drop --wasi-preview.",
            flavour.preview(),
            wanted.preview(),
            wanted.preview(),
        ),
        _ => Ok(Resolved {
            target: Some(flavour.cli_name().to_string()),
            warning,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::{require_support_for, resolve, Flavour, WASIP1_WARNING};

    fn got(name: &str, preview: Option<&str>) -> anyhow::Result<(Option<String>, bool)> {
        let r = resolve(Some(name.to_string()), preview)?;
        Ok((r.target, r.warning.is_some()))
    }

    fn ok(name: &str, preview: Option<&str>, target: &str, warned: bool) {
        assert_eq!(
            got(name, preview).unwrap(),
            (Some(target.to_string()), warned),
            "{name} {preview:?}"
        );
    }

    fn refused(name: &str, preview: Option<&str>) -> String {
        got(name, preview).unwrap_err().to_string()
    }

    #[test]
    fn wasi_is_preview_2_unless_preview_1_is_asked_for() {
        for name in ["wasi", "wasip2", "wasm32-wasip2"] {
            ok(name, None, "wasi", false);
            ok(name, Some("2"), "wasi", false);
        }
        ok("wasi", Some("1"), "wasip1", false);
        assert_eq!(Flavour::from_target("wasi"), Some(Flavour::P2));
        assert_eq!(Flavour::from_target("wasip1"), Some(Flavour::P1));
    }

    #[test]
    fn the_preview_1_triple_needs_no_flag_and_warns_nothing() {
        ok("wasm32-wasip1", None, "wasip1", false);
        ok("wasm32-wasip1", Some("1"), "wasip1", false);
    }

    #[test]
    fn wasip1_still_works_with_one_warning_naming_the_new_form() {
        ok("wasip1", None, "wasip1", true);
        ok("wasip1", Some("1"), "wasip1", true);
        assert!(WASIP1_WARNING.contains("--target wasi --wasi-preview 1"));
    }

    #[test]
    fn a_name_that_contradicts_the_preview_is_refused() {
        for (name, preview) in [
            ("wasip1", "2"),
            ("wasm32-wasip1", "2"),
            ("wasip2", "1"),
            ("wasm32-wasip2", "1"),
        ] {
            let err = refused(name, Some(preview));
            assert!(
                err.contains(name) && err.contains("--wasi-preview"),
                "{err}"
            );
        }
    }

    #[test]
    fn the_flag_on_any_other_target_names_the_flag() {
        for name in ["web", "web-legacy", "linux", "ios-simulator"] {
            for preview in ["1", "2"] {
                let err = refused(name, Some(preview));
                assert!(
                    err.contains("--wasi-preview") && err.contains(name),
                    "{err}"
                );
            }
        }
        let err = resolve(None, Some("1")).unwrap_err().to_string();
        assert!(
            err.contains("--wasi-preview") && err.contains("no --target"),
            "{err}"
        );
    }

    #[test]
    fn a_build_without_target_wasi_refuses_every_wasi_target() {
        for name in ["wasi", "wasip1"] {
            let err = require_support_for(Some(name), false)
                .unwrap_err()
                .to_string();
            assert!(
                err.contains(&format!("--target {name}")) && err.contains("--features target-wasi"),
                "{err}"
            );
            assert!(require_support_for(Some(name), true).is_ok(), "{name}");
        }
        for name in ["linux", "web", "ios-simulator"] {
            assert!(require_support_for(Some(name), false).is_ok(), "{name}");
        }
        assert!(require_support_for(None, false).is_ok());
    }

    #[test]
    fn other_targets_pass_through_unchanged() {
        assert_eq!(resolve(None, None).unwrap().target, None);
        for name in ["linux", "web", "wasm", "ios-simulator"] {
            ok(name, None, name, false);
        }
    }

    #[test]
    fn wasi_0_3_names_fail_instead_of_linking_for_the_host() {
        for name in ["wasip3", "wasm32-wasip3"] {
            let err = refused(name, None);
            assert!(
                err.contains("WASI 0.3") && err.contains("--target wasi"),
                "{err}"
            );
        }
    }

    // The object cache is a directory per LLVM triple and the build cache
    // hashes the resolved target name, so the previews share no cached artifact.
    #[cfg(feature = "target-wasi")]
    #[test]
    fn the_previews_never_share_a_cache_key() {
        let triple = |name| perry_codegen::resolve_target_triple(name).unwrap();
        assert_ne!(triple("wasi"), triple("wasip1"));
        assert_ne!(Flavour::P1.triple(), Flavour::P2.triple());
        let preview_1 = resolve(Some("wasi".into()), Some("1")).unwrap().target;
        let alias = resolve(Some("wasip1".into()), None).unwrap().target;
        assert_eq!(preview_1, alias);
        assert_ne!(
            preview_1,
            resolve(Some("wasi".into()), None).unwrap().target
        );
    }
}
