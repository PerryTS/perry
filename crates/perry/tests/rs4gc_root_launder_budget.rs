//! Compile-budget and moving-root witness for the typed root reload boundary.
#![cfg(all(target_arch = "x86_64", target_os = "linux"))]

use std::path::Path;
use std::process::Command;

#[path = "support/gc_verify.rs"]
mod gc_verify;

#[test]
fn typed_root_reload_fits_the_budget_and_preserves_moving_roots() {
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    for (fixture, budget) in [
        // 6200 = 6094 measured + ~2%. Of that, 1264 came with the
        // small-string concat (cc32da9985): each of the 32 `seed + "-N"`
        // sites carries its inline arm (23 instructions before the rewrite)
        // and, because the collecting call now sits on one arm only, one
        // phi per live root at its merge (528 = 1 + 2 + ... + 32). The
        // reloads themselves are unchanged: 39 statepoints, 661
        // gc.relocate, 69 typed reloads with or without the inline arm
        // (PERRY_SMALL_STRINGS=0 measures 4830).
        (
            "tests/parity/language/string/representation/rs4gc-root-launder-budget.ts",
            Some("6200"),
        ),
        (
            "tests/parity/language/function/representation/rs4gc-capture-reload-budget.ts",
            Some("6290"),
        ),
        (
            "tests/parity/language/typed-array/gc/byte-view-binding-identity.ts",
            None,
        ),
    ] {
        let source = workspace.join(fixture);
        let binary = dir.path().join("normalized");
        let oracle = Command::new("node")
            .args(["--no-warnings", "--experimental-strip-types"])
            .arg(&source)
            .output()
            .unwrap();
        assert!(oracle.status.success(), "{:?}", oracle);
        let mut compile_cmd = Command::new(env!("CARGO_BIN_EXE_perry"));
        if let Some(budget) = budget {
            compile_cmd.env("PERRY_LL_RS4GC_MAX_INSTRS", budget);
        } else {
            compile_cmd.env_remove("PERRY_LL_RS4GC_MAX_INSTRS");
        }
        let compile = compile_cmd
            .arg("compile")
            .arg(&source)
            .args(["--no-cache", "-o"])
            .arg(&binary)
            .env("PERRY_NO_AUTO_OPTIMIZE", "1")
            .env("PERRY_SKIP_BUILD", "1")
            .envs(gc_verify::COMPILE_ENV)
            .env("PERRY_WORKSPACE_ROOT", workspace)
            .output()
            .unwrap();
        assert!(
            compile.status.success(),
            "typed reloads must fit an enforced budget:\n{}",
            String::from_utf8_lossy(&compile.stderr)
        );
        for stress in [false, true] {
            let mut run = Command::new(&binary);
            if stress {
                run.env("PERRY_GC_FORCE_EVACUATE", "1")
                    .envs(gc_verify::RUN_ENV)
                    .env("PERRY_GC_PROTECT_FROMSPACE", "1")
                    .env("PERRY_GC_SCHEDULE_SEED", "41")
                    .env("PERRY_GC_SCHEDULE_RATE", "1")
                    .env("PERRY_GC_SCHEDULE_ALLOC_KB", "0");
            }
            let output = run.output().unwrap();
            assert!(
                output.status.success(),
                "stress={stress}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            assert_eq!(output.stdout, oracle.stdout, "stress={stress}");
            if stress {
                gc_verify::assert_output_verified(&output, "stress");
                let diagnostic = String::from_utf8_lossy(&output.stderr);
                assert!(
                    diagnostic.lines().any(|line| {
                        line.starts_with("[gc-copy-minor] ran ")
                            && !line.contains("in_place=true")
                            && line.split_whitespace().any(|field| {
                                field
                                    .strip_prefix("copied_objects=")
                                    .or_else(|| field.strip_prefix("promoted_objects="))
                                    .and_then(|n| n.parse::<usize>().ok())
                                    .is_some_and(|n| n > 0)
                            })
                    }),
                    "the stress arm must actually copy objects:\n{diagnostic}"
                );
            }
        }
    }
}
