//! The static shape seed object the entry's layout image names.

use super::super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn write_object(
    args: &CompileArgs,
    format: OutputFormat,
    object_output_dir: &PathBuf,
    program_layout_ordinals: &std::sync::Arc<perry_codegen::ProgramLayoutOrdinals>,
    program_layouts: &std::sync::Arc<perry_codegen::ProgramLayouts>,
    program_static_seeds: std::sync::Mutex<BTreeMap<u32, perry_codegen::BirthShape>>,
    target: &Option<String>,
    verbose: u8,
) -> Result<Option<PathBuf>> {
    let program_static_seeds: Vec<(u32, perry_codegen::BirthShape)> = program_static_seeds
        .into_inner()
        .unwrap_or_else(|e| e.into_inner())
        .into_iter()
        .collect();
    // A dynamic-layout native image owns no static identities: its layout
    // image names no seed table (`ProgramLayoutOrdinals::seed_table`), so it
    // emits no seed unit and several such images link next to the one image
    // that owns the program rows and `perry_static_seeds`.
    let seed_path = if program_layout_ordinals.dynamic_layouts {
        if !program_static_seeds.is_empty() {
            return Err(anyhow!(
                "--native-dynamic-layouts: this image still has {} static shape seed(s)",
                program_static_seeds.len()
            ));
        }
        None
    } else {
        if matches!(format, OutputFormat::Text) && verbose > 0 {
            eprintln!("  static shape seeds: {}", program_static_seeds.len());
        }
        let seed_bytes = perry_codegen::stubs::generate_static_shape_seed_object_with_plan(
            &program_static_seeds,
            &program_layout_ordinals,
            target.as_deref(),
            perry_codegen::CompileOptions::image_is_permanent(
                &args.output_type,
                args.unloadable_image,
            ),
            &program_layouts,
        )?;
        let seed_path = object_output_dir.join("_perry_static_shape_seeds.o");
        fs::write(&seed_path, &seed_bytes)?;
        Some(seed_path)
    };

    // Standalone WASI (#11379): link the wasm32 objects against the runtime
    // built for wasm32-wasip2 (`wasi`) or wasm32-wasip1 (`wasip1`) and stop;
    // none of the native link machinery below (auto-optimize, stdlib, stubs,
    // link cache) applies.
    Ok(seed_path)
}
