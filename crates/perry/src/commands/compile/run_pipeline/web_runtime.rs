//! Package an ordinary Preview 1 executable, not the legacy web backend's ABI.
use super::explicit_target::{WEB_PAGE_TARGET, WebHost};
use super::{CompileArgs, CompileResult, OutputFormat, ParseCache};
use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{self, Read};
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
const HOST: &str = concat!(
    include_str!("perry-host.js"),
    include_str!("wasi-fs.js"),
    include_str!("page-host.js"),
    include_str!("page-audio.js")
);

/// Runs the module of `tiny_program`, whose one import is `fd_write`.
const TINY_HOST: &str = include_str!("tiny-host.js");

fn with_dom(host: &str) -> String {
    let mut page = host.to_owned();
    page.push_str("\nfunction createPerryDomSession(getGuest, page, state) {\n");
    page.push_str(include_str!("ui_dom.js"));
    page.push_str(include_str!("web-dom.js"));
    page.push_str(include_str!("dom-session.js"));
    page.push_str("\n}\n");
    page
}

#[derive(PartialEq, Eq)]
enum Module {
    Missing,
    Unowned,
    Replace([u8; 32]),
}

fn fingerprint(path: &Path) -> io::Result<[u8; 32]> {
    let mut file = fs::File::open(path)?;
    let mut hash = Sha256::new();
    let mut chunk = [0; 16384];
    loop {
        let n = file.read(&mut chunk)?;
        if n == 0 {
            return Ok(hash.finalize().into());
        }
        hash.update(&chunk[..n]);
    }
}

#[derive(PartialEq, Eq)]
struct Destination<'a> {
    module: Module,
    host: Option<&'a str>,
}

fn check_destination<'a>(dir: &Path, wasm: &str, host: &'a str) -> Result<Destination<'a>> {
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
                "--target web will not overwrite {}; choose an empty output directory",
                path.display()
            );
        }
        matching_host |= name == "perry-host.js";
    }
    let module = dir.join(wasm);
    let module = match module.symlink_metadata() {
        Ok(meta) if meta.is_file() && matching_host => Module::Replace(fingerprint(&module)?),
        Ok(meta) if meta.is_file() && dir.join("index.html").try_exists()? => Module::Unowned,
        Ok(_) => bail!("--target web will not overwrite {}", module.display()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Module::Missing,
        Err(e) => return Err(e.into()),
    };
    Ok(Destination {
        module,
        host: matching_host.then_some(host),
    })
}

fn same_file(file: &fs::File, path: &Path) -> bool {
    let (Ok(open), Ok(current)) = (file.metadata(), path.symlink_metadata()) else {
        return false;
    };
    if !current.is_file() || open.len() != current.len() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        open.dev() == current.dev() && open.ino() == current.ino()
    }
    #[cfg(not(unix))]
    {
        open.created()
            .is_ok_and(|time| Some(time) == current.created().ok())
    }
}

// A browser may request the public name immediately. Only publish a complete
// staged file; copying into an exclusively created name would expose a prefix.
fn publish_new(source: &Path, destination: &Path) -> io::Result<()> {
    tempfile::TempPath::try_from_path(source)?
        .persist_noclobber(destination)
        .map_err(|error| error.error)
}

// Claim the actual directory entry before deciding whether it belongs to us.
// Never unlink a public name after checking it: an editor can replace it.
fn rollback(file: &fs::File, module: &Path, expected: [u8; 32]) -> Result<()> {
    if !same_file(file, module) {
        return Ok(());
    }
    if fingerprint(module)? != expected {
        bail!(
            "--target web output changed during rollback: {}",
            module.display()
        );
    }
    let backup = tempfile::tempdir_in(module.parent().unwrap())?;
    let saved = backup.path().join("previous");
    let mut previous = tempfile::TempPath::try_from_path(&saved)?;
    previous.disable_cleanup(true);
    fs::rename(module, &saved)?;
    let result = (|| {
        if !same_file(file, &saved) || !fingerprint(&saved).is_ok_and(|hash| hash == expected) {
            bail!(
                "--target web output changed during rollback: {}",
                module.display()
            );
        }
        Ok(())
    })();
    if let Err(error) = result {
        if let Err(restore) = previous.persist_noclobber(module) {
            let location = backup.keep().join("previous");
            bail!(
                "{error:#}; could not restore {}: {restore}; previous file saved at {}",
                module.display(),
                location.display()
            );
        }
        return Err(error);
    }
    Ok(())
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn exchange(saved: &Path, module: &Path) -> io::Result<()> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let a = CString::new(saved.as_os_str().as_bytes())?;
    let b = CString::new(module.as_os_str().as_bytes())?;
    // SAFETY: both paths are live, NUL-terminated strings for this call.
    let rc = unsafe {
        #[cfg(target_os = "macos")]
        {
            libc::renamex_np(a.as_ptr(), b.as_ptr(), libc::RENAME_SWAP)
        }
        #[cfg(target_os = "linux")]
        {
            use libc::{AT_FDCWD, RENAME_EXCHANGE, renameat2};
            renameat2(AT_FDCWD, a.as_ptr(), AT_FDCWD, b.as_ptr(), RENAME_EXCHANGE)
        }
    };

    if rc == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn exchange(_saved: &Path, _module: &Path) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

fn replace_file(
    source: &Path,
    module: &Path,
    expected: [u8; 32],
    exchange_files: impl FnOnce(&Path, &Path) -> io::Result<()>,
) -> Result<Option<tempfile::TempDir>> {
    let compiled = fingerprint(source)?;
    if !module.symlink_metadata()?.is_file() || fingerprint(module)? != expected {
        bail!(
            "--target web output changed during compilation: {}",
            module.display()
        );
    }
    // The publication lock coordinates Perry processes, not external editors.
    // Never emulate exchange with a check followed by unconditional replacement.
    if compiled == expected {
        return Ok(None);
    }
    let backup = tempfile::tempdir_in(module.parent().unwrap())?;
    let saved = backup.path().join("previous");
    fs::rename(source, &saved)?;
    if let Err(error) = exchange_files(&saved, module) {
        use io::ErrorKind::{InvalidInput, Unsupported};
        if matches!(error.kind(), Unsupported | InvalidInput) {
            return Err(error).with_context(|| {
                format!(
                    "cannot safely replace {}; choose an empty output directory",
                    module.display()
                )
            });
        }
        return Err(error).with_context(|| format!("exchanging {}", module.display()));
    }
    if !saved.symlink_metadata().is_ok_and(|m| m.is_file())
        || !fingerprint(&saved).is_ok_and(|hash| hash == expected)
    {
        let location = backup.keep().join("previous");
        let status = if module
            .file_name()
            .is_some_and(|name| name == "perry-host.js")
        {
            "host exchange displaced an unexpected file"
        } else if module.symlink_metadata().is_ok_and(|m| m.is_file())
            && fingerprint(module).is_ok_and(|hash| hash == compiled)
        {
            "new module is active"
        } else {
            "cannot confirm which module is active"
        };
        bail!(
            "concurrent change to {}; {status}; displaced file saved at {}",
            module.display(),
            location.display()
        );
    }

    Ok(Some(backup))
}

/// A file that no one else can open until this handle closes, which deletes it,
/// also when the process is killed.
#[cfg(windows)]
fn open_lock_file(path: &Path) -> io::Result<fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_FLAG_DELETE_ON_CLOSE: u32 = 0x0400_0000;
    fs::File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(0)
        .custom_flags(FILE_FLAG_DELETE_ON_CLOSE)
        .open(path)
}

fn publication_lock(dir: &Path) -> Result<fs::File> {
    let reserving = || format!("reserving {} for publication", dir.display());
    #[cfg(windows)]
    let file = {
        let id = Sha256::digest(dir.canonicalize()?.as_os_str().as_encoded_bytes());
        let path =
            std::env::temp_dir().join(format!("perry-web-{}.lock", perry_codec::hex::encode(id)));
        open_lock_file(&path).with_context(reserving)?
    };
    #[cfg(not(windows))]
    let file = {
        let file = fs::File::open(dir)?;
        file.try_lock().with_context(reserving)?;
        file
    };
    Ok(file)
}

// Quality 11 and the 16 MB window, the largest a browser accepts.
fn brotli_copy(mut plain: &[u8]) -> io::Result<Vec<u8>> {
    let params = brotli::enc::BrotliEncoderParams {
        quality: 11,
        lgwin: 24,
        size_hint: plain.len(),
        ..Default::default()
    };
    let mut packed = Vec::new();
    brotli::BrotliCompress(&mut plain, &mut packed, &params)?;
    Ok(packed)
}

fn publish(
    dir: &Path,
    stage: &Path,
    wasm: &str,
    host: &str,
    initial: Destination<'_>,
    brotli: bool,
) -> Result<()> {
    let source = stage.join(wasm);
    let module = dir.join(wasm);
    let names = [wasm, "perry-host.js", "index.html"].map(|name| format!("{name}.br"));
    // Compress before taking the lock: quality 11 is slow.
    let compressed = if brotli {
        let plain = [
            fs::read(&source)?,
            host.as_bytes().to_vec(),
            PAGE.as_bytes().to_vec(),
        ];
        let mut packed = Vec::new();
        for bytes in &plain {
            packed.push(brotli_copy(bytes)?);
        }
        packed
    } else {
        Vec::new()
    };
    let _publishing = publication_lock(dir)?;
    if check_destination(dir, wasm, initial.host.unwrap_or(host))? != initial {
        bail!(
            "--target web output changed during compilation: {}",
            module.display()
        );
    }
    if initial.module == Module::Unowned && fingerprint(&module)? != fingerprint(&source)? {
        bail!(
            "--target web will not overwrite {}; choose an empty output directory",
            module.display()
        );
    }

    // A server prefers the `.br` copy, so none may outlive the file it copies:
    // drop the old ones first and write the new ones only after publication.
    for name in &names {
        match fs::remove_file(dir.join(name)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => {
                return Err(e).with_context(|| format!("removing {name}"));
            }
            _ => {}
        }
    }

    // Install the module last so a failed companion write cannot strand it.
    let mut created = Vec::new();
    let mut previous_host = None;
    let mut module_exchanged = false;
    let result = (|| {
        for (name, contents) in [("perry-host.js", host), ("index.html", PAGE)] {
            let path = stage.join(name);
            let dest = dir.join(name);
            fs::write(&path, contents)?;
            if name == "perry-host.js"
                && let Some(old) = initial.host.filter(|old| *old != host)
            {
                previous_host =
                    switch_host(&path, &dest, old, host, exchange)?.map(|backup| (backup, old));
                continue;
            }
            match publish_new(&path, &dest) {
                Ok(()) => created.push((fs::File::open(&dest)?, dest, contents)),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e).with_context(|| format!("publishing {}", dest.display())),
            }
        }
        let current = check_destination(dir, wasm, host)?.module;
        if !dir.join("perry-host.js").try_exists()? || !dir.join("index.html").try_exists()? {
            bail!("--target web output changed during publication");
        }
        match initial.module {
            Module::Missing => publish_new(&source, &module)
                .with_context(|| format!("publishing {}", module.display())),
            Module::Unowned if current == Module::Replace(fingerprint(&source)?) => Ok(()),
            Module::Replace(digest) if current == initial.module => {
                replace_file(&source, &module, digest, |saved, public| {
                    exchange(saved, public)?;
                    module_exchanged = true;
                    Ok(())
                })?;
                Ok(())
            }
            _ => bail!(
                "--target web output changed during publication: {}",
                module.display()
            ),
        }
    })();
    let result = finish_publication(result, created);
    // An exchange can report a displaced edit after the new module is live.
    // Only undo a host switch if publication failed before that point.
    if let (Err(failure), Some((backup, old)), false) = (&result, previous_host, module_exchanged) {
        restore_host(backup, &dir.join("perry-host.js"), old, host, exchange)
            .with_context(|| format!("{failure:#}; restoring perry-host.js"))?;
    }
    result?;
    for (name, bytes) in names.iter().zip(&compressed) {
        let path = stage.join(name);
        fs::write(&path, bytes)?;
        fs::rename(&path, dir.join(name)).with_context(|| format!("publishing {name}"))?;
    }
    Ok(())
}

fn switch_host(
    source: &Path,
    host: &Path,
    original: &str,
    installed: &str,
    swap: impl FnOnce(&Path, &Path) -> io::Result<()>,
) -> Result<Option<tempfile::TempDir>> {
    // A racing edit can become the displaced file. Reserve a known-good
    // host before committing so recovery never has to overwrite that edit.
    let fallback = tempfile::tempdir_in(host.parent().unwrap())?;
    fs::write(fallback.path().join("previous"), original)?;
    let mut exchanged = false;
    let result = replace_file(
        source,
        host,
        Sha256::digest(original).into(),
        |saved, public| {
            swap(saved, public)?;
            exchanged = true;
            Ok(())
        },
    );
    if let Err(failure) = &result
        && exchanged
    {
        restore_host(fallback, host, original, installed, exchange)
            .with_context(|| format!("{failure:#}; restoring perry-host.js"))?;
    }
    result
}

fn restore_host(
    backup: tempfile::TempDir,
    host: &Path,
    original: &str,
    installed: &str,
    swap: impl FnOnce(&Path, &Path) -> io::Result<()>,
) -> Result<()> {
    // Staging may have exhausted the filesystem. Exchange the retained entry
    // directly and keep it on failure, including a displaced concurrent edit.
    let saved = backup.path().join("previous");
    let verify = |path: &Path, contents: &str| -> Result<()> {
        let expected: [u8; 32] = Sha256::digest(contents).into();
        if !path.symlink_metadata()?.is_file() || fingerprint(path)? != expected {
            bail!(
                "--target web output changed during rollback: {}",
                path.display()
            );
        }
        Ok(())
    };
    let result = (|| {
        verify(&saved, original)?;
        verify(host, installed)?;
        swap(&saved, host)?;
        verify(&saved, installed)?;
        verify(host, original)
    })();
    result.with_context(|| {
        let location = backup.keep().join("previous");
        format!(
            "host rollback failed; recovery file retained at {}",
            location.display()
        )
    })
}

fn finish_publication(
    result: Result<()>,
    created: Vec<(fs::File, std::path::PathBuf, &str)>,
) -> Result<()> {
    let Err(mut failure) = result else {
        return Ok(());
    };
    for (file, path, contents) in created.into_iter().rev() {
        if let Err(error) = rollback(&file, &path, Sha256::digest(contents.as_bytes()).into()) {
            failure = failure.context(format!("rollback of {}: {error:#}", path.display()));
        }
    }
    Err(failure)
}

/// `-o` names the page directory. Anything that looks like a file is refused
/// before a directory of that name can be created, and so is an existing file.
fn check_output(dir: &Path) -> Result<()> {
    match dir.extension().and_then(|e| e.to_str()) {
        Some("html" | "htm") => bail!(
            "--target web writes a directory, not a file: {} \n  \
             Use -o <directory> (for example -o dist); open its index.html or serve it over HTTP.",
            dir.display()
        ),
        Some("wasm") => bail!(
            "--target web writes a directory, not a .wasm file: {} \n  \
             For a page, use -o <directory> (for example -o dist).\n  \
             For a standalone module, use --target wasi --wasi-preview 1.\n  \
             For the previous raw module during this release, use --target web-legacy -o app.wasm.",
            dir.display()
        ),
        _ => {}
    }
    if dir.exists() && !dir.is_dir() {
        bail!(
            "--target web writes a directory, but {} is a file; choose another -o, or remove it.",
            dir.display()
        );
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
        bail!("--target web requires a linked executable");
    }
    let brotli = args.brotli;
    if args.minify {
        eprintln!(
            "warning: --minify has no effect for --target web; the host script is written as is."
        );
    }
    let dir = args.output.take().unwrap_or_else(|| "dist".into());
    check_output(&dir)?;
    let stem = args
        .input
        .file_stem()
        .and_then(|s| s.to_str())
        .context("--target web requires a UTF-8 input filename")?;
    let wasm = format!("{stem}.wasm");
    let name = serde_json::to_string(&wasm)?;
    let host = HOST.replacen("__PERRY_WASM_FILE__", &name, 1);
    let tiny_host = TINY_HOST.replacen("__PERRY_WASM_FILE__", &name, 1);
    fs::create_dir_all(&dir)
        .with_context(|| format!("creating web output directory {}", dir.display()))?;
    let dom_host = std::cell::LazyCell::new(|| with_dom(&host));
    let initial = check_destination(&dir, &wasm, &host)
        .or_else(|_| check_destination(&dir, &wasm, &tiny_host))
        .or_else(|_| check_destination(&dir, &wasm, &dom_host))?;

    // A P1 cache hit alone cannot prove that the two companion files still exist.
    let stage = tempfile::tempdir_in(&dir)?;
    args.output = Some(stage.path().join(&wasm));
    let mut needed = WebHost::Plain;
    let mut result = super::compile_target(
        args,
        parse_cache,
        None,
        OutputFormat::Json,
        use_color,
        verbose,
        Some(&mut needed),
    )?;
    if result.target == "module-graph" {
        return Ok(result);
    }

    let selected = match needed {
        WebHost::Plain => &host,
        WebHost::Dom => &*dom_host,
        WebHost::Tiny => &tiny_host,
    };
    publish(&dir, stage.path(), &wasm, selected, initial, brotli)?;
    result.target = WEB_PAGE_TARGET.into();
    result.output_path = dir.join("index.html");
    match format {
        OutputFormat::Text => println!("Wrote web page: {}", result.output_path.display()),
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
    fn output_is_a_directory_and_a_file_name_is_refused_before_anything_is_made() {
        let root = tempfile::tempdir().unwrap();
        for name in ["x.html", "x.htm", "x.wasm"] {
            let path = root.path().join(name);
            let error = check_output(&path).unwrap_err().to_string();
            assert!(error.contains("-o <directory>"), "{error}");
            assert!(!path.exists(), "{name} must not be created");
        }
        let wasm = check_output(&root.path().join("app.wasm"))
            .unwrap_err()
            .to_string();
        assert!(
            wasm.contains("--target wasi --wasi-preview 1")
                && wasm.contains("--target web-legacy -o app.wasm"),
            "{wasm}"
        );
    }

    #[test]
    fn an_existing_file_is_never_replaced_by_the_page_directory() {
        let root = tempfile::tempdir().unwrap();
        let binary = root.path().join("app");
        fs::write(&binary, b"native").unwrap();
        let error = check_output(&binary).unwrap_err().to_string();
        assert!(error.contains("is a file"), "{error}");
        assert_eq!(fs::read(&binary).unwrap(), b"native");
        assert!(check_output(&root.path().join("fresh")).is_ok());
        assert!(check_output(root.path()).is_ok());
    }

    #[test]
    fn the_web_host_filesystem_never_leaves_a_granted_directory() {
        let tests = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/src/commands/compile/run_pipeline/wasi-fs.test.mjs"
        );
        let result = match std::process::Command::new("node")
            .args(["--test", tests])
            .output()
        {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                eprintln!("skipped {tests}: node is not on PATH");
                return;
            }
            result => result.expect("running the web-runtime host tests"),
        };
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stdout)
        );
    }

    #[test]
    fn publication_installs_complete_files_without_clobbering_a_competing_file() {
        let dir = tempfile::tempdir().unwrap();
        let staged = dir.path().join("staged");
        let output = dir.path().join("app.wasm");
        fs::write(&staged, b"\0asm\xff").unwrap();
        publish_new(&staged, &output).unwrap();
        assert_eq!(fs::read(&output).unwrap(), b"\0asm\xff");

        fs::write(&staged, b"new").unwrap();
        fs::write(&output, b"edited").unwrap();
        assert_eq!(
            publish_new(&staged, &output).unwrap_err().kind(),
            std::io::ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read(&output).unwrap(), b"edited");
    }

    const FILES: [&str; 3] = ["app.wasm", "perry-host.js", "index.html"];

    fn stage_app(root: &Path, wasm: &[u8]) -> tempfile::TempDir {
        let stage = tempfile::tempdir_in(root).unwrap();
        fs::write(stage.path().join("app.wasm"), wasm).unwrap();
        stage
    }

    #[test]
    fn brotli_publication_writes_exact_copies_and_replaces_stale_ones() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(root.join("app.wasm.br"), b"stale").unwrap();
        let stage = stage_app(root, b"\0asm compiled");
        let initial = check_destination(root, "app.wasm", HOST).unwrap();
        publish(root, stage.path(), "app.wasm", HOST, initial, true).unwrap();
        for name in FILES {
            let packed = fs::read(root.join(format!("{name}.br"))).unwrap();
            let mut plain = Vec::new();
            brotli::BrotliDecompress(&mut &packed[..], &mut plain).unwrap();
            assert_eq!(plain, fs::read(root.join(name)).unwrap(), "{name}");
        }
    }

    #[test]
    fn a_build_without_brotli_writes_no_copies_and_removes_the_previous_ones() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let stage = stage_app(root, b"first");
        let initial = check_destination(root, "app.wasm", HOST).unwrap();
        publish(root, stage.path(), "app.wasm", HOST, initial, false).unwrap();
        for name in FILES {
            assert!(!root.join(format!("{name}.br")).exists(), "{name}");
        }

        // A server prefers `<file>.br`, so a copy of an older build must go.
        for name in FILES {
            fs::write(root.join(format!("{name}.br")), b"old build").unwrap();
        }
        // The same bytes need no file exchange, which Windows lacks.
        fs::write(stage.path().join("app.wasm"), b"first").unwrap();
        let initial = check_destination(root, "app.wasm", HOST).unwrap();
        publish(root, stage.path(), "app.wasm", HOST, initial, false).unwrap();
        assert_eq!(fs::read(root.join("app.wasm")).unwrap(), b"first");
        for name in FILES {
            assert!(!root.join(format!("{name}.br")).exists(), "{name}");
        }
    }

    #[test]
    fn a_failed_publication_leaves_no_copy_of_the_previous_build() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let stage = stage_app(root, b"first");
        let initial = check_destination(root, "app.wasm", HOST).unwrap();
        publish(root, stage.path(), "app.wasm", HOST, initial, true).unwrap();
        fs::write(stage.path().join("app.wasm"), b"next").unwrap();
        fs::create_dir(stage.path().join("index.html")).unwrap();
        let initial = check_destination(root, "app.wasm", HOST).unwrap();
        assert!(publish(root, stage.path(), "app.wasm", HOST, initial, true).is_err());
        for name in FILES {
            assert!(!root.join(format!("{name}.br")).exists(), "{name}");
        }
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
        let initial = check_destination(root, "app.wasm", HOST).unwrap();
        assert!(publish(root, stage.path(), "app.wasm", HOST, initial, false).is_err());
        assert_eq!(fs::read(root.join("app.wasm")).unwrap(), b"previous");
        assert!(!root.join("perry-host.js").exists());
    }

    #[test]
    fn failed_page_publication_can_be_retried_without_deleting_existing_files() {
        for existing in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            let stage = tempfile::tempdir_in(root).unwrap();
            fs::write(stage.path().join("app.wasm"), b"compiled").unwrap();
            if existing {
                fs::write(root.join("perry-host.js"), HOST).unwrap();
            }
            let initial = check_destination(root, "app.wasm", HOST).unwrap();
            fs::create_dir(stage.path().join("index.html")).unwrap();
            assert!(publish(root, stage.path(), "app.wasm", HOST, initial, false).is_err());
            assert!(!root.join("app.wasm").exists());
            assert_eq!(root.join("perry-host.js").exists(), existing);
            fs::remove_dir(stage.path().join("index.html")).unwrap();
            let retry = check_destination(root, "app.wasm", HOST).unwrap();
            publish(root, stage.path(), "app.wasm", HOST, retry, false).unwrap();
            assert_eq!(fs::read(root.join("app.wasm")).unwrap(), b"compiled");
        }
    }

    #[test]
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn failed_ui_switch_restores_the_original_host_and_module() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let stage = tempfile::tempdir_in(root).unwrap();
        fs::write(root.join("perry-host.js"), HOST).unwrap();
        fs::write(root.join("app.wasm"), b"plain").unwrap();
        fs::write(stage.path().join("app.wasm"), b"ui").unwrap();
        fs::create_dir(stage.path().join("index.html")).unwrap();
        let initial = check_destination(root, "app.wasm", HOST).unwrap();
        let dom = with_dom(HOST);
        assert!(publish(root, stage.path(), "app.wasm", &dom, initial, false).is_err());
        assert_eq!(
            fs::read_to_string(root.join("perry-host.js")).unwrap(),
            HOST
        );
        assert_eq!(fs::read(root.join("app.wasm")).unwrap(), b"plain");
        assert!(!root.join("index.html").exists());
    }

    #[test]
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn host_exchange_conflict_restores_dom_and_keeps_the_displaced_edit() {
        let dir = tempfile::tempdir().unwrap();
        let host = dir.path().join("perry-host.js");
        let staged = dir.path().join("staged");
        let dom = with_dom(HOST);
        fs::write(&host, &dom).unwrap();
        fs::write(&staged, HOST).unwrap();
        let error = switch_host(&staged, &host, &dom, HOST, |saved, public| {
            fs::write(public, "external")?;
            exchange(saved, public)
        })
        .unwrap_err()
        .to_string();
        let (_, backup) = error.split_once("displaced file saved at ").unwrap();
        assert_eq!(fs::read(backup).unwrap(), b"external");
        assert_eq!(fs::read(&host).unwrap().len(), dom.len());
        assert_eq!(fs::read_to_string(host).unwrap(), dom);
    }

    #[test]
    fn failed_host_rollback_keeps_the_original_file_and_reports_its_path() {
        let dir = tempfile::tempdir().unwrap();
        let host = dir.path().join("perry-host.js");
        fs::write(&host, HOST).unwrap();
        let backup = tempfile::tempdir_in(dir.path()).unwrap();
        let saved = backup.path().join("previous");
        fs::write(&saved, "original").unwrap();
        let error = restore_host(backup, &host, "original", HOST, |staged, _| {
            assert_eq!(staged, saved);
            Err(io::ErrorKind::StorageFull.into())
        })
        .unwrap_err();
        assert_eq!(fs::read_to_string(&host).unwrap(), HOST);
        assert_eq!(fs::read_to_string(&saved).unwrap(), "original");
        assert!(format!("{error:#}").contains(&saved.display().to_string()));
    }

    #[test]
    fn rollback_preserves_an_edit_displaced_by_the_exchange() {
        let dir = tempfile::tempdir().unwrap();
        let host = dir.path().join("perry-host.js");
        fs::write(&host, HOST).unwrap();
        let backup = tempfile::tempdir_in(dir.path()).unwrap();
        let saved = backup.path().join("previous");
        fs::write(&saved, "original").unwrap();
        let error = restore_host(backup, &host, "original", HOST, |staged, public| {
            fs::write(public, fs::read(staged)?)?;
            fs::write(staged, "edited")
        })
        .unwrap_err();
        assert_eq!(fs::read_to_string(&host).unwrap(), "original");
        assert_eq!(fs::read_to_string(&saved).unwrap(), "edited");
        assert!(format!("{error:#}").contains(&saved.display().to_string()));
    }

    #[cfg(windows)]
    #[test]
    fn a_lock_file_has_one_owner_and_goes_with_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("publisher.lock");
        let file = open_lock_file(&path).unwrap();
        assert!(open_lock_file(&path).is_err());
        drop(file);
        assert!(!path.exists());
    }

    #[test]
    fn a_competing_publisher_keeps_its_reservation() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let stage = tempfile::tempdir_in(root).unwrap();
        let reservation = publication_lock(root).unwrap();
        fs::write(stage.path().join("app.wasm"), b"compiled").unwrap();
        let initial = check_destination(root, "app.wasm", HOST).unwrap();
        assert!(publish(root, stage.path(), "app.wasm", HOST, initial, false).is_err());
        assert!(!root.join("perry-host.js").exists());
        drop(reservation);
        let retry = check_destination(root, "app.wasm", HOST).unwrap();
        publish(root, stage.path(), "app.wasm", HOST, retry, false).unwrap();
    }

    #[test]
    fn rollback_restores_an_edited_companion() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("index.html");
        fs::write(&path, PAGE).unwrap();
        let file = fs::File::open(&path).unwrap();
        fs::write(&path, "edited").unwrap();
        assert!(rollback(&file, &path, Sha256::digest(PAGE.as_bytes()).into()).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"edited");
    }

    #[test]
    fn a_module_changed_after_the_final_check_is_restored() {
        let dir = tempfile::tempdir().unwrap();
        let module = dir.path().join("app.wasm");
        let source = dir.path().join("staged");
        fs::write(&source, b"compiled").unwrap();
        fs::write(&module, b"previous").unwrap();
        let expected = fingerprint(&module).unwrap();
        fs::write(&module, b"external").unwrap();
        assert!(replace_file(&source, &module, expected, exchange).is_err());
        assert_eq!(fs::read(&module).unwrap(), b"external");
        let updated = replace_file(&source, &module, fingerprint(&module).unwrap(), exchange);
        match updated {
            Ok(_) => assert_eq!(fs::read(&module).unwrap(), b"compiled"),
            Err(error) => {
                assert!(
                    error.to_string().contains("empty output directory"),
                    "{error:#}"
                );
                assert_eq!(fs::read(&module).unwrap(), b"external");
            }
        }
    }

    #[test]
    fn identical_module_needs_no_exchange() {
        let dir = tempfile::tempdir().unwrap();
        let module = dir.path().join("app.wasm");
        let source = dir.path().join("staged");
        fs::write(&source, b"compiled").unwrap();
        fs::write(&module, b"compiled").unwrap();
        replace_file(&source, &module, fingerprint(&module).unwrap(), |_, _| {
            panic!("identical output must not need exchange")
        })
        .unwrap();
        assert_eq!(fs::read(&module).unwrap(), b"compiled");
    }

    #[test]
    fn exchange_conflict_reports_the_active_module_and_preserves_the_edit() {
        let dir = tempfile::tempdir().unwrap();
        let module = dir.path().join("app.wasm");
        let staged = dir.path().join("staged");
        fs::write(&module, b"original").unwrap();
        fs::write(&staged, b"compiled").unwrap();
        let expected = fingerprint(&module).unwrap();
        let result = replace_file(&staged, &module, expected, |saved, public| {
            // Model a successful exchange that displaced a last-moment edit.
            let compiled = fs::read(saved)?;
            fs::write(saved, b"external")?;
            fs::write(public, compiled)
        });
        let error = result.unwrap_err().to_string();
        assert_eq!(fs::read(&module).unwrap(), b"compiled");
        let (_, backup) = error.split_once("displaced file saved at ").unwrap();
        assert_eq!(fs::read(backup).unwrap(), b"external");
        assert!(error.contains("new module is active"), "{error}");
    }

    #[test]
    fn unavailable_exchange_never_replaces_the_served_module() {
        for kind in [io::ErrorKind::Unsupported, io::ErrorKind::InvalidInput] {
            let dir = tempfile::tempdir().unwrap();
            let module = dir.path().join("app.wasm");
            let staged = dir.path().join("staged");
            fs::write(&module, b"previous").unwrap();
            fs::write(&staged, b"compiled").unwrap();
            let expected = fingerprint(&module).unwrap();
            let result = replace_file(&staged, &module, expected, |_, _| Err(kind.into()));
            assert_eq!(fs::read(&module).unwrap(), b"previous");
            assert!(
                result
                    .unwrap_err()
                    .to_string()
                    .contains("empty output directory")
            );
        }
    }

    #[test]
    fn rollback_continues_after_an_edited_page_and_reports_both_errors() {
        let dir = tempfile::tempdir().unwrap();
        let host = dir.path().join("perry-host.js");
        let page = dir.path().join("index.html");
        fs::write(&host, HOST).unwrap();
        fs::write(&page, PAGE).unwrap();
        let created = vec![
            (fs::File::open(&host).unwrap(), host.clone(), HOST),
            (fs::File::open(&page).unwrap(), page.clone(), PAGE),
        ];
        fs::write(&page, "edited").unwrap();
        let error = finish_publication(Err(anyhow::anyhow!("module failed")), created).unwrap_err();
        assert!(!host.exists());
        assert_eq!(fs::read(&page).unwrap(), b"edited");
        let diagnostic = format!("{error:#}");
        assert!(diagnostic.contains("module failed") && diagnostic.contains("index.html"));
    }

    #[test]
    fn edits_during_compilation_survive_publication() {
        for selected in [HOST, &with_dom(HOST), TINY_HOST] {
            for name in ["index.html", "perry-host.js", "app.wasm"] {
                let dir = tempfile::tempdir().unwrap();
                let root = dir.path();
                let stage = tempfile::tempdir_in(root).unwrap();
                fs::write(root.join("index.html"), PAGE).unwrap();
                fs::write(root.join("perry-host.js"), HOST).unwrap();
                fs::write(root.join("app.wasm"), b"previous").unwrap();
                let initial = check_destination(root, "app.wasm", HOST).unwrap();
                fs::write(root.join(name), "edited").unwrap();
                fs::write(stage.path().join("app.wasm"), b"compiled").unwrap();
                assert!(publish(root, stage.path(), "app.wasm", selected, initial, false).is_err());
                assert_eq!(fs::read(root.join(name)).unwrap(), b"edited");
                if name != "app.wasm" {
                    assert_eq!(fs::read(root.join("app.wasm")).unwrap(), b"previous");
                }
            }
        }
    }
}
