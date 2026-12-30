//! Link every listed function section, including Rust archive members, into
//! one hot prefix. Without an order this adds no arguments or input files.
use anyhow::Result;
use std::{fs, path::Path, process::Command};

/// The runtime's recorded orders, for a program without an order of its own.
pub(super) struct DefaultOrders<'a> {
    pub(super) runtime_archives: &'a [&'a Path],
    pub(super) lld: bool,
    pub(super) data_order: bool,
    pub(super) enabled: bool,
}

pub(super) fn add_link_args(
    cmd: &mut Command,
    cache: &Path,
    platform: super::LinkPlatform,
    orders: DefaultOrders<'_>,
    verbose: u8,
) -> Result<()> {
    let DefaultOrders {
        runtime_archives,
        lld,
        data_order,
        enabled: default_orders,
    } = orders;
    let (linux, android, harmony) = (
        platform.is_linux,
        platform.is_android,
        platform.is_harmonyos,
    );
    let direct_apple = platform.is_cross_ios
        || platform.is_cross_visionos
        || platform.is_cross_macos
        || platform.is_cross_tvos;
    let xlinker_apple = platform.is_watchos || platform.is_visionos;

    let dir = cache.join("function-order");
    let elf = linux && !android && !harmony;
    let order = match perry_codegen::program_function_layout() {
        perry_codegen::FunctionLayout::Order(order) if !order.is_empty() => order,
        _ => {
            // Every JS body has its own input section (so the link can drop
            // each one nothing references); gather them into the one JS text
            // output section whose bounds the stack capture reads.
            if elf {
                // The runtime's default hot-text and hot-data orders, with
                // the same JS text rule; without them, the rule alone as
                // before. The `.rodata` half needs the x86-64 GNU ld script's
                // page alignment in front of `.rodata` (`hot_data_order`).
                // `default_orders` off (a debug build's lld link): the rule
                // alone too.
                let ordered = default_orders.then(|| {
                    super::hot_text_order::link_script(
                        cache,
                        runtime_archives,
                        lld,
                        data_order,
                        cfg!(target_arch = "x86_64"),
                        verbose,
                    )
                });
                if let Some(script) = ordered.flatten() {
                    cmd.arg(format!("-Wl,-T,{}", script.display()));
                    return Ok(());
                }
                fs::create_dir_all(&dir)?;
                let rule = perry_codegen::function_order::JS_TEXT_LINK_RULE;
                let script = dir.join("js-text.v1.ld");
                if fs::read_to_string(&script).ok().as_deref() != Some(rule) {
                    write_atomically(&script, rule)?;
                }
                cmd.arg(format!("-Wl,-T,{}", script.display()));
            } else if !linux && !android && !harmony {
                // Mach-O: the same default order as an `-order_file`,
                // opt-in (`hot_text_order_macho`).
                if let Some(file) =
                    super::hot_text_order_macho::order_file_path(cache, runtime_archives, verbose)
                {
                    if direct_apple {
                        cmd.arg("-order_file").arg(&file);
                    } else if xlinker_apple {
                        cmd.arg("-Xlinker")
                            .arg("-order_file")
                            .arg("-Xlinker")
                            .arg(&file);
                    } else {
                        cmd.arg(format!("-Wl,-order_file,{}", file.display()));
                    }
                }
            }
            return Ok(());
        }
    };
    fs::create_dir_all(&dir)?;
    if elf {
        let script = dir.join(format!("{:016x}.v5.ld", order.digest()));
        write_atomically(
            &script,
            order.elf_linker_script().map_err(anyhow::Error::msg)?,
        )?;
        cmd.arg(format!("-Wl,-T,{}", script.display()));
        // Preserve ordinary ELF geometry. The native mapper selects complete
        // aligned pages inside the actual selected span after PIE relocation.
        cmd.arg("-Wl,-z,common-page-size=0x1000");
        cmd.arg("-Wl,-z,separate-code");
    } else {
        let lld = android || harmony;
        let file = dir.join(format!(
            "{:016x}.{}.txt",
            order.digest(),
            if lld { "lld" } else { "ld64" }
        ));
        write_atomically(&file, order.linker_ordering_file(!lld))?;
        if lld {
            cmd.arg(format!("-Wl,--symbol-ordering-file={}", file.display()));
            cmd.arg("-Wl,--no-warn-symbol-ordering");
        } else if direct_apple {
            cmd.arg("-order_file").arg(&file);
        } else if xlinker_apple {
            cmd.arg("-Xlinker")
                .arg("-order_file")
                .arg("-Xlinker")
                .arg(&file);
        } else {
            cmd.arg(format!("-Wl,-order_file,{}", file.display()));
        }
    }
    Ok(())
}

/// Concurrent links share the cache: a reader never sees a half-written
/// file (write a uniquely named sibling, then rename over the final name).
pub(super) fn write_atomically(path: &Path, contents: impl AsRef<[u8]>) -> Result<()> {
    use std::io::Write;
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty());
    let mut tmp = tempfile::NamedTempFile::new_in(dir.unwrap_or(Path::new(".")))?;
    tmp.write_all(contents.as_ref())?;
    tmp.persist(path).map_err(|e| e.error)?;
    Ok(())
}
