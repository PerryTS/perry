//! Where this compile's objects go (see `compile/object_staging.rs`).

use super::*;

/// Where this compile's objects are written.
pub(super) struct ObjectOutput {
    pub(super) object_staging: Option<super::super::object_staging::StagingDir>,
    pub(super) no_link_destination: super::super::object_staging::NoLinkDestination,
    pub(super) object_output_dir: PathBuf,
}

pub(super) fn stage(args: &CompileArgs, total_codegen_modules: usize) -> Result<ObjectOutput> {
    // Where this compile's objects go — see `compile/object_staging.rs`.
    //
    // #7167: only a compile that is going to *link* gets a temp staging
    // directory, and that directory is removed by `Drop` rather than by a
    // cleanup call each exit has to remember. `--no-link` gets none at all:
    // its objects are the product, so they are delivered to `-o` and stay
    // there. The old code created the staging dir unconditionally and removed
    // it on the two link exits only, so every `--no-link` compile leaked one
    // — unbounded in compiles, because the name carries pid + nanos.
    let object_staging: Option<object_staging::StagingDir> = if args.no_link {
        None
    } else {
        let staging = object_staging::StagingDir::create()?;
        if args.keep_intermediates {
            // `--keep-intermediates` is the single opt-in for keeping the
            // staged objects. Disarmed once, here, where the directory is
            // created — not re-checked at each exit.
            staging.keep();
        }
        Some(staging)
    };
    let no_link_destination =
        object_staging::NoLinkDestination::resolve(args.output.as_deref(), total_codegen_modules);
    let object_output_dir: PathBuf = match &object_staging {
        Some(staging) => staging.path().to_path_buf(),
        None => {
            no_link_destination.prepare()?;
            no_link_destination.dir().to_path_buf()
        }
    };
    Ok(ObjectOutput {
        object_staging,
        no_link_destination,
        object_output_dir,
    })
}
