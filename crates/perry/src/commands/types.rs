//! Types command - generate TypeScript type stubs for Perry built-in modules
//!
//! Writes `.d.ts` declarations into `.perry/types/perry/` so that tsc, tsgo,
//! and IDEs can resolve `import { ... } from "perry/ui"` etc. via the
//! `paths` mapping in `tsconfig.json`.

use anyhow::Result;
use clap::Args;
use std::fs;
use std::path::Path;

use crate::OutputFormat;

#[derive(Args, Debug)]
pub struct TypesArgs {
    /// Project directory
    #[arg(default_value = ".")]
    pub path: std::path::PathBuf,
}

// Canonical `.d.ts` sources, embedded at compile time from `types/perry/`.
const PERRY_UI_DTS: &str = include_str!("../../../../types/perry/ui/index.d.ts");
const PERRY_IOS_DTS: &str = include_str!("../../../../types/perry/ios/index.d.ts");
const PERRY_THREAD_DTS: &str = include_str!("../../../../types/perry/thread/index.d.ts");
const PERRY_GC_DTS: &str = include_str!("../../../../types/perry/gc/index.d.ts");
const PERRY_COMPONENT_DTS: &str = include_str!("../../../../types/perry/component/index.d.ts");
const PERRY_I18N_DTS: &str = include_str!("../../../../types/perry/i18n/index.d.ts");
const PERRY_SYSTEM_DTS: &str = include_str!("../../../../types/perry/system/index.d.ts");
const PERRY_MEDIA_DTS: &str = include_str!("../../../../types/perry/media/index.d.ts");
const PERRY_AUDIO_DTS: &str = include_str!("../../../../types/perry/audio/index.d.ts");
const PERRY_TUI_DTS: &str = include_str!("../../../../types/perry/tui/index.d.ts");
const PERRY_WEBASSEMBLY_DTS: &str = include_str!("../../../../types/perry/webassembly/index.d.ts");
const PERRY_BUILD_DTS: &str = include_str!("../../../../types/perry/build/index.d.ts");
const PERRY_NATIVE_DTS: &str = include_str!("../../../../types/perry/native/index.d.ts");
const PERRY_UPDATER_DTS: &str = include_str!("../../../../types/perry/updater/index.d.ts");

// Auto-generated stdlib `.d.ts` from the API manifest (#465's
// "stretch" deliverable: editor `.d.ts` shipped alongside the
// generated docs). The file at `docs/api/perry.d.ts` is rebuilt
// by `scripts/regen_api_docs.sh` and CI's `api-docs-drift` job
// fails if it's out of sync, so embedding it here is safe — the
// shipped binary always carries a current snapshot.
const PERRY_STDLIB_DTS: &str = include_str!("../../../../docs/api/perry.d.ts");

/// Write Perry type stubs into `<project>/.perry/types/perry/`.
/// Always overwrites — these are generated files.
pub fn write_perry_type_stubs(project_path: &Path, quiet: bool) -> Result<()> {
    let base = project_path.join(".perry").join("types").join("perry");

    let modules: &[(&str, &str)] = &[
        ("ui", PERRY_UI_DTS),
        ("ios", PERRY_IOS_DTS),
        ("thread", PERRY_THREAD_DTS),
        ("gc", PERRY_GC_DTS),
        ("component", PERRY_COMPONENT_DTS),
        ("i18n", PERRY_I18N_DTS),
        ("system", PERRY_SYSTEM_DTS),
        ("media", PERRY_MEDIA_DTS),
        ("audio", PERRY_AUDIO_DTS),
        ("tui", PERRY_TUI_DTS),
        // Issue #76 — WebAssembly host runtime ambient declarations.
        // The file declares `WebAssembly` on the global scope, so it
        // doesn't need to be imported. Lives under `perry/webassembly`
        // alongside the other built-in modules for discoverability.
        ("webassembly", PERRY_WEBASSEMBLY_DTS),
        // Issue #76 — `perry/build` compile-time intrinsics
        // (`embedWasm`). Imported via `import { embedWasm } from "perry/build"`.
        ("build", PERRY_BUILD_DTS),
        // Issue #6827 — stable author-facing aliases over Perry's existing
        // native scalar, POD-layout, and arena intrinsics.
        ("native", PERRY_NATIVE_DTS),
        ("updater", PERRY_UPDATER_DTS),
    ];

    // Each sub-module gets index.d.ts
    for (name, dts) in modules {
        let dir = base.join(name);
        fs::create_dir_all(&dir)?;
        fs::write(dir.join("index.d.ts"), dts)?;
    }

    // The stdlib `.d.ts` covers the Node-compat surface (crypto,
    // fs, http, dotenv, mysql2, …) — every module the user imports
    // by bare name. One file with `declare module "<name>"` blocks;
    // tsc / VSCode picks them all up via the tsconfig `include`
    // emitted by `perry init` (`.perry/types/**/*.d.ts`).
    let stdlib_dir = project_path.join(".perry").join("types").join("stdlib");
    fs::create_dir_all(&stdlib_dir)?;
    fs::write(stdlib_dir.join("index.d.ts"), PERRY_STDLIB_DTS)?;

    if !quiet {
        println!("  Created .perry/types/ (type definitions for your editor)");
    }

    Ok(())
}

pub fn run(args: TypesArgs, format: OutputFormat, _use_color: bool) -> Result<()> {
    let project_path = args.path.canonicalize().unwrap_or(args.path.clone());

    match format {
        OutputFormat::Text => {
            println!("Writing Perry type stubs...\n");
        }
        OutputFormat::Json => {}
    }

    write_perry_type_stubs(&project_path, false)?;

    match format {
        OutputFormat::Text => {
            println!("\nDone! IDEs and tsc can now resolve perry/* imports.");
        }
        OutputFormat::Json => {
            let result = serde_json::json!({
                "success": true,
                "path": project_path.to_string_lossy(),
            });
            println!("{}", serde_json::to_string(&result)?);
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_perry_native_type_stub() {
        let project = tempfile::tempdir().expect("temporary project");
        write_perry_type_stubs(project.path(), true).expect("write type stubs");

        let native_stub = project.path().join(".perry/types/perry/native/index.d.ts");
        let source = fs::read_to_string(native_stub).expect("read native type stub");
        assert!(source.contains("export type i8"));
        assert!(source.contains("export declare function i8(value: number): i8"));
        assert!(source.contains("export type i16"));
        assert!(source.contains("export type u16"));
        assert!(source.contains("export type isize"));
        assert!(source.contains("export type u32"));
        assert!(source.contains("export declare function u32(value: number): u32"));
        assert!(source.contains("export type pod<T>"));
        assert!(source.contains("export declare const NativeArena"));
    }

    /// An ambient `declare module` wins over a file that `paths` names, so the
    /// stdlib stub must not have one for the updater.
    #[test]
    fn the_updater_has_its_own_types() {
        let project = tempfile::tempdir().expect("temporary project");
        write_perry_type_stubs(project.path(), true).expect("write type stubs");

        let types = project.path().join(".perry/types");
        let updater = fs::read_to_string(types.join("perry/updater/index.d.ts")).unwrap();
        for entry in perry_api_manifest::entries_for_module("perry/updater") {
            let declared = format!("export function {}(", entry.name);
            assert!(updater.contains(&declared), "{}", entry.name);
        }
        let stdlib = fs::read_to_string(types.join("stdlib/index.d.ts")).unwrap();
        assert!(!stdlib.contains("declare module \"perry/updater\""));
    }

    #[test]
    fn writes_perry_ios_type_stub() {
        let project = tempfile::tempdir().expect("temporary project");
        write_perry_type_stubs(project.path(), true).expect("write type stubs");

        let ios_stub = project.path().join(".perry/types/perry/ios/index.d.ts");
        let source = fs::read_to_string(ios_stub).expect("read iOS type stub");
        assert!(source.contains("export interface LayoutEnvironment"));
        assert!(source.contains("foundationModelAvailability"));
        assert!(source.contains("Promise<string>"));
    }
}
