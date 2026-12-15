//! Entry-file resolution + target / device selection for `perry run`.

use super::*;

/// Check if we have the cross-compiled runtime libraries for a target.
/// Use the compiler's lookup so prebuilt installs, compressed archives, and
/// explicit library-directory overrides are available to `run` as well.
pub fn can_compile_locally(target: Option<&str>) -> bool {
    if rust_target_triple(target).is_none() {
        return true; // host build, always available
    }
    crate::commands::compile::find_library("libperry_runtime.a", target).is_some()
}

/// Map perry target names to Rust target triples
pub fn rust_target_triple(target: Option<&str>) -> Option<&'static str> {
    if let Some(android) = crate::commands::compile::android_target::android_target(target) {
        return Some(android.rust_triple);
    }

    match target {
        Some("ios-simulator") => Some("aarch64-apple-ios-sim"),
        Some("ios") => Some("aarch64-apple-ios"),
        Some("visionos-simulator") => Some("aarch64-apple-visionos-sim"),
        Some("visionos") => Some("aarch64-apple-visionos"),
        Some("tvos-simulator") => Some("aarch64-apple-tvos-sim"),
        Some("tvos") => Some("aarch64-apple-tvos"),
        _ => None,
    }
}

/// Resolve the entry TypeScript file
pub fn resolve_entry_file(input: Option<&Path>) -> Result<PathBuf> {
    let project_dir = match input {
        Some(path) if !path.exists() => {
            return Err(anyhow!("File not found: {}", path.display()));
        }
        Some(path) if !path.is_dir() => return Ok(path.to_path_buf()),
        Some(path) => path,
        None => Path::new("."),
    };

    // Try perry.toml
    if let Some(entry) = read_perry_toml_entry(project_dir) {
        if entry.exists() {
            return Ok(entry);
        }
    }

    // Fallback: src/main.ts, then main.ts
    for candidate in &["src/main.ts", "main.ts"] {
        let path = project_dir.join(candidate);
        if path.exists() {
            return Ok(path);
        }
    }

    Err(anyhow!(
        "No input file specified and no main.ts found.\n\
         Usage: perry run <file.ts>\n\
         Or create src/main.ts or main.ts, or set entry in perry.toml"
    ))
}

/// Read entry point from perry.toml if present
fn read_perry_toml_entry(project_dir: &Path) -> Option<PathBuf> {
    let toml_str = std::fs::read_to_string(project_dir.join("perry.toml")).ok()?;
    for line in toml_str.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("entry") {
            if let Some(eq_pos) = trimmed.find('=') {
                let value = trimmed[eq_pos + 1..].trim().trim_matches('"');
                return Some(project_dir.join(value));
            }
        }
    }
    None
}

/// An old spelling of `web`: say so once on stderr, then compile for `web`.
fn typed_web_name(typed: &str) -> String {
    let resolved = web_target::resolve(typed).expect("a browser-target name");
    if let Some(warning) = resolved.warning {
        eprintln!("{warning}");
    }
    resolved.name.to_string()
}

/// Resolve the compilation target and optional device UDID
pub fn resolve_target(
    platform: Option<Platform>,
    args: &RunArgs,
) -> Result<(Option<String>, Option<String>)> {
    match platform {
        Some(Platform::Web) => Ok((Some(web_target::WEB.to_string()), None)),
        Some(Platform::WebRuntime) => Ok((Some(typed_web_name("web-runtime")), None)),
        Some(Platform::Wasm) => Ok((Some(typed_web_name("wasm")), None)),
        Some(Platform::WebLegacy) => Ok((Some(web_target::WEB_LEGACY.to_string()), None)),
        Some(Platform::Android) => {
            let devices = detect_android_devices()?;
            if devices.is_empty() {
                return Err(anyhow!(
                    "No Android devices found. Connect a device or start an emulator, then try again."
                ));
            }
            let serial = if devices.len() == 1 {
                devices[0].udid.clone()
            } else {
                pick_device(&devices, "Android device")?
            };
            Ok((Some("android".to_string()), Some(serial)))
        }
        Some(Platform::Wearos) => {
            // Wear OS runs over adb just like a phone — the connected device is
            // a watch or a Wear emulator. Same detection, but filter to actual
            // watches (`ro.build.characteristics` contains `watch`) so a paired
            // phone on the same adb isn't selected. The `wearos` target string
            // routes packaging to the Wear Gradle template at launch.
            let devices: Vec<DeviceInfo> = detect_android_devices()?
                .into_iter()
                .filter(|d| is_wear_os_device(&d.udid))
                .collect();
            if devices.is_empty() {
                return Err(anyhow!(
                    "No Wear OS devices found. Pair a watch over adb or start a Wear OS emulator, then try again.\n\
                     Create one:  avdmanager create avd -n perry_wear \\\n               \
                     -k \"system-images;android-34;android-wear;arm64-v8a\" -d wearos_large_round\n\
                     Boot it:     emulator -avd perry_wear"
                ));
            }
            let serial = if devices.len() == 1 {
                devices[0].udid.clone()
            } else {
                pick_device(&devices, "Wear OS device")?
            };
            Ok((Some("wearos".to_string()), Some(serial)))
        }
        Some(Platform::Ios) => {
            if let Some(ref udid) = args.simulator {
                return Ok((Some("ios-simulator".to_string()), Some(udid.clone())));
            }
            if let Some(ref udid) = args.device {
                return Ok((Some("ios".to_string()), Some(udid.clone())));
            }

            // Auto-detect: booted simulators + connected devices
            let simulators = detect_booted_simulators().unwrap_or_default();
            let devices = detect_ios_devices().unwrap_or_default();

            let mut all: Vec<(DeviceInfo, &str)> = Vec::new();
            for s in simulators {
                all.push((s, "ios-simulator"));
            }
            for d in devices {
                all.push((d, "ios"));
            }

            if all.is_empty() {
                return Err(anyhow!(
                    "No iOS simulators or devices found.\n\
                     Boot a simulator:  xcrun simctl boot <UDID>\n\
                     Or specify one:    perry run ios --simulator <UDID>"
                ));
            }

            if all.len() == 1 {
                let (dev, target) = all.remove(0);
                return Ok((Some(target.to_string()), Some(dev.udid)));
            }

            // Multiple options: prompt
            let names: Vec<String> = all
                .iter()
                .map(|(d, t)| format!("{} ({})", d.name, t))
                .collect();
            let selection = pick_from_list(&names, "Select iOS target")?;
            let (dev, target) = all.remove(selection);
            Ok((Some(target.to_string()), Some(dev.udid)))
        }
        Some(Platform::Visionos) => {
            if let Some(ref udid) = args.simulator {
                return Ok((Some("visionos-simulator".to_string()), Some(udid.clone())));
            }
            if let Some(ref udid) = args.device {
                return Ok((Some("visionos".to_string()), Some(udid.clone())));
            }

            let simulators = detect_booted_visionos_simulators().unwrap_or_default();

            if simulators.is_empty() {
                return Err(anyhow!(
                    "No Apple Vision Pro simulators found.\n\
                     Boot a simulator:  xcrun simctl boot <UDID>\n\
                     Or specify one:    perry run visionos --simulator <UDID>"
                ));
            }

            if simulators.len() == 1 {
                let dev = simulators.into_iter().next().unwrap();
                return Ok((Some("visionos-simulator".to_string()), Some(dev.udid)));
            }

            let names: Vec<String> = simulators.iter().map(|d| d.name.clone()).collect();
            let selection = pick_from_list(&names, "Select Apple Vision Pro simulator")?;
            let dev = &simulators[selection];
            Ok((
                Some("visionos-simulator".to_string()),
                Some(dev.udid.clone()),
            ))
        }
        Some(Platform::Watchos) => {
            if let Some(ref udid) = args.simulator {
                return Ok((Some("watchos-simulator".to_string()), Some(udid.clone())));
            }
            if let Some(ref udid) = args.device {
                return Ok((Some("watchos".to_string()), Some(udid.clone())));
            }

            // Auto-detect booted Apple Watch simulators
            let simulators = detect_booted_watch_simulators().unwrap_or_default();

            if simulators.is_empty() {
                return Err(anyhow!(
                    "No Apple Watch simulators found.\n\
                     Boot a simulator:  xcrun simctl boot <UDID>\n\
                     Or specify one:    perry run watchos --simulator <UDID>"
                ));
            }

            if simulators.len() == 1 {
                let dev = simulators.into_iter().next().unwrap();
                return Ok((Some("watchos-simulator".to_string()), Some(dev.udid)));
            }

            let names: Vec<String> = simulators.iter().map(|d| d.name.clone()).collect();
            let selection = pick_from_list(&names, "Select Apple Watch simulator")?;
            let dev = &simulators[selection];
            Ok((
                Some("watchos-simulator".to_string()),
                Some(dev.udid.clone()),
            ))
        }
        Some(Platform::Tvos) => {
            if let Some(ref udid) = args.simulator {
                return Ok((Some("tvos-simulator".to_string()), Some(udid.clone())));
            }
            if let Some(ref udid) = args.device {
                return Ok((Some("tvos".to_string()), Some(udid.clone())));
            }

            // Auto-detect booted Apple TV simulators
            let simulators = detect_booted_tv_simulators().unwrap_or_default();

            if simulators.is_empty() {
                return Err(anyhow!(
                    "No Apple TV simulators found.\n\
                     Boot a simulator:  xcrun simctl boot <UDID>\n\
                     Or specify one:    perry run tvos --simulator <UDID>"
                ));
            }

            if simulators.len() == 1 {
                let dev = simulators.into_iter().next().unwrap();
                return Ok((Some("tvos-simulator".to_string()), Some(dev.udid)));
            }

            let names: Vec<String> = simulators.iter().map(|d| d.name.clone()).collect();
            let selection = pick_from_list(&names, "Select Apple TV simulator")?;
            let dev = &simulators[selection];
            Ok((Some("tvos-simulator".to_string()), Some(dev.udid.clone())))
        }
        Some(Platform::Macos) | Some(Platform::Linux) | Some(Platform::Windows) => Ok((None, None)),
        None => Ok((None, None)),
    }
}

#[cfg(test)]
mod tests {
    use super::{can_compile_locally, resolve_entry_file, rust_target_triple};

    #[test]
    fn local_runtime_discovery_uses_install_layouts() {
        const CHILD_TARGET: &str = "PERRY_TEST_LOCAL_RUNTIME_TARGET";
        const CHILD_EXPECTED: &str = "PERRY_TEST_LOCAL_RUNTIME_EXPECTED";
        if let Ok(target) = std::env::var(CHILD_TARGET) {
            let expected = std::env::var(CHILD_EXPECTED).unwrap() == "true";
            // Check the fixture is visible to the linker before checking the
            // run command's decision. No Android SDK or device is needed.
            assert_eq!(
                crate::commands::compile::find_library("libperry_runtime.a", Some(&target))
                    .is_some(),
                expected
            );
            assert_eq!(can_compile_locally(Some(&target)), expected);
            return;
        }

        // Re-execute the test binary from a temporary install, with an empty
        // project directory. This exercises current_exe() and isolates the
        // environment overrides from other tests in this process.
        let install = tempfile::tempdir().unwrap();
        let project = tempfile::tempdir().unwrap();
        let executable = std::env::current_exe().unwrap();
        let installed_exe = install.path().join(executable.file_name().unwrap());
        std::fs::copy(&executable, &installed_exe).unwrap();
        let run = |target: &str, expected: bool, override_dir: Option<(&str, &std::path::Path)>| {
            let mut command = std::process::Command::new(&installed_exe);
            command
                .args([
                    "--exact",
                    "commands::run::entry::tests::local_runtime_discovery_uses_install_layouts",
                    "--nocapture",
                ])
                .current_dir(project.path())
                .env_remove("PERRY_RUNTIME_DIR")
                .env_remove("PERRY_LIB_DIR")
                .env("PERRY_LIB_CACHE_DIR", install.path().join("cache"))
                .env(CHILD_TARGET, target)
                .env(CHILD_EXPECTED, expected.to_string());
            if let Some((name, dir)) = override_dir {
                command.env(name, dir);
            }
            // The copy above held a write fd; a sibling test thread that
            // forked in that window leaves the fd open in its child until the
            // child execs, and exec'ing the copy meanwhile fails with ETXTBSY
            // on Linux. Retry briefly, as cargo does for the same race.
            let output = {
                let mut attempts = 0;
                loop {
                    match command.output() {
                        Err(e)
                            if e.kind() == std::io::ErrorKind::ExecutableFileBusy
                                && attempts < 100 =>
                        {
                            attempts += 1;
                            std::thread::sleep(std::time::Duration::from_millis(20));
                        }
                        other => break other.unwrap(),
                    }
                }
            };
            assert!(
                String::from_utf8_lossy(&output.stdout).contains("running 1 test"),
                "the installed test binary must execute the discovery probe"
            );
            assert!(
                output.status.success(),
                "target={target}, expected={expected}:\n{}\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
        };

        let bundled = install.path().join("aarch64-linux-android/release");
        std::fs::create_dir_all(&bundled).unwrap();
        let runtime = bundled.join("libperry_runtime.a");
        std::fs::write(&runtime, b"!<arch>\n").unwrap();
        run("android", true, None);
        run("wearos", true, None);
        // A different architecture must not pick up the ARM64 archive.
        run("android-x86_64", false, None);

        std::fs::remove_file(&runtime).unwrap();
        run("android", false, None);
        // npm's compressed archive layout goes through the same discovery.
        let compressed = zstd::stream::encode_all(&b"!<arch>\n"[..], 1).unwrap();
        std::fs::write(runtime.with_extension("a.zst"), compressed).unwrap();
        run("android", true, None);

        let overrides = tempfile::tempdir().unwrap();
        std::fs::write(overrides.path().join("libperry_runtime.a"), b"!<arch>\n").unwrap();
        for name in ["PERRY_RUNTIME_DIR", "PERRY_LIB_DIR"] {
            run("android-x86_64", true, Some((name, overrides.path())));
        }

        // Flat Apple bundles use target-suffixed archive names.
        std::fs::write(
            install.path().join("libperry_runtime_ios_sim.a"),
            b"!<arch>\n",
        )
        .unwrap();
        run("ios-simulator", true, None);
        assert!(can_compile_locally(None));
    }

    #[test]
    fn directory_input_resolves_default_entry() {
        let project = tempfile::tempdir().unwrap();
        let entry = project.path().join("src/main.ts");
        std::fs::create_dir_all(entry.parent().unwrap()).unwrap();
        std::fs::write(&entry, "console.log('hello');").unwrap();

        assert_eq!(resolve_entry_file(Some(project.path())).unwrap(), entry);
    }

    #[test]
    fn directory_input_resolves_perry_toml_entry() {
        let project = tempfile::tempdir().unwrap();
        let entry = project.path().join("app/index.ts");
        std::fs::create_dir_all(entry.parent().unwrap()).unwrap();
        std::fs::write(&entry, "console.log('hello');").unwrap();
        std::fs::write(
            project.path().join("perry.toml"),
            "entry = \"app/index.ts\"\n",
        )
        .unwrap();

        assert_eq!(resolve_entry_file(Some(project.path())).unwrap(), entry);
    }

    #[test]
    fn android_x86_64_uses_its_cross_runtime() {
        assert_eq!(
            rust_target_triple(Some("android-x86_64")),
            Some("x86_64-linux-android")
        );
    }
}
