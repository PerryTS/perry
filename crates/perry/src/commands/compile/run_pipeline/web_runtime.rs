//! Package an ordinary Preview 1 executable, not the legacy web backend's ABI.
use super::super::wasi_flavour::Flavour;
use super::explicit_target::WEB_RUNTIME;
use super::{CompileArgs, CompileResult, OutputFormat, ParseCache};
use anyhow::{bail, Context, Result};
use std::fs;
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
fn check_destination(dir: &Path, wasm: &str, host: &str) -> Result<()> {
    let mut generated = false;
    for (name, expected) in [("index.html", PAGE), ("perry-host.js", host)] {
        let path = dir.join(name);
        if path.try_exists()? {
            let meta = path.symlink_metadata()?;
            if !meta.is_file()
                || meta.len() != expected.len() as u64
                || fs::read(&path)? != expected.as_bytes()
            {
                bail!(
                    "web-runtime will not overwrite {}; choose an empty output directory",
                    path.display()
                );
            }
            generated = true;
        }
    }
    let module = dir.join(wasm);
    if module.try_exists()? && (!generated || !module.symlink_metadata()?.is_file()) {
        bail!("web-runtime will not overwrite {}", module.display());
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
    check_destination(&dir, &wasm, &host)?;

    // A P1 cache hit alone cannot prove that the two companion files still exist.
    let stage = tempfile::tempdir_in(&dir)?;
    args.target = Some(Flavour::P1.target().into());
    args.output = Some(stage.path().join(&wasm));
    let mut result =
        super::compile_target(args, parse_cache, OutputFormat::Json, use_color, verbose)?;
    if result.target == "module-graph" {
        return Ok(result);
    }

    fs::write(stage.path().join("perry-host.js"), host)?;
    fs::write(stage.path().join("index.html"), PAGE)?;
    for name in [wasm.as_str(), "perry-host.js", "index.html"] {
        fs::rename(stage.path().join(name), dir.join(name))
            .with_context(|| format!("publishing {}", dir.join(name).display()))?;
    }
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
    fn rebuild_recognizes_the_page_but_rejects_an_edited_host() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(root.join("app.wasm"), b"previous").unwrap();
        assert!(check_destination(root, "app.wasm", HOST).is_err());
        fs::write(root.join("index.html"), PAGE).unwrap();
        check_destination(root, "app.wasm", HOST).unwrap();
        fs::write(root.join("perry-host.js"), "user script").unwrap();
        assert!(check_destination(root, "app.wasm", HOST).is_err());
    }
}
