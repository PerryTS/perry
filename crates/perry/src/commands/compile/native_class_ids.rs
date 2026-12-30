//! Build-coordinated ownership for separately compiled native images.
use super::{CompilationContext, CompileArgs};
use anyhow::{Context, Result, bail};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

const LIMIT: u32 = 0x7fff_ff30;
/// Every class id an image is given is below this, whatever limit the host
/// passes (it may pass [`LIMIT`] as an open end).
const ID_END: u32 = perry_hir::CLASS_ID_END;

pub(super) fn request(args: &CompileArgs) -> Result<Option<(u32, u32)>> {
    let interval = match (
        args.native_host.native_class_id_start,
        args.native_host.native_class_id_limit,
    ) {
        (None, None) if args.native_host.native_class_id_receipt.is_none() => return Ok(None),
        (Some(start), Some(_)) if start >= ID_END => {
            bail!("Native class image start {start} is not below the class id bound {ID_END}")
        }
        (Some(start), Some(limit)) if start > 0 && start <= limit && limit <= LIMIT => {
            (start, limit)
        }
        _ => bail!("Native class images require 0 < start <= exclusive limit <= {LIMIT}"),
    };
    if !matches!(args.output_type.as_str(), "staticlib" | "dylib") {
        bail!("Native class images require staticlib or dylib output");
    }
    // This version of the descriptor is the existing 48-byte, 64-bit host ABI.
    let triple = args
        .target
        .as_deref()
        .and_then(perry_codegen::resolve_target_triple);
    if args.target.is_some() && !triple.as_deref().is_some_and(is_64_bit_native_triple) {
        bail!("Native class images require a supported 64-bit native target");
    }
    if args.target.is_none() && !cfg!(any(target_arch = "x86_64", target_arch = "aarch64")) {
        bail!("Native class images require a supported 64-bit native host");
    }
    if args
        .native_host
        .native_class_id_receipt
        .as_ref()
        .is_some_and(|path| path.exists())
    {
        bail!("Native class image receipt already exists; choose a fresh path");
    }
    Ok(Some(interval))
}

/// x86_64 or 64-bit Arm. Apple's triples spell the latter `arm64-` (macos,
/// ios-simulator: `arm64-apple-macosx15.0.0`); `arm64_32` (watchOS) is 32-bit.
fn is_64_bit_native_triple(triple: &str) -> bool {
    triple.starts_with("x86_64") || triple.starts_with("aarch64") || triple.starts_with("arm64-")
}

fn owned(
    modules: &perry_hir::ModuleMap,
    start: u32,
    limit: u32,
) -> Result<(u32, Vec<serde_json::Value>)> {
    let mut owners = BTreeMap::new();
    let mut end = start;
    let mut records = Vec::new();
    for (path, module) in modules {
        let mut ids = BTreeSet::new();
        for class in &module.classes {
            let id = class.id;
            if id == 0 || id < start || id >= limit {
                bail!(
                    "Native class {}::{} id {id} is outside [{start}, {limit})",
                    path.display(),
                    class.name
                );
            }
            if id >= ID_END {
                bail!(
                    "Native class {}::{} id {id} is not below the class id bound {ID_END}",
                    path.display(),
                    class.name
                );
            }
            if let Some(previous) = owners.insert(id, format!("{}::{}", path.display(), class.name))
            {
                bail!(
                    "Duplicate native class id {id}: {previous} and {}::{}",
                    path.display(),
                    class.name
                );
            }
            ids.insert(id);
            end = end.max(id.checked_add(1).context("Native class id overflow")?);
        }
        records.push(serde_json::json!({"path": path, "module": module.name, "ownedIds": ids}));
    }
    Ok((end, records))
}

/// Install only after class-producing transforms, before module hash/cache lookup.
pub(super) fn prepare(
    args: &CompileArgs,
    ctx: &mut CompilationContext,
) -> Result<Option<serde_json::Value>> {
    let Some((start, limit)) = request(args)? else {
        return Ok(None);
    };
    if !ctx.js_modules.is_empty() {
        bail!("Native class images cannot contain JavaScript-routed modules");
    }
    let (end, modules) = owned(&ctx.native_modules, start, limit)?;
    for module in ctx.native_modules.values_mut() {
        module.native_class_image = Some((start, limit, end));
    }
    Ok(Some(
        serde_json::json!({"schema": 1, "start": start, "limit": limit,
        "usedEnd": end, "modules": modules}),
    ))
}

/// Bind the receipt to successfully emitted outputs, including object-cache hits.
pub(super) fn write_receipt(
    path: &Option<PathBuf>,
    receipt: &Option<serde_json::Value>,
    outputs: &[PathBuf],
) -> Result<()> {
    let Some(path) = path else {
        return Ok(());
    };
    let mut receipt = receipt
        .clone()
        .context("Missing native class image receipt")?;
    use sha2::{Digest, Sha256};
    let mut artifacts = Vec::new();
    let mut unique = BTreeSet::new();
    for output in outputs {
        if !unique.insert(output) {
            continue;
        }
        let bytes = std::fs::read(output)
            .with_context(|| format!("Read native image output {}", output.display()))?;
        artifacts.push(serde_json::json!({"path": output, "sha256": Sha256::digest(&bytes).iter().map(|byte| format!("{byte:02x}")).collect::<String>()}));
    }
    if artifacts.is_empty() {
        bail!("Native class image has no emitted artifacts");
    }
    receipt["artifacts"] = serde_json::Value::Array(artifacts);
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    std::fs::create_dir_all(parent)?;
    use std::io::Write;
    let mut output = tempfile::NamedTempFile::new_in(parent)?;
    output.write_all(&serde_json::to_vec_pretty(&receipt)?)?;
    output.as_file().sync_all()?;
    // Publish only the complete JSON; races must never overwrite a receipt.
    output
        .persist_noclobber(path)
        .map_err(|error| error.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn lowered(source: &str, start: u32) -> perry_hir::Module {
        let ast = perry_parser::parse_typescript(source, "classes.ts").unwrap();
        perry_hir::lower_module_full(
            &ast,
            "classes.ts",
            "classes.ts",
            start,
            perry_hir::LowerOptions::default(),
        )
        .unwrap()
        .0
    }
    #[test]
    fn final_owned_ids_cover_shapes_and_class_expressions_and_reject_overlap() {
        let mut modules = perry_hir::ModuleMap::new();
        modules.insert(
            PathBuf::from("empty.ts"),
            perry_hir::Module::new("empty.ts"),
        );
        assert_eq!(owned(&modules, 91, 200).unwrap().0, 91);
        let module = lowered(
            "class Named {} const shape = { x: 1 }; function factory() { return class {}; }",
            91,
        );
        assert!(!module.classes.is_empty());
        let max = module.classes.iter().map(|c| c.id).max().unwrap();
        modules.insert(PathBuf::from("classes.ts"), module.clone());
        assert_eq!(owned(&modules, 91, 200).unwrap().0, max + 1);
        assert!(owned(&modules, 92, 200).is_err());
        assert!(owned(&modules, 91, max).is_err());
        modules.insert(PathBuf::from("collision.ts"), module);
        assert!(
            owned(&modules, 91, 200)
                .unwrap_err()
                .to_string()
                .contains("Duplicate native class id")
        );
    }
    #[test]
    fn apple_arm64_triples_are_64_bit_native_targets() {
        for target in ["macos", "ios", "ios-simulator"] {
            let triple = perry_codegen::resolve_target_triple(target).unwrap();
            assert!(is_64_bit_native_triple(&triple), "{target}: {triple}");
        }
        assert!(is_64_bit_native_triple("x86_64-pc-windows-msvc"));
        assert!(is_64_bit_native_triple("aarch64-unknown-linux-gnu"));
        assert!(!is_64_bit_native_triple("arm64_32-apple-watchos"));
        assert!(!is_64_bit_native_triple("wasm32-unknown-unknown"));
    }
    #[test]
    fn late_specialization_and_zero_cannot_escape_final_validation() {
        let mut module = lowered("class Named {}", 91);
        let mut clone = module.classes[0].clone();
        clone.id = 1_091;
        module.classes.push(clone);
        let mut modules = perry_hir::ModuleMap::from([(PathBuf::from("classes.ts"), module)]);
        assert!(owned(&modules, 91, 200).is_err());
        assert_eq!(owned(&modules, 91, 2_000).unwrap().0, 1_092);
        modules.values_mut().next().unwrap().classes[0].id = 0;
        assert!(owned(&modules, 91, 2_000).is_err());
    }
    #[test]
    fn an_open_limit_passes_and_an_assigned_id_at_the_bound_is_refused() {
        let module = lowered("class Named {}", 7);
        let mut modules = perry_hir::ModuleMap::from([(PathBuf::from("classes.ts"), module)]);
        assert_eq!(owned(&modules, 7, LIMIT).unwrap().0, 8);
        modules.values_mut().next().unwrap().classes[0].id = 0x3FFF_FFFF;
        assert_eq!(owned(&modules, 7, LIMIT).unwrap().0, 0x4000_0000);
        modules.values_mut().next().unwrap().classes[0].id = 0x4000_0000;
        let refused = owned(&modules, 7, LIMIT).unwrap_err().to_string();
        assert!(refused.contains("id 1073741824 is not below the class id bound 1073741824"));
    }
    #[test]
    fn image_bounds_and_used_end_are_object_cache_inputs() {
        let mut module = lowered("class Named {}", 91);
        let baseline = perry_hir::stable_hash::hash_module(&module);
        module.native_class_image = Some((91, 200, 92));
        let image = perry_hir::stable_hash::hash_module(&module);
        assert_ne!(baseline, image);
        module.native_class_image = Some((91, 201, 92));
        assert_ne!(image, perry_hir::stable_hash::hash_module(&module));
        module.native_class_image = Some((91, 200, 93));
        assert_ne!(image, perry_hir::stable_hash::hash_module(&module));
    }
    #[test]
    fn receipt_requires_real_outputs_binds_bytes_and_never_overwrites() {
        let dir = tempfile::tempdir().unwrap();
        let receipt = Some(dir.path().join("receipt.json"));
        let artifact = dir.path().join("image.obj");
        let allocation =
            Some(serde_json::json!({"schema": 1, "start": 91, "limit": 200, "usedEnd": 92}));
        assert!(write_receipt(&receipt, &allocation, std::slice::from_ref(&artifact)).is_err());
        assert!(!receipt.as_ref().unwrap().exists());
        std::fs::write(&artifact, b"abc").unwrap();
        write_receipt(&receipt, &allocation, &[artifact.clone(), artifact]).unwrap();
        let saved = std::fs::read(receipt.as_ref().unwrap()).unwrap();
        let json: serde_json::Value = serde_json::from_slice(&saved).unwrap();
        assert_eq!(json["artifacts"].as_array().unwrap().len(), 1);
        assert_eq!(
            json["artifacts"][0]["sha256"],
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert!(write_receipt(&receipt, &allocation, &[dir.path().join("image.obj")]).is_err());
        assert_eq!(std::fs::read(receipt.as_ref().unwrap()).unwrap(), saved);
    }
}
