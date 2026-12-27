//! Embed static assets/files into the standalone executable (#5731).
//!
//! Patterns come from three sources, unioned: the `--embed` CLI flag,
//! `perry.embed` in package.json, and `[compile] embed` in perry.toml. Each
//! pattern is a file, a directory (embedded recursively), or a `*`/`**` glob,
//! resolved relative to the project root. The matched files become
//! `(name, abs_path)` pairs where `name` is the project-root-relative path with
//! `/` separators (e.g. `dist/index.html`) — the runtime registry key and the
//! `$perryfs/<name>` virtual-path suffix.
//!
//! [`generate_embedded_asset_object`] emits a C source whose
//! `__attribute__((constructor))` calls `js_register_embedded_asset` once per
//! file before `main` runs (mirroring the embedded-JS object generator), then
//! compiles it to a `.o` that the caller appends to the link line. Each asset's
//! bytes are pulled straight into read-only data with a module-level `.incbin`
//! assembler directive — the file is *referenced*, not re-encoded, so a 5 MB
//! image costs ~6 lines of source instead of ~20 MB of octal-escaped string
//! literal. This sidesteps both the quadratic-ish cost of compiling a huge
//! single string literal and the per-literal size caps some toolchains impose,
//! and it keeps binary assets byte-exact. The runtime keeps `&'static` slices
//! into the resulting `.rodata` (no copy).
//!
//! Embedding runs the host C compiler over the generated translation unit and
//! links its object into the executable. Unix-like hosts use `cc` plus a GNU
//! constructor; Windows uses Perry's discovered LLVM clang to emit native COFF
//! and registers through MSVC's `.CRT$XCU` initializer section.

use anyhow::{Result, anyhow};
use perry_parser::reads;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

mod compression;

/// Read loader metadata preserved by unbun. Extensions are not authoritative:
/// Bun can embed `notes.md` using its text loader or its file/Markdown loaders.
/// Validate before graph compilation, so a malformed sidecar fails promptly.
pub(super) fn bunfs_text_modules(root: Option<&Path>) -> Result<std::collections::HashSet<String>> {
    #[derive(serde::Deserialize)]
    struct Manifest {
        version: u32,
        runtime: String,
        modules: Vec<Entry>,
    }
    #[derive(serde::Deserialize)]
    struct Entry {
        path: String,
        extracted_path: String,
        loader: u8,
    }
    let mut text = std::collections::HashSet::new();
    let Some(root) = root else {
        return Ok(text);
    };
    let manifest_path = root.join("unbun-manifest.json");
    let bytes = match fs::read(&manifest_path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(text),
        Err(error) => return Err(anyhow!("cannot read {}: {error}", manifest_path.display())),
    };
    let manifest: Manifest = serde_json::from_slice(&bytes)
        .map_err(|error| anyhow!("invalid {}: {error}", manifest_path.display()))?;
    if manifest.version != 1 || manifest.runtime != "bun" {
        return Err(anyhow!(
            "unsupported unbun manifest version/runtime in {}",
            manifest_path.display()
        ));
    }
    let root = root.canonicalize()?;
    let mut seen = std::collections::HashSet::new();
    for entry in manifest.modules {
        if !seen.insert(entry.path.clone()) {
            return Err(anyhow!(
                "duplicate Bun virtual path in manifest: {}",
                entry.path
            ));
        }
        if entry.loader != 13 {
            continue;
        } // Text-loader discriminant in the version-1 extraction format.
        let relative = Path::new(&entry.extracted_path);
        if relative.as_os_str().is_empty()
            || !relative
                .components()
                .all(|c| matches!(c, std::path::Component::Normal(_)))
        {
            return Err(anyhow!(
                "invalid extracted text-module path: {}",
                entry.extracted_path
            ));
        }
        let mapped = super::resolve::bunfs_mapped_path(&entry.path, &root)
            .ok_or_else(|| anyhow!("invalid Bun text-module virtual path: {}", entry.path))?;
        let extracted = root.join(relative).canonicalize()?;
        if !extracted.starts_with(&root)
            || !extracted.is_file()
            || mapped.canonicalize()? != extracted
        {
            return Err(anyhow!(
                "Bun text-module mapping escapes or disagrees with extracted root: {}",
                entry.path
            ));
        }
        text.insert(entry.path);
    }
    Ok(text)
}

/// Find literal Bun virtual paths in one source module and return every mapped
/// file that should retain that exact runtime name in the standalone binary.
/// Missing literals are left to the calling API's normal ENOENT behavior;
/// module edges receive a focused compile-time diagnostic in the resolver.
pub(super) fn resolve_bunfs_literal_assets(
    source: &str,
    bunfs_root: &Path,
) -> Vec<(String, PathBuf)> {
    static LITERAL_RES: OnceLock<Vec<perry_perex::tooling::Regex>> = OnceLock::new();
    let literal_res = LITERAL_RES.get_or_init(|| {
        vec![
            perry_perex::tooling::Regex::new(r#"\"(/\$bunfs/root/[^\"\\\r\n]+)\""#)
                .expect("double-quoted bunfs path"),
            perry_perex::tooling::Regex::new(r#"'(/\$bunfs/root/[^'\\\r\n]+)'"#)
                .expect("single-quoted bunfs path"),
            perry_perex::tooling::Regex::new(r#"`(/\$bunfs/root/[^`\\$\r\n]+)`"#)
                .expect("template bunfs path"),
        ]
    });
    let canonical_root = match bunfs_root.canonicalize() {
        Ok(root) => root,
        Err(_) => return Vec::new(),
    };
    let mut assets = std::collections::BTreeMap::new();
    for literal_re in literal_res {
        for captures in literal_re.captures_iter(source) {
            let Some(path_match) = captures.get(1) else {
                continue;
            };
            let virtual_path = path_match.as_str();
            let Some(mapped) = super::resolve::bunfs_mapped_path(virtual_path, &canonical_root)
            else {
                continue;
            };
            let Ok(canonical) = mapped.canonicalize() else {
                continue;
            };
            if canonical.is_file() && canonical.starts_with(&canonical_root) {
                assets.insert(virtual_path.to_string(), canonical);
            }
        }
    }
    assets.into_iter().collect()
}

/// Collect the embed patterns from the CLI flag plus `perry.embed`
/// (package.json) and `[compile] embed` (perry.toml) under `project_root`,
/// expand them against `project_root`, and return de-duplicated, sorted
/// `(name, absolute_path)` pairs.
pub(super) fn resolve_embedded_assets(
    cli_patterns: &[String],
    project_root: &Path,
) -> Result<Vec<(String, PathBuf)>> {
    let mut patterns: Vec<String> = cli_patterns.to_vec();
    patterns.extend(read_package_json_embed(project_root));
    patterns.extend(read_perry_toml_embed(project_root));

    let mut assets: Vec<(String, PathBuf)> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for pattern in &patterns {
        for path in expand_pattern(pattern, project_root)? {
            let name = match relative_name(&path, project_root) {
                Some(n) => n,
                None => continue,
            };
            if seen.insert(name.clone()) {
                assets.push((name, path));
            }
        }
    }
    assets.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(assets)
}

/// `perry.embed` from `<project_root>/package.json` (array of strings).
fn read_package_json_embed(project_root: &Path) -> Vec<String> {
    let path = project_root.join("package.json");
    let Ok(text) = reads::read_to_string(&path) else {
        return Vec::new();
    };
    let Ok(json) = serde_json::from_str::<serde_json::Value>(&text) else {
        return Vec::new();
    };
    json.get("perry")
        .and_then(|p| p.get("embed"))
        .and_then(|e| e.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// `[compile] embed` from `<project_root>/perry.toml` (array of strings).
fn read_perry_toml_embed(project_root: &Path) -> Vec<String> {
    let path = project_root.join("perry.toml");
    let Ok(text) = reads::read_to_string(&path) else {
        return Vec::new();
    };
    let Ok(toml) = text.parse::<toml::Value>() else {
        return Vec::new();
    };
    toml.get("compile")
        .and_then(|c| c.get("embed"))
        .and_then(|e| e.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// Expand one pattern (file / directory / glob) into a list of concrete files.
fn expand_pattern(pattern: &str, project_root: &Path) -> Result<Vec<PathBuf>> {
    let trimmed = pattern.trim_start_matches("./");
    let abs = if Path::new(pattern).is_absolute() {
        PathBuf::from(pattern)
    } else {
        project_root.join(trimmed)
    };

    // Plain path (no wildcards): a file embeds itself; a directory embeds all
    // files beneath it.
    if !has_wildcard(pattern) {
        if abs.is_file() {
            return Ok(vec![abs]);
        }
        if abs.is_dir() {
            return Ok(walk_files(&abs));
        }
        // Missing path — not fatal; skip with no match (a glob that matches
        // nothing is also non-fatal). Caller-visible "embedded N files" makes
        // an empty result obvious.
        return Ok(Vec::new());
    }

    // Glob: split into the longest wildcard-free base dir and the wildcard
    // remainder, walk the base, and match each file's relative segments.
    let (base, rest) = split_glob_base(trimmed);
    let base_dir = project_root.join(&base);
    if !base_dir.is_dir() {
        return Ok(Vec::new());
    }
    let pat_segments: Vec<&str> = rest.split('/').filter(|s| !s.is_empty()).collect();
    let mut out = Vec::new();
    for file in walk_files(&base_dir) {
        let Ok(rel) = file.strip_prefix(&base_dir) else {
            continue;
        };
        let rel_segments: Vec<String> = rel
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect();
        let rel_refs: Vec<&str> = rel_segments.iter().map(String::as_str).collect();
        if glob_match(&pat_segments, &rel_refs) {
            out.push(file);
        }
    }
    Ok(out)
}

fn has_wildcard(s: &str) -> bool {
    s.contains('*') || s.contains('?')
}

/// Split a glob pattern into `(base_without_wildcards, remainder)`. e.g.
/// `dist/assets/**/*.png` → (`dist/assets`, `**/*.png`).
fn split_glob_base(pattern: &str) -> (String, String) {
    let segments: Vec<&str> = pattern.split('/').collect();
    let mut base = Vec::new();
    let mut idx = 0;
    while idx < segments.len() && !has_wildcard(segments[idx]) {
        base.push(segments[idx]);
        idx += 1;
    }
    let rest: Vec<&str> = segments[idx..].to_vec();
    (base.join("/"), rest.join("/"))
}

/// Recursively collect all regular files under `dir`, sorted for determinism.
fn walk_files(dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = walkdir::WalkDir::new(dir)
        .follow_links(false)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_file())
        .map(|e| e.into_path())
        .collect();
    out.sort();
    out
}

/// Match glob pattern segments against path segments. `**` matches zero or more
/// path segments; within a segment, `*` matches any run of non-`/` chars and
/// `?` matches a single char.
fn glob_match(pat: &[&str], path: &[&str]) -> bool {
    match pat.split_first() {
        None => path.is_empty(),
        Some((&"**", rest)) => {
            // `**` consumes 0..=path.len() leading segments.
            (0..=path.len()).any(|i| glob_match(rest, &path[i..]))
        }
        Some((seg, rest)) => match path.split_first() {
            Some((first, prest)) if segment_match(seg, first) => glob_match(rest, prest),
            _ => false,
        },
    }
}

/// Match a single path segment against a single pattern segment containing
/// `*` / `?` wildcards.
fn segment_match(pat: &str, text: &str) -> bool {
    let p: Vec<char> = pat.chars().collect();
    let t: Vec<char> = text.chars().collect();
    fn rec(p: &[char], t: &[char]) -> bool {
        match p.split_first() {
            None => t.is_empty(),
            Some(('*', prest)) => (0..=t.len()).any(|i| rec(prest, &t[i..])),
            Some(('?', prest)) => !t.is_empty() && rec(prest, &t[1..]),
            Some((c, prest)) => match t.split_first() {
                Some((tc, trest)) if tc == c => rec(prest, trest),
                _ => false,
            },
        }
    }
    rec(&p, &t)
}

/// Project-root-relative name with `/` separators, e.g. `dist/index.html`.
///
/// Canonicalizes both the candidate and the project root before stripping so a
/// pattern that escapes the root (`--embed ../secret.txt`, or a symlink out of
/// the tree) is rejected (`None`) rather than producing a `../`-laden key.
fn relative_name(path: &Path, project_root: &Path) -> Option<String> {
    let root = project_root.canonicalize().ok()?;
    let abs = path.canonicalize().ok()?;
    let rel = abs.strip_prefix(&root).ok()?;
    let name = rel
        .components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/");
    if name.is_empty() { None } else { Some(name) }
}

/// Emit and compile the embedded-asset registration object. The `.o` calls
/// `js_register_embedded_asset` (a perry-runtime symbol) once per file from a
/// startup constructor. Static libraries also use this object as an explicit
/// link anchor, including when the archive contains no assets.
pub(super) fn generate_embedded_asset_object(
    assets: &[(String, PathBuf)],
    output_dir: &Path,
    text_modules: &std::collections::HashSet<String>,
    bun_platform: bool,
    sea_profile: bool,
    target: Option<&str>,
) -> Result<Option<PathBuf>> {
    // Match the host linker: `cc` emits Mach-O/ELF, while LLVM clang emits
    // MSVC-compatible COFF on Windows. Both integrated assemblers support the
    // `.incbin` payload used below.
    let c_path = output_dir.join("__perry_embedded_assets.c");
    let obj_path = output_dir.join(if cfg!(windows) {
        "__perry_embedded_assets.obj"
    } else {
        "__perry_embedded_assets.o"
    });
    // Node SEA assets are exposed as raw immutable bytes; do not inherit Bun's
    // optional zstd asset packing when both platform modes are selected.
    let payloads = compression::prepare(assets, output_dir, bun_platform && !sea_profile)?;
    let compressed = payloads
        .iter()
        .any(|payload| payload.original_len.is_some());

    // Select assembly syntax and object format from the output target, not the
    // compiler host: a cross-target static library's anchor object must match
    // the architecture and ABI of the generated Perry objects.
    let target_triple = target
        .and_then(perry_codegen::resolve_target_triple)
        .unwrap_or_else(host_target_triple);
    let is_apple = target_triple.contains("apple-");
    let is_windows = target_triple.contains("windows");
    let is_wasm = target_triple.starts_with("wasm32");
    if is_wasm && (!assets.is_empty() || sea_profile) {
        return Err(anyhow!(
            "embedded assets and SEA profiles are not supported for WASI targets"
        ));
    }
    let sym_prefix = if is_apple { "_" } else { "" };
    let rodata_section = if is_apple {
        "__TEXT,__const"
    } else if is_windows {
        ".rdata,\"dr\""
    } else {
        ".rodata"
    };

    let mut c = String::new();
    c.push_str("// Referenced by static-library module entrypoints so archive linkers\n");
    c.push_str("// extract this member even though asset registration is a constructor.\n");
    c.push_str("void perry_embedded_assets_link_anchor(void) {}\n\n");
    c.push_str("// Auto-generated by Perry — embedded asset table (#5731).\n");
    c.push_str("// Each asset's bytes are pulled straight into read-only data via a\n");
    c.push_str("// module-level `.incbin` (no source-level byte expansion, so multi-MB\n");
    c.push_str("// binary assets compile in constant time). A startup constructor then\n");
    c.push_str("// registers them into the runtime registry before `main`.\n");
    c.push_str("#include <stddef.h>\n\n");
    c.push_str("extern void js_register_embedded_asset(const char *name, size_t name_len, const char *bytes, size_t bytes_len);\n\n");
    if sea_profile {
        c.push_str("extern void js_register_sea_profile(void);\n\n");
    }
    if !text_modules.is_empty() {
        c.push_str("extern void js_register_embedded_text_asset(const char *name, size_t name_len, const char *bytes, size_t bytes_len);\n\n");
    }
    if compressed {
        c.push_str("#include <stdint.h>\n#include <stdio.h>\n#include <stdlib.h>\n");
        c.push_str("extern int32_t js_register_embedded_zstd_asset_lazy(const char *, size_t, const char *, size_t, size_t, uint32_t);\n");
    }

    for (idx, (name, path)) in assets.iter().enumerate() {
        // Names are tiny — keep them as ASCII-clean C string literals.
        let name_lit = c_byte_literal(name.as_bytes());
        writeln!(
            c,
            "static const char PERRY_ASSET_NAME_{idx}[] = {name_lit};"
        )
        .ok();
        writeln!(
            c,
            "static const size_t PERRY_ASSET_NAME_LEN_{idx} = {};",
            name.len()
        )
        .ok();

        // Bytes come from the file itself via `.incbin`, bracketed by a start
        // and end label so the C side recovers the length as a link-time
        // constant (end − start). `.incbin` needs an unambiguous path, so feed
        // it the canonical absolute path.
        let abs = payloads[idx]
            .path
            .canonicalize()
            .map_err(|e| anyhow!("failed to resolve embed asset {}: {}", path.display(), e))?;
        // Keep compressed bytes out of the old raw-data symbol namespace.
        let kind = if payloads[idx].original_len.is_some() {
            "ZSTD_"
        } else {
            ""
        };
        let start = format!("{sym_prefix}PERRY_ASSET_{kind}DATA_{idx}");
        let end = format!("{sym_prefix}PERRY_ASSET_{kind}END_{idx}");
        // Assembler-level escape for the path inside `.incbin "..."`; `asm_line`
        // adds the C-string-literal escaping on top.
        let asm_path = abs
            .to_string_lossy()
            .replace('\\', "\\\\")
            .replace('"', "\\\"");
        c.push_str("__asm__(\n");
        c.push_str(&asm_line(&format!(".section {rodata_section}")));
        c.push_str(&asm_line(&format!(".globl {start}")));
        c.push_str(&asm_line(&format!("{start}:")));
        c.push_str(&asm_line(&format!(".incbin \"{asm_path}\"")));
        c.push_str(&asm_line(&format!(".globl {end}")));
        c.push_str(&asm_line(&format!("{end}:")));
        c.push_str(");\n");
        writeln!(c, "extern const char PERRY_ASSET_{kind}DATA_{idx}[];").ok();
        writeln!(c, "extern const char PERRY_ASSET_{kind}END_{idx}[];").ok();
    }

    // Register before `main`'s `js_runtime_init`. Unix hosts use a priority
    // constructor; Windows uses the CRT's user-initializer range.
    if assets.is_empty() && !sea_profile {
        // Keep this member small: an anchor-only archive object has no startup
        // constructor and pulls in no embedded-asset runtime symbols.
    } else if cfg!(windows) {
        c.push_str("static void __cdecl perry_register_embedded_assets(void);\n");
        c.push_str("typedef void (__cdecl *perry_embedded_ctor_fn)(void);\n");
        c.push_str("#pragma section(\".CRT$XCU\", read)\n");
        c.push_str("#pragma comment(linker, \"/include:PERRY_EMBEDDED_ASSETS_CTOR\")\n");
        c.push_str("__declspec(allocate(\".CRT$XCU\")) perry_embedded_ctor_fn PERRY_EMBEDDED_ASSETS_CTOR = perry_register_embedded_assets;\n");
        c.push_str("static void __cdecl perry_register_embedded_assets(void) {\n");
    } else {
        c.push_str("__attribute__((constructor(101)))\n");
        c.push_str("static void perry_register_embedded_assets(void) {\n");
    }
    if sea_profile {
        c.push_str("    js_register_sea_profile();\n");
    }
    for idx in 0..assets.len() {
        if let Some(original_len) = payloads[idx].original_len {
            let text = u32::from(text_modules.contains(&assets[idx].0));
            writeln!(c, "    if (!js_register_embedded_zstd_asset_lazy(PERRY_ASSET_NAME_{idx}, PERRY_ASSET_NAME_LEN_{idx}, PERRY_ASSET_ZSTD_DATA_{idx}, (size_t)(PERRY_ASSET_ZSTD_END_{idx} - PERRY_ASSET_ZSTD_DATA_{idx}), {original_len}, {text})) {{ fputs(\"Corrupt compressed embedded asset\\n\", stderr); _Exit(74); }}").ok();
            continue;
        }
        let register = if text_modules.contains(&assets[idx].0) {
            "js_register_embedded_text_asset"
        } else {
            "js_register_embedded_asset"
        };
        writeln!(
            c,
            "    {register}(PERRY_ASSET_NAME_{idx}, PERRY_ASSET_NAME_LEN_{idx}, PERRY_ASSET_DATA_{idx}, (size_t)(PERRY_ASSET_END_{idx} - PERRY_ASSET_DATA_{idx}));"
        )
        .ok();
    }
    if !assets.is_empty() || sea_profile {
        c.push_str("}\n");
    }

    fs::write(&c_path, &c)?;

    let cross_target = target.is_some();
    let compiler = if is_windows || cross_target {
        perry_codegen::linker::find_clang().ok_or_else(|| {
            anyhow!(
                "clang is required to embed assets for Windows or cross-target builds; install LLVM or set \
                 PERRY_LLVM_CLANG to a clang 22 executable"
            )
        })?
    } else {
        PathBuf::from("cc")
    };
    let mut command = Command::new(&compiler);
    if cross_target {
        command.arg("-target").arg(&target_triple);
    }
    let status = command
        .arg("-c")
        .arg(&c_path)
        .arg("-O0")
        .arg("-o")
        .arg(&obj_path)
        .status()
        .map_err(|e| {
            anyhow!(
                "failed to invoke {} for embedded assets: {}",
                compiler.display(),
                e
            )
        })?;
    if !status.success() {
        return Err(anyhow!(
            "{} failed to compile embedded asset table ({})",
            compiler.display(),
            c_path.display()
        ));
    }
    Ok(Some(obj_path))
}

fn host_target_triple() -> String {
    let arch = std::env::consts::ARCH;
    if cfg!(target_os = "macos") {
        format!("{arch}-apple-macosx")
    } else if cfg!(target_os = "windows") {
        format!("{arch}-pc-windows-msvc")
    } else if cfg!(target_os = "linux") {
        format!("{arch}-unknown-linux-gnu")
    } else {
        format!("{arch}-unknown-{}", std::env::consts::OS)
    }
}

/// Render one line of assembler as a C string literal for a module-level
/// `__asm__(...)` block: C-escape `"`/`\`, wrap in quotes, and append the
/// assembler newline (`\n`). e.g. `.globl foo` → `    ".globl foo\n"`.
fn asm_line(line: &str) -> String {
    let mut out = String::with_capacity(line.len() + 8);
    out.push_str("    \"");
    for ch in line.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            _ => out.push(ch),
        }
    }
    out.push_str("\\n\"\n");
    out
}

/// Render arbitrary bytes as a C string literal. Printable ASCII passes
/// through; quotes/backslash/control bytes and everything ≥0x80 use octal
/// escapes, keeping the generated source ASCII-clean and binary-safe (the
/// length is tracked separately, so embedded NULs are fine). Mirrors the
/// `c_string_literal` helper in `targets.rs`.
fn c_byte_literal(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() + 2);
    out.push('"');
    for &b in bytes {
        match b {
            b'"' => out.push_str("\\\""),
            b'\\' => out.push_str("\\\\"),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            b'\t' => out.push_str("\\t"),
            b'?' => out.push_str("\\?"),
            0x20..=0x7E => out.push(b as char),
            _ => {
                let _ = write!(out, "\\{:03o}", b);
            }
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(s: &str) -> Vec<&str> {
        s.split('/').filter(|x| !x.is_empty()).collect()
    }

    #[test]
    fn double_star_matches_any_depth() {
        assert!(glob_match(&seg("**"), &seg("index.html")));
        assert!(glob_match(&seg("**"), &seg("assets/app.js")));
        assert!(glob_match(&seg("**"), &seg("a/b/c/d.png")));
        assert!(glob_match(&seg("**"), &[])); // ** matches zero segments
    }

    #[test]
    fn double_star_with_extension_filter() {
        let p = seg("**/*.png");
        assert!(glob_match(&p, &seg("logo.png")));
        assert!(glob_match(&p, &seg("assets/logo.png")));
        assert!(glob_match(&p, &seg("a/b/logo.png")));
        assert!(!glob_match(&p, &seg("logo.jpg")));
        assert!(!glob_match(&p, &seg("assets/app.js")));
    }

    #[test]
    fn single_star_is_one_segment_only() {
        let p = seg("*.css");
        assert!(glob_match(&p, &seg("main.css")));
        assert!(!glob_match(&p, &seg("nested/main.css")));
    }

    #[test]
    fn question_mark_matches_single_char() {
        assert!(segment_match("a?c", "abc"));
        assert!(!segment_match("a?c", "ac"));
        assert!(!segment_match("a?c", "abbc"));
    }

    #[test]
    fn split_glob_base_separates_static_prefix() {
        assert_eq!(
            split_glob_base("dist/assets/**/*.png"),
            ("dist/assets".to_string(), "**/*.png".to_string())
        );
        assert_eq!(
            split_glob_base("dist/**"),
            ("dist".to_string(), "**".to_string())
        );
        assert_eq!(
            split_glob_base("*.html"),
            (String::new(), "*.html".to_string())
        );
    }

    #[test]
    fn expand_directory_and_glob_resolve_relative_names() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        fs::create_dir_all(root.join("dist/assets")).unwrap();
        fs::write(root.join("dist/index.html"), b"<html>").unwrap();
        fs::write(root.join("dist/assets/app.js"), b"1").unwrap();
        fs::write(root.join("dist/assets/logo.png"), b"PNG").unwrap();

        // Whole directory.
        let all = resolve_embedded_assets(&["./dist".into()], root).unwrap();
        let names: Vec<&str> = all.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(
            names,
            vec![
                "dist/assets/app.js",
                "dist/assets/logo.png",
                "dist/index.html"
            ]
        );

        // Glob with extension filter.
        let pngs = resolve_embedded_assets(&["./dist/**/*.png".into()], root).unwrap();
        let names: Vec<&str> = pngs.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, vec!["dist/assets/logo.png"]);

        // De-dup across overlapping patterns.
        let merged =
            resolve_embedded_assets(&["./dist/**".into(), "./dist/index.html".into()], root)
                .unwrap();
        assert_eq!(merged.len(), 3);
    }

    #[test]
    fn bunfs_literals_keep_names_and_cannot_escape_the_root() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("root");
        fs::create_dir_all(root.join("assets")).unwrap();
        fs::write(root.join("assets/a.bin"), b"A").unwrap();
        fs::write(root.join("assets/b.bin"), b"B").unwrap();

        let source = r#"
const a = "/$bunfs/root/assets/a.bin";
const duplicate = '/$bunfs/root/assets/a.bin';
const b = `/$bunfs/root/assets/b.bin`;
const missing = "/$bunfs/root/assets/missing.bin";
const escape = "/$bunfs/root/../outside.bin";
"#;
        let assets = resolve_bunfs_literal_assets(source, &root);
        let names: Vec<_> = assets.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(
            names,
            vec!["/$bunfs/root/assets/a.bin", "/$bunfs/root/assets/b.bin"]
        );
        assert!(
            assets
                .iter()
                .all(|(_, path)| path.starts_with(root.canonicalize().unwrap()))
        );
    }

    #[test]
    fn bunfs_text_loader_uses_metadata_not_extension() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("text.md"), "# raw Markdown").unwrap();
        fs::write(root.path().join("file.md"), "# file asset").unwrap();
        fs::write(
            root.path().join("unbun-manifest.json"),
            r#"{
            "version":1,"runtime":"bun","modules":[
                {"path":"/$bunfs/root/text.md","extracted_path":"text.md","loader":13},
                {"path":"/$bunfs/root/file.md","extracted_path":"file.md","loader":5}
            ]}"#,
        )
        .unwrap();
        let text = bunfs_text_modules(Some(root.path())).unwrap();
        assert_eq!(
            text,
            std::collections::HashSet::from(["/$bunfs/root/text.md".to_string()])
        );
        fs::write(
            root.path().join("unbun-manifest.json"),
            r#"{
            "version":1,"runtime":"bun","modules":[
                {"path":"/$bunfs/root/text.md","extracted_path":"../outside.md","loader":13}
            ]}"#,
        )
        .unwrap();
        assert!(bunfs_text_modules(Some(root.path())).is_err());
    }

    #[test]
    fn asm_line_escapes_and_appends_newline() {
        assert_eq!(asm_line(".globl foo"), "    \".globl foo\\n\"\n");
        // A path with a quote/backslash gets C-escaped (one more layer on top
        // of the assembler-level escaping the caller already applied).
        assert_eq!(
            asm_line(r#".incbin "a\b""#),
            "    \".incbin \\\"a\\\\b\\\"\\n\"\n"
        );
    }

    #[test]
    fn binary_literal_is_ascii_clean_and_escapes_specials() {
        let lit = c_byte_literal(&[0x00, b'"', b'\\', 0x41, 0xFF]);
        assert_eq!(lit, "\"\\000\\\"\\\\A\\377\"");
        assert!(lit.is_ascii());
    }

    #[test]
    fn staticlib_anchor_object_uses_selected_cross_target_architecture() {
        if perry_codegen::linker::find_clang().is_none() {
            eprintln!("skipping cross-target embed test: clang is unavailable");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let object = generate_embedded_asset_object(
            &[],
            dir.path(),
            &std::collections::HashSet::new(),
            false,
            false,
            Some("linux-aarch64"),
        )
        .unwrap()
        .unwrap();

        // An empty static library still needs the anchor member, and it must
        // be an ELF AArch64 object rather than a host Mach-O object.
        let bytes = fs::read(object).unwrap();
        assert!(bytes.starts_with(b"\x7fELF"), "unexpected object format");
        assert_eq!(u16::from_le_bytes([bytes[18], bytes[19]]), 183);
    }
}
