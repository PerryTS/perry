//! A native-browser compile with whole-program facts needs the host's
//! surface (HOSTSURF finding 2).
//!
//! The facts describe the realm the program runs in. Perry's own realm
//! declares `%Global%` complete and has no `document`, `window` or DOM
//! interface, so a solve over a native-browser program without the host's
//! host-surface manifest proves `globalThis.document` absent, its calls
//! throwing and the listener bodies dead: a miscompile. The host surface is
//! therefore a precondition of facts on this target. Without it the compile
//! stops here; it never falls back to an unknown global.

use anyhow::{bail, Result};
use std::path::PathBuf;

/// Fails a native-browser compile (`--native-browser-code-type`) that runs
/// whole-program facts without a host-surface manifest. `surfaces` are the
/// manifests the link includes for the target.
pub(super) fn require_host_surface(
    native_browser: bool,
    facts_on: bool,
    surfaces: &[PathBuf],
) -> Result<()> {
    if native_browser && facts_on && surfaces.is_empty() {
        bail!(
            "--native-browser-code-type with whole-program facts needs the host's \
             host-surface manifest (host-surface-v1.json), and the link includes none. \
             Without it the facts would read the host's globals (document, window, the DOM \
             interfaces) as absent and miscompile the program. Link the provider that ships \
             its host-surface-v1.json, or compile with PERRY_PROGRAM_FACTS=0."
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::require_host_surface;
    use std::path::PathBuf;

    #[test]
    fn native_browser_with_facts_and_no_surface_is_an_error() {
        let err = require_host_surface(true, true, &[]).unwrap_err().to_string();
        assert!(err.contains("--native-browser-code-type"), "{err}");
        assert!(err.contains("host-surface-v1.json"), "{err}");
    }

    #[test]
    fn other_compiles_pass() {
        let surface = [PathBuf::from("host-surface-v1.json")];
        require_host_surface(true, true, &surface).unwrap();
        require_host_surface(true, false, &[]).unwrap();
        require_host_surface(false, true, &[]).unwrap();
    }
}
