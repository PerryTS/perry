//! Package an ordinary Preview 1 executable, not the legacy web backend's ABI.
use super::super::wasi_flavour::Flavour;
use super::explicit_target::WEB_RUNTIME;
use super::{CompileArgs, CompileResult, OutputFormat, ParseCache};
use anyhow::{bail, Context, Result};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{self, Read, Write};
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

fn check_destination(dir: &Path, wasm: &str, host: &str) -> Result<Module> {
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
        Ok(meta) if meta.is_file() && matching_host => Ok(Module::Replace(fingerprint(&module)?)),
        Ok(meta) if meta.is_file() && dir.join("index.html").try_exists()? => Ok(Module::Unowned),
        Ok(_) => bail!("web-runtime will not overwrite {}", module.display()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Module::Missing),
        Err(e) => Err(e.into()),
    }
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

fn copy_new(source: &Path, destination: &Path) -> io::Result<()> {
    copy_new_from(fs::File::open(source)?, destination)
}

// A failed copy owns only the bytes actually written, not every edit made
// through another handle to the same file.
struct CopyOutput {
    file: fs::File,
    written: Sha256,
}

impl Write for CopyOutput {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = self.file.write(buf)?;
        self.written.update(&buf[..n]);
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

fn copy_new_from(mut input: impl Read, destination: &Path) -> io::Result<()> {
    let mut output = CopyOutput {
        file: fs::File::create_new(destination)?,
        written: Sha256::new(),
    };
    if let Err(error) = io::copy(&mut input, &mut output) {
        let expected = output.written.finalize().into();
        if let Err(cleanup) = rollback(&output.file, destination, expected) {
            return Err(io::Error::new(
                error.kind(),
                format!("{error}; {cleanup:#}"),
            ));
        }
        return Err(error);
    }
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

// Claim the actual directory entry before deciding whether it belongs to us.
// Never unlink a public name after checking it: an editor can replace it.
fn rollback(file: &fs::File, module: &Path, expected: [u8; 32]) -> Result<()> {
    if !same_file(file, module) {
        return Ok(());
    }
    if fingerprint(module)? != expected {
        bail!(
            "web-runtime output changed during rollback: {}",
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
                "web-runtime output changed during rollback: {}",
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
            use libc::{renameat2, AT_FDCWD, RENAME_EXCHANGE};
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

fn replace_module(
    source: &Path,
    module: &Path,
    expected: [u8; 32],
    exchange_files: impl FnOnce(&Path, &Path) -> io::Result<()>,
) -> Result<()> {
    let unchanged = fingerprint(source)? == expected;
    if !module.symlink_metadata()?.is_file() || fingerprint(module)? != expected {
        bail!(
            "web-runtime output changed during compilation: {}",
            module.display()
        );
    }
    // The publication lock coordinates Perry processes, not external editors.
    // Never emulate exchange with a check followed by unconditional replacement.
    if unchanged {
        return Ok(());
    }
    let backup = tempfile::tempdir_in(module.parent().unwrap())?;
    let saved = backup.path().join("previous.wasm");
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
        let location = backup.keep().join("previous.wasm");
        bail!(
            "concurrent change to {}; displaced file saved at {}",
            module.display(),
            location.display()
        );
    }

    Ok(())
}

#[cfg(any(not(unix), test))]
fn open_lock_file(path: &Path) -> io::Result<fs::File> {
    // Windows LockFileEx does not accept an append-only handle.
    fs::File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
}

fn publication_lock(dir: &Path) -> Result<fs::File> {
    #[cfg(unix)]
    let file = fs::File::open(dir)?;
    #[cfg(not(unix))]
    let file = {
        let id = Sha256::digest(dir.canonicalize()?.as_os_str().as_encoded_bytes());
        let path = std::env::temp_dir().join(format!("perry-web-{id:x}.lock"));
        open_lock_file(&path)?
    };
    file.try_lock()
        .with_context(|| format!("reserving {} for publication", dir.display()))?;
    Ok(file)
}

fn publish(dir: &Path, stage: &Path, wasm: &str, host: &str, initial: Module) -> Result<()> {
    let _publishing = publication_lock(dir)?;
    let source = stage.join(wasm);
    let module = dir.join(wasm);
    if check_destination(dir, wasm, host)? != initial {
        bail!(
            "web-runtime output changed during compilation: {}",
            module.display()
        );
    }
    if initial == Module::Unowned && fingerprint(&module)? != fingerprint(&source)? {
        bail!(
            "web-runtime will not overwrite {}; choose an empty output directory",
            module.display()
        );
    }

    // Install the module last so a failed companion write cannot strand it.
    let mut created = Vec::new();
    let result = (|| {
        for (name, contents) in [("perry-host.js", host), ("index.html", PAGE)] {
            let path = stage.join(name);
            let dest = dir.join(name);
            fs::write(&path, contents)?;
            match publish_new(&path, &dest) {
                Ok(()) => created.push((fs::File::open(&dest)?, dest, contents)),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e).with_context(|| format!("publishing {}", dest.display())),
            }
        }
        let current = check_destination(dir, wasm, host)?;
        if !dir.join("perry-host.js").try_exists()? || !dir.join("index.html").try_exists()? {
            bail!("web-runtime output changed during publication");
        }
        match initial {
            Module::Missing => publish_new(&source, &module)
                .with_context(|| format!("publishing {}", module.display())),
            Module::Unowned if current == Module::Replace(fingerprint(&source)?) => Ok(()),
            Module::Replace(digest) if current == initial => {
                replace_module(&source, &module, digest, exchange)
            }
            _ => bail!(
                "web-runtime output changed during publication: {}",
                module.display()
            ),
        }
    })();
    finish_publication(result, created)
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
    let initial = check_destination(&dir, &wasm, &host)?;

    // A P1 cache hit alone cannot prove that the two companion files still exist.
    let stage = tempfile::tempdir_in(&dir)?;
    args.target = Some(Flavour::P1.target().into());
    args.output = Some(stage.path().join(&wasm));
    let mut result =
        super::compile_target(args, parse_cache, OutputFormat::Json, use_color, verbose)?;
    if result.target == "module-graph" {
        return Ok(result);
    }

    publish(&dir, stage.path(), &wasm, &host, initial)?;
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
        let initial = check_destination(root, "app.wasm", HOST).unwrap();
        assert!(publish(root, stage.path(), "app.wasm", HOST, initial).is_err());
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
            assert!(publish(root, stage.path(), "app.wasm", HOST, initial).is_err());
            assert!(!root.join("app.wasm").exists());
            assert_eq!(root.join("perry-host.js").exists(), existing);
            fs::remove_dir(stage.path().join("index.html")).unwrap();
            let retry = check_destination(root, "app.wasm", HOST).unwrap();
            publish(root, stage.path(), "app.wasm", HOST, retry).unwrap();
            assert_eq!(fs::read(root.join("app.wasm")).unwrap(), b"compiled");
        }
    }

    #[test]
    fn a_failed_exclusive_copy_leaves_no_partial_file() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("incomplete");
        assert!(copy_new(dir.path(), &output).is_err());
        assert!(!output.exists());
    }

    #[test]
    fn failed_copy_preserves_an_in_place_edit_of_the_same_length() {
        struct EditThenFail<'a>(&'a Path);
        impl Read for EditThenFail<'_> {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                assert_eq!(fs::read(self.0)?, b"staged");
                fs::write(self.0, b"edited")?;
                Err(io::Error::other("interrupted copy"))
            }
        }

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("app.wasm");
        let input = b"staged".as_slice().chain(EditThenFail(&path));
        let error = copy_new_from(input, &path).unwrap_err().to_string();
        assert!(error.contains("interrupted copy") && error.contains("changed during rollback"));
        assert_eq!(fs::read(&path).unwrap(), b"edited");
    }

    #[test]
    fn failed_copy_removes_only_its_unmodified_prefix() {
        struct Fail;
        impl Read for Fail {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                Err(io::Error::other("interrupted copy"))
            }
        }

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("app.wasm");
        let input = b"staged".as_slice().chain(Fail);
        assert!(copy_new_from(input, &path).is_err());
        assert!(!path.exists());
    }

    #[test]
    fn lock_file_is_readable_without_truncating_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("publisher.lock");
        fs::write(&path, "marker").unwrap();
        let mut file = open_lock_file(&path).unwrap();
        file.try_lock().unwrap();
        let mut data = String::new();
        file.read_to_string(&mut data).unwrap();
        assert_eq!(data, "marker");
    }

    #[test]
    fn a_competing_publisher_keeps_its_reservation() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let stage = tempfile::tempdir_in(root).unwrap();
        let reservation = publication_lock(root).unwrap();
        fs::write(stage.path().join("app.wasm"), b"compiled").unwrap();
        assert!(publish(root, stage.path(), "app.wasm", HOST, Module::Missing).is_err());
        assert!(!root.join("perry-host.js").exists());
        drop(reservation);
        publish(root, stage.path(), "app.wasm", HOST, Module::Missing).unwrap();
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
        assert!(replace_module(&source, &module, expected, exchange).is_err());
        assert_eq!(fs::read(&module).unwrap(), b"external");
        let updated = replace_module(&source, &module, fingerprint(&module).unwrap(), exchange);
        match updated {
            Ok(()) => assert_eq!(fs::read(&module).unwrap(), b"compiled"),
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
        replace_module(&source, &module, fingerprint(&module).unwrap(), |_, _| {
            panic!("identical output must not need exchange")
        })
        .unwrap();
        assert_eq!(fs::read(&module).unwrap(), b"compiled");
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
            let result = replace_module(&staged, &module, expected, |_, _| Err(kind.into()));
            assert_eq!(fs::read(&module).unwrap(), b"previous");
            assert!(result
                .unwrap_err()
                .to_string()
                .contains("empty output directory"));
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
            assert!(publish(root, stage.path(), "app.wasm", HOST, initial).is_err());
            assert_eq!(fs::read(root.join(name)).unwrap(), b"edited");
            if name != "app.wasm" {
                assert_eq!(fs::read(root.join("app.wasm")).unwrap(), b"previous");
            }
        }
    }
}
