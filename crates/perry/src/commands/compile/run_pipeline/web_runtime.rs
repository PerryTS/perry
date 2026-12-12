//! Package an ordinary Preview 1 executable, not the legacy web backend's ABI.
use super::super::wasi_flavour::Flavour;
use super::explicit_target::WEB_RUNTIME;
use super::{CompileArgs, CompileResult, OutputFormat, ParseCache};
use anyhow::{bail, Context, Result};
use std::fs;
use std::io;
use std::path::Path;

const PAGE: &str = r#"<!doctype html>
<html lang="en">
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Perry</title>
<pre id="output" aria-live="polite"></pre>
<script type="module" src="./perry-host.js"></script>
</html>
"#;
const HOST: &str = include_str!("perry-host.js");

// Unlike a single -o file, a directory may already contain the user's site.
fn check_destination(dir: &Path, wasm: &str, host: &str) -> Result<bool> {
    let mut matching_host = false;
    for (name, expected) in [("index.html", PAGE), ("perry-host.js", host)] {
        let path = dir.join(name);
        let meta = match path.symlink_metadata() {
            Ok(meta) => meta,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e.into()),
        };
        if !meta.is_file()
            || meta.len() != expected.len() as u64
            || fs::read(&path)? != expected.as_bytes()
        {
            bail!(
                "web-runtime will not overwrite {}; choose an empty output directory",
                path.display()
            );
        }
        matching_host |= name == "perry-host.js";
    }
    let module = dir.join(wasm);
    match module.symlink_metadata() {
        Ok(meta) if meta.is_file() && (matching_host || dir.join("index.html").try_exists()?) => {
            Ok(matching_host)
        }
        Ok(_) => bail!("web-runtime will not overwrite {}", module.display()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

fn copy_new(source: &Path, destination: &Path) -> io::Result<()> {
    let mut input = fs::File::open(source)?;
    let mut output = fs::File::create_new(destination)?;
    io::copy(&mut input, &mut output)?;
    Ok(())
}

// Some volumes support neither a no-replace rename nor hard links. In that
// case reserve the destination atomically; fs::copy would truncate a racing file.
fn publish_new(source: &Path, destination: &Path) -> io::Result<()> {
    let staged = tempfile::TempPath::try_from_path(source)?;
    match staged.persist_noclobber(destination) {
        Ok(()) => Ok(()),
        Err(e) if e.error.kind() == io::ErrorKind::AlreadyExists => Err(e.error),
        Err(e) => copy_new(&e.path, destination),
    }
}

fn publish(dir: &Path, stage: &Path, wasm: &str, host: &str, owned: bool) -> Result<()> {
    let source = stage.join(wasm);
    let module = dir.join(wasm);
    let replace = check_destination(dir, wasm, host)? && owned;
    // The HTML is identical across apps. Without the matching host, only
    // recover a missing companion if the existing module needs no replacement.
    let reuse = !replace && module.try_exists()?;
    if reuse
        && (module.metadata()?.len() != source.metadata()?.len()
            || fs::read(&module)? != fs::read(&source)?)
    {
        bail!(
            "web-runtime will not overwrite {}; choose an empty output directory",
            module.display()
        );
    }

    // Reserve the module name before installing a host that identifies it.
    if !replace && !reuse {
        publish_new(&source, &module)
            .with_context(|| format!("publishing {}", module.display()))?;
    }

    // Existing companions are checked below, never replaced.
    for (name, contents) in [("perry-host.js", host), ("index.html", PAGE)] {
        let path = stage.join(name);
        fs::write(&path, contents)?;
        if let Err(e) = publish_new(&path, &dir.join(name)) {
            if e.kind() != std::io::ErrorKind::AlreadyExists {
                return Err(e).with_context(|| format!("publishing {}", dir.join(name).display()));
            }
        }
    }
    let still_owned = check_destination(dir, wasm, host)?;
    if !still_owned || !dir.join("index.html").try_exists()? {
        bail!("web-runtime output changed during publication");
    }
    if replace {
        fs::rename(source, module)?;
    }
    Ok(())
}

pub(super) fn compile(
    mut args: CompileArgs,
    parse_cache: Option<&mut ParseCache>,
    format: OutputFormat,
    use_color: bool,
    verbose: u8,
) -> Result<CompileResult> {
    if args.no_link || args.output_type != "executable" {
        bail!("--target web-runtime requires a linked executable");
    }
    let dir = args.output.take().unwrap_or_else(|| "dist".into());
    let stem = args
        .input
        .file_stem()
        .and_then(|s| s.to_str())
        .context("web-runtime requires a UTF-8 input filename")?;
    let wasm = format!("{stem}.wasm");
    let host = HOST.replacen("__PERRY_WASM_FILE__", &serde_json::to_string(&wasm)?, 1);
    fs::create_dir_all(&dir)
        .with_context(|| format!("creating web-runtime output directory {}", dir.display()))?;
    let owned = check_destination(&dir, &wasm, &host)?;

    // A P1 cache hit alone cannot prove that the two companion files still exist.
    let stage = tempfile::tempdir_in(&dir)?;
    args.target = Some(Flavour::P1.target().into());
    args.output = Some(stage.path().join(&wasm));
    let mut result =
        super::compile_target(args, parse_cache, OutputFormat::Json, use_color, verbose)?;
    if result.target == "module-graph" {
        return Ok(result);
    }

    publish(&dir, stage.path(), &wasm, &host, owned)?;
    result.target = WEB_RUNTIME.into();
    result.output_path = dir.join("index.html");
    match format {
        OutputFormat::Text => println!("Wrote web-runtime page: {}", result.output_path.display()),
        OutputFormat::Json => println!(
            "{}",
            serde_json::json!({
                "target": result.target, "output": result.output_path
            })
        ),
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exclusive_copy_creates_missing_files_but_never_truncates_a_competing_file() {
        let dir = tempfile::tempdir().unwrap();
        let staged = dir.path().join("staged");
        let output = dir.path().join("app.wasm");
        fs::write(&staged, b"\0asm\xff").unwrap();
        copy_new(&staged, &output).unwrap();
        assert_eq!(fs::read(&output).unwrap(), b"\0asm\xff");

        fs::write(&output, b"edited").unwrap();
        assert_eq!(
            copy_new(&staged, &output).unwrap_err().kind(),
            std::io::ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read(&output).unwrap(), b"edited");
    }

    #[test]
    fn a_generic_page_cannot_authorize_replacing_an_unrelated_module() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let stage = tempfile::tempdir_in(root).unwrap();
        fs::write(stage.path().join("app.wasm"), b"compiled").unwrap();
        fs::write(root.join("app.wasm"), b"previous").unwrap();
        assert!(check_destination(root, "app.wasm", HOST).is_err());
        fs::write(root.join("index.html"), PAGE).unwrap();
        let owned = check_destination(root, "app.wasm", HOST).unwrap();
        assert!(publish(root, stage.path(), "app.wasm", HOST, owned).is_err());
        assert_eq!(fs::read(root.join("app.wasm")).unwrap(), b"previous");
        assert!(!root.join("perry-host.js").exists());
    }

    #[test]
    fn edits_during_compilation_survive_publication() {
        for name in ["index.html", "perry-host.js"] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            let stage = tempfile::tempdir_in(root).unwrap();
            fs::write(root.join("index.html"), PAGE).unwrap();
            fs::write(root.join("perry-host.js"), HOST).unwrap();
            fs::write(root.join("app.wasm"), b"previous").unwrap();
            let owned = check_destination(root, "app.wasm", HOST).unwrap();
            fs::write(root.join(name), "edited").unwrap();
            fs::write(stage.path().join("app.wasm"), b"compiled").unwrap();
            assert!(publish(root, stage.path(), "app.wasm", HOST, owned).is_err());
            assert_eq!(fs::read(root.join(name)).unwrap(), b"edited");
            assert_eq!(fs::read(root.join("app.wasm")).unwrap(), b"previous");
        }
    }
}
