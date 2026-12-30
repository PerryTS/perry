//! The application image's reserved layout rows for separately compiled
//! worker images (`--native-layout-worker-rows`, `--native-layout-bands`).
use super::CompileArgs;
use anyhow::{Context, Result, bail};
use perry_codegen::layout_ordinals::{LayoutBands, WorkerReservation};
use std::path::{Path, PathBuf};

pub(super) enum Mode {
    /// No band: the plan and the image header every ordinary program has.
    Ordinary,
    /// An application image: reserve the band and publish the receipt.
    Reserve {
        reservation: WorkerReservation,
        receipt: PathBuf,
    },
    /// A `--native-dynamic-layouts` image: static rows from the band.
    InBands(LayoutBands),
}

pub(super) fn request(args: &CompileArgs) -> Result<Mode> {
    let (rows, families) = (
        args.native_host.native_layout_worker_rows,
        args.native_host.native_layout_worker_families,
    );
    let bands = args.native_host.native_layout_bands.as_ref();
    if rows == 0 && families == 0 {
        return match (args.native_host.native_dynamic_layouts, bands) {
            (true, Some(path)) => Ok(Mode::InBands(read(path)?)),
            (false, Some(_)) => bail!(
                "--native-layout-bands needs --native-layout-worker-rows (application image) or --native-dynamic-layouts (worker image)"
            ),
            _ => Ok(Mode::Ordinary),
        };
    }
    if args.native_host.native_dynamic_layouts {
        bail!(
            "--native-layout-worker-rows belongs to the application image, not a --native-dynamic-layouts image"
        );
    }
    if families > rows {
        bail!(
            "--native-layout-worker-families ({families}) exceeds --native-layout-worker-rows ({rows})"
        );
    }
    let Some(receipt) = bands else {
        bail!("--native-layout-worker-rows needs --native-layout-bands <receipt path>");
    };
    Ok(Mode::Reserve {
        reservation: WorkerReservation { rows, families },
        receipt: receipt.clone(),
    })
}

fn read(path: &Path) -> Result<LayoutBands> {
    let bytes = std::fs::read(path)
        .with_context(|| format!("read layout bands receipt {}", path.display()))?;
    serde_json::from_slice(&bytes)
        .with_context(|| format!("layout bands receipt {} is not valid", path.display()))
}

/// Publish the receipt whole; a rerun of the application compile replaces it.
pub(super) fn write(path: &Path, bands: &LayoutBands) -> Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    std::fs::create_dir_all(parent)?;
    use std::io::Write;
    let mut output = tempfile::NamedTempFile::new_in(parent)?;
    output.write_all(&serde_json::to_vec_pretty(bands)?)?;
    output.as_file().sync_all()?;
    output
        .persist(path)
        .map_err(|e| e.error)
        .with_context(|| format!("publish layout bands receipt {}", path.display()))?;
    Ok(())
}
