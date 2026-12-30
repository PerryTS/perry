use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn perry_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_perry"))
}

fn compile_json(project: &Path, entry: &Path, output: &Path) -> Value {
    compile_json_with_env(project, entry, output, &[])
}

fn compile_json_with_env(
    project: &Path,
    entry: &Path,
    output: &Path,
    envs: &[(&str, &str)],
) -> Value {
    let mut cmd = Command::new(perry_bin());
    cmd.current_dir(project)
        .arg("--format")
        .arg("json")
        .arg("compile")
        .arg(entry)
        .arg("-o")
        .arg(output);
    for (name, value) in envs {
        cmd.env(name, value);
    }
    let out = cmd.output().expect("run perry compile");

    assert!(
        out.status.success(),
        "perry compile failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    let line = stdout
        .lines()
        .rev()
        .find(|line| line.trim_start().starts_with('{'))
        .expect("json line in stdout");
    serde_json::from_str(line).expect("parse compile json")
}

fn run_binary(output: &Path) -> String {
    let out = Command::new(output).output().expect("run compiled binary");
    assert!(
        out.status.success(),
        "compiled binary failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).to_string()
}

fn assert_linked(result: &Value) {
    assert_eq!(result["link_cache"]["linked"], true, "{result}");
    assert_eq!(result["link_cache"]["skipped"], false, "{result}");
}

fn assert_skipped(result: &Value) {
    assert_eq!(result["link_cache"]["linked"], false, "{result}");
    assert_eq!(result["link_cache"]["skipped"], true, "{result}");
}

fn assert_build_cache_hit(result: &Value) {
    assert_eq!(result["build_cache"]["hit"], true, "{result}");
}

fn assert_build_cache_miss(result: &Value, reason: &str) {
    assert_eq!(result["build_cache"]["hit"], false, "{result}");
    assert_eq!(result["build_cache"]["miss_reason"], reason, "{result}");
}

fn assert_codegen_cache(
    result: &Value,
    hits: u64,
    misses: u64,
    path_reuses: u64,
    cache_paths_stored: u64,
    object_temp_writes: u64,
) {
    let cache = &result["codegen_cache"];
    assert_eq!(cache["hits"], hits, "{result}");
    assert_eq!(cache["misses"], misses, "{result}");
    assert_eq!(cache["path_reuses"], path_reuses, "{result}");
    assert_eq!(cache["object_cache_paths_reused"], path_reuses, "{result}");
    assert_eq!(
        cache["object_cache_paths_stored"], cache_paths_stored,
        "{result}"
    );
    assert_eq!(cache["hit_bytes_materialized"], 0, "{result}");
    assert_eq!(cache["object_temp_writes"], object_temp_writes, "{result}");
}

#[test]
fn native_compile_skips_link_on_identical_second_build() {
    let dir = tempfile::tempdir().expect("tempdir");
    let project = dir.path();
    let src = project.join("src");
    let dist = project.join("dist");
    fs::create_dir_all(&src).unwrap();
    fs::create_dir_all(&dist).unwrap();
    fs::write(
        project.join("package.json"),
        "{\"name\":\"link-cache-test\"}\n",
    )
    .unwrap();
    // Keep the changed module behind a side-effect import. A direct imported
    // function call can be specialized into the consumer, in which case a
    // body edit legitimately changes both modules' post-transform HIR and
    // cannot prove the one-hit/one-miss object-cache contract below.
    fs::write(src.join("util.ts"), "console.log('util-41');\n").unwrap();
    fs::write(src.join("main.ts"), "import './util';\nconsole.log(42);\n").unwrap();

    let entry = src.join("main.ts");
    let output = dist.join(format!("app{}", std::env::consts::EXE_SUFFIX));

    let first = compile_json(project, &entry, &output);
    assert_linked(&first);
    assert_build_cache_miss(&first, "manifest-missing");
    assert_codegen_cache(&first, 0, 2, 0, 2, 0);
    let first_bytes = fs::read(&output).expect("first output");
    assert_eq!(run_binary(&output).trim(), "util-41\n42");

    let second = compile_json(project, &entry, &output);
    assert_skipped(&second);
    assert_build_cache_hit(&second);
    assert_eq!(fs::read(&output).expect("second output"), first_bytes);
    assert_eq!(run_binary(&output).trim(), "util-41\n42");

    fs::write(
        project.join("package.json"),
        "{\"name\":\"link-cache-test\",\"version\":\"1.0.1\"}\n",
    )
    .unwrap();
    let config_changed = compile_json(project, &entry, &output);
    assert_build_cache_miss(&config_changed, "config");
    assert_eq!(run_binary(&output).trim(), "util-41\n42");

    let env_changed = compile_json_with_env(project, &entry, &output, &[("PERRY_DEBUG_INIT", "1")]);
    assert_linked(&env_changed);
    assert_build_cache_miss(&env_changed, "env");

    let env_restored = compile_json(project, &entry, &output);
    assert_linked(&env_restored);
    assert_build_cache_miss(&env_restored, "env");
    assert_eq!(run_binary(&output).trim(), "util-41\n42");

    let warm_again = compile_json(project, &entry, &output);
    assert_skipped(&warm_again);
    assert_build_cache_hit(&warm_again);

    fs::write(src.join("util.ts"), "console.log('util-40');\n").unwrap();
    let changed = compile_json(project, &entry, &output);
    assert_linked(&changed);
    assert_build_cache_miss(&changed, "source");
    assert_codegen_cache(&changed, 1, 1, 1, 1, 0);
    assert_eq!(run_binary(&output).trim(), "util-40\n42");

    fs::remove_file(&output).unwrap();
    let missing_output = compile_json(project, &entry, &output);
    assert_linked(&missing_output);
    assert_build_cache_miss(&missing_output, "output");
    assert_codegen_cache(&missing_output, 2, 0, 2, 0, 0);
    assert!(output.exists());
}

/// Where a byte of the archive lies in code and, if it has any, in debug data.
fn code_and_debug_byte(archive: &[u8]) -> (usize, Option<usize>) {
    use object::{Object, ObjectSection, SectionKind};
    let (mut code, mut debug) = (None, None);
    let members = object::read::archive::ArchiveFile::parse(archive).expect("parse archive");
    for member in members.members().flatten() {
        let (base, len) = member.file_range();
        let Ok(file) = object::File::parse(&archive[base as usize..(base + len) as usize]) else {
            continue;
        };
        for section in file.sections() {
            let Some((at, 1..)) = section.file_range() else {
                continue;
            };
            let slot = match section.kind() {
                SectionKind::Text => &mut code,
                SectionKind::Debug => &mut debug,
                _ if section.name().is_ok_and(|name| name.starts_with(".debug_")) => &mut debug,
                _ => continue,
            };
            slot.get_or_insert((base + at) as usize);
        }
    }
    (code.expect("an archive with code"), debug)
}

/// Each compile is a process of its own, so nothing but the archive's bytes can
/// tell that it changed: its size stays and its time is set back.
#[test]
fn a_runtime_archive_changed_in_place_is_noticed() {
    let bin_dir = perry_bin().parent().unwrap().to_path_buf();
    let (runtime, stdlib) = if cfg!(windows) {
        ("perry_runtime.lib", "perry_stdlib.lib")
    } else {
        ("libperry_runtime.a", "libperry_stdlib.a")
    };
    let dir = tempfile::tempdir().expect("tempdir");
    let project = dir.path();
    let sidecar = format!("{runtime}.gc-effects");
    for file in [runtime, stdlib, &sidecar] {
        fs::copy(bin_dir.join(file), project.join(file)).expect("copy a built archive");
    }
    let archive = project.join(runtime);
    let flip = |at: usize| {
        let written = fs::metadata(&archive).unwrap().modified().unwrap();
        let mut bytes = fs::read(&archive).unwrap();
        bytes[at] ^= 1;
        fs::write(&archive, bytes).unwrap();
        let file = fs::File::options().write(true).open(&archive).unwrap();
        file.set_modified(written).unwrap();
    };
    let (code, debug) = code_and_debug_byte(&fs::read(&archive).unwrap());
    let entry = project.join("main.ts");
    fs::write(
        project.join("package.json"),
        "{\"name\":\"archive-test\"}\n",
    )
    .unwrap();
    fs::write(&entry, "console.log(42);\n").unwrap();
    let output = project.join(format!("app{}", std::env::consts::EXE_SUFFIX));
    let compile = |flags: &[&str]| {
        let mut cmd = Command::new(perry_bin());
        cmd.current_dir(project)
            .args(["--format", "json", "compile"])
            .arg(&entry)
            .arg("-o")
            .arg(&output)
            .args(flags)
            .env("PERRY_RUNTIME_DIR", project)
            .env("PERRY_NO_AUTO_OPTIMIZE", "1");
        cmd.output().expect("run perry compile")
    };
    let hit = |flags: &[&str]| {
        let out = compile(flags);
        let stdout = String::from_utf8_lossy(&out.stdout);
        let last = stdout.lines().rev().find(|line| line.starts_with('{'));
        let result: Value = serde_json::from_str(last.unwrap_or_else(|| {
            panic!(
                "no result\n{stdout}\n{}",
                String::from_utf8_lossy(&out.stderr)
            )
        }))
        .unwrap();
        result["build_cache"]["hit"] == true
    };

    // A build without debug data in it stands when only that changes.
    if let Some(debug) = debug {
        assert!(!hit(&["--debug-symbols"]));
        assert!(hit(&["--debug-symbols"]));
        flip(debug);
        assert!(!hit(&["--debug-symbols"]));
        assert!(!hit(&[]));
        flip(debug);
        assert!(hit(&[]));
    } else {
        assert!(!hit(&[]));
        assert!(hit(&[]));
    }

    flip(code);
    let out = compile(&[]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{stderr}");
    assert!(
        stderr.contains("does not describe these archives"),
        "{stderr}"
    );
}

/// Compile `main.ts` with nothing kept between builds but what is in `libs`.
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn compile_with_libs(project: &std::path::Path, flags: &[&str], no_cache: &str) -> (bool, String) {
    let out = Command::new(perry_bin())
        .current_dir(project)
        .args(["compile", "main.ts", "-o", "app"])
        .args(flags)
        .env("PERRY_LIB_CACHE_DIR", project.join("libs"))
        .env("PERRY_NO_AUTO_OPTIMIZE", "1")
        .env("PERRY_DISABLE_BUILD_CACHE", "1")
        .env("PERRY_NO_LINK_CACHE", "1")
        .env("PERRY_NO_CACHE", no_cache)
        .output()
        .expect("run perry compile");
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    (out.status.success(), stderr)
}

/// `body` as perry writes it: after its digest.
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn write_store(store: &std::path::Path, body: &str) {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(body);
    let digest: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    fs::write(store, format!("{digest}\n{body}")).unwrap();
}

/// The link takes the symbols and property names of the archives from an
/// earlier run, and neither takes nor keeps them without a cache.
#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn a_compile_without_a_cache_takes_no_kept_archive_answer() {
    let dir = tempfile::tempdir().expect("tempdir");
    let project = dir.path();
    fs::write(project.join("main.ts"), "console.log(42);\n").unwrap();
    let store = project.join("libs/archive-answers");
    let compile = |flags: &[&str], no_cache: &str| {
        let (built, stderr) = compile_with_libs(project, flags, no_cache);
        assert!(built, "{stderr}");
        stderr.contains("__export_forged")
    };
    assert!(!compile(&["--no-cache"], "0") && !compile(&[], "1"));
    assert!(!store.exists());
    assert!(!compile(&[], "0"));

    // Whole answers that say an archive needs one more export.
    let answers = || {
        fs::read_dir(&store)
            .unwrap()
            .map(|entry| entry.unwrap().path())
    };
    let named = |path: &PathBuf, name: &str| {
        let text = fs::read_to_string(path).unwrap();
        text.lines()
            .nth(1)
            .unwrap()
            .starts_with(&format!("[\"{name}\""))
    };
    assert!(answers().any(|path| named(&path, "atoms")));
    for path in answers().filter(|path| named(path, "symbols")) {
        let text = fs::read_to_string(&path).unwrap();
        let body = text.split_once('\n').unwrap().1;
        let wrong = body.replace("\"undefined\":[", "\"undefined\":[\"__export_forged\",");
        let wrong = wrong.replace(",]", "]");
        assert_ne!(wrong, body);
        write_store(&path, &wrong);
    }
    assert!(compile(&[], "0"));
    assert!(!compile(&["--no-cache"], "0") && !compile(&[], "1"));
}

/// What an earlier run kept about the archives counts, and not without a cache.
#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn a_compile_without_a_cache_takes_no_kept_archive_digest() {
    let dir = tempfile::tempdir().expect("tempdir");
    let project = dir.path();
    fs::write(project.join("main.ts"), "console.log(42);\n").unwrap();
    let compile = |flags: &[&str], no_cache: &str| compile_with_libs(project, flags, no_cache);
    let (built, stderr) = compile(&[], "0");
    assert!(built, "{stderr}");

    // A whole store that says the archive is of another perry.
    let store = project.join("libs/archive-digests");
    let text = fs::read_to_string(&store).expect("the digests of the first compile");
    let body = text.split_once('\n').unwrap().1;
    let wrong = body.replace("version=", "version=0.0.0-");
    assert_ne!(wrong, body);
    write_store(&store, &wrong);

    let (built, stderr) = compile(&[], "0");
    assert!(!built && stderr.contains("0.0.0-"), "{stderr}");
    let (built, stderr) = compile(&["--no-cache"], "0");
    assert!(built, "{stderr}");
    let (built, stderr) = compile(&[], "1");
    assert!(built, "{stderr}");
}

#[test]
fn segment_view_switch_misses_build_and_object_caches() {
    let dir = tempfile::tempdir().expect("tempdir");
    let project = dir.path();
    let output = project.join("app");
    let entry = project.join("main.ts");
    fs::write(
        project.join("package.json"),
        "{\"name\":\"segview-cache-test\"}\n",
    )
    .unwrap();
    fs::write(
        &entry,
        r#"const segmenter = new Intl.Segmenter("en");
for (const { segment } of segmenter.segment("ab")) {
  console.log(segment);
}
"#,
    )
    .unwrap();

    let disabled = compile_json_with_env(project, &entry, &output, &[("PERRY_SEGVIEW", "0")]);
    assert_linked(&disabled);
    assert_build_cache_miss(&disabled, "manifest-missing");
    assert_codegen_cache(&disabled, 0, 1, 0, 1, 0);
    assert_eq!(run_binary(&output), "a\nb\n");

    // This must reach codegen and produce a distinct object. Sabotage:
    // removing PERRY_SEGVIEW from COMPILE_ENV_VARS makes it an erroneous
    // whole-build cache hit, so the assertions below fail before codegen.
    let enabled = compile_json_with_env(project, &entry, &output, &[("PERRY_SEGVIEW", "1")]);
    assert_linked(&enabled);
    assert_build_cache_miss(&enabled, "env");
    assert_codegen_cache(&enabled, 0, 1, 0, 1, 0);
    assert_eq!(run_binary(&output), "a\nb\n");

    let enabled_warm = compile_json_with_env(project, &entry, &output, &[("PERRY_SEGVIEW", "1")]);
    assert_skipped(&enabled_warm);
    assert_build_cache_hit(&enabled_warm);
}
