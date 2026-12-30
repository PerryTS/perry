//! SNAP objects: the TLS anchors around the program objects, and the image run
//! that links B0, runs it to the cut and relinks with the image section.

use super::super::*;
use super::{LinkObjects, TailContext};

/// Appends to `PERRY_EXTRA_LINK_ARGS` for one SNAP link and restores the
/// previous value on drop, so a failed B0 or B1 link cannot leave the image
/// section flag set for the next link in this process. The link cache keys on
/// the variable, so it sees the arguments the link actually used.
pub(super) struct ExtraLinkArgs(Option<String>);

impl ExtraLinkArgs {
    pub(super) fn append(extra: &str) -> Self {
        let old = std::env::var("PERRY_EXTRA_LINK_ARGS").ok();
        let new = format!("{} {extra}", old.as_deref().unwrap_or(""));
        unsafe { std::env::set_var("PERRY_EXTRA_LINK_ARGS", new) };
        Self(old)
    }
}

impl Drop for ExtraLinkArgs {
    fn drop(&mut self) {
        match &self.0 {
            Some(v) => unsafe { std::env::set_var("PERRY_EXTRA_LINK_ARGS", v) },
            None => unsafe { std::env::remove_var("PERRY_EXTRA_LINK_ARGS") },
        }
    }
}

pub(super) fn verify(
    exe_path: &Path,
    image_prep: &mut Option<super::super::super::snap_image_emit::Prepared>,
) -> Result<()> {
    if let Some(p) = image_prep.take() {
        match super::super::super::snap_image_emit::verify(exe_path, &p) {
            Ok(report) => {
                let _ = fs::write(format!("{}.snapimg.txt", exe_path.display()), report);
            }
            Err(why) => return Err(anyhow::anyhow!("snap image: {why}")),
        }
    }
    Ok(())
}

/// The objects and arguments of the program's link, with the image unit when
/// one was made.
pub(super) struct ImageLink {
    pub(super) paths: Vec<PathBuf>,
    pub(super) fingerprints: Vec<Option<String>>,
    pub(super) prepared: Option<super::super::super::snap_image_emit::Prepared>,
    pub(super) args: Option<ExtraLinkArgs>,
}

pub(super) fn prepare(link: &LinkInvocation<'_>, object_output_dir: &Path) -> Result<ImageLink> {
    let LinkInvocation {
        target,
        obj_fingerprints,
        obj_paths,
        exe_path,
        ..
    } = *link;

    // Image run (`PERRY_SNAP_IMAGE_RUN`): link B0, run it to the cut, then link
    // B1 with the image section (see `snap_image_emit`).
    let mut image_objs = obj_paths.to_vec();
    let mut image_fps = obj_fingerprints.to_vec();
    let mut image_prep = None;
    let mut image_args = None;
    if perry_codegen::stubs::snap_image_run()
        && target.is_none()
        && cfg!(all(target_os = "linux", target_arch = "x86_64"))
    {
        let b0 = PathBuf::from(format!("{}.b0", exe_path.display()));
        let (hold_obj, hold_arg) =
            super::super::super::snap_image_emit::placeholder(object_output_dir, target)
                .map_err(|e| anyhow::anyhow!("snap image: {e}"))?;
        let mut b0_objs = obj_paths.to_vec();
        let mut b0_fps = obj_fingerprints.to_vec();
        b0_objs.push(hold_obj);
        b0_fps.push(None);
        let b0_args = ExtraLinkArgs::append(&hold_arg);
        let b0_link = build_and_run_link(LinkInvocation {
            obj_paths: &b0_objs,
            obj_fingerprints: &b0_fps,
            exe_path: &b0,
            ..*link
        });
        drop(b0_args);
        b0_link?;
        match super::super::super::snap_image_emit::prepare(&b0, object_output_dir, target) {
            Ok(p) => {
                image_objs.push(p.object.clone());
                image_fps.push(None);
                image_args = Some(ExtraLinkArgs::append(&hold_arg));
                image_prep = Some(p);
            }
            Err(why) => eprintln!("perry: snap image: no image: {why}"),
        }
    }
    Ok(ImageLink {
        paths: image_objs,
        fingerprints: image_fps,
        prepared: image_prep,
        args: image_args,
    })
}

pub(super) fn push_tls_anchors(cx: &TailContext<'_>, objects: &mut LinkObjects) -> Result<()> {
    let TailContext {
        object_output_dir,
        target,
        ..
    } = *cx;
    let LinkObjects {
        cleanup_paths: obj_cleanup_paths,
        fingerprints: obj_fingerprints,
        paths: obj_paths,
    } = objects;

    if std::env::var_os("PERRY_SNAP_CENSUS").is_some_and(|v| !v.is_empty())
        || perry_codegen::stubs::snap_image_run()
    {
        for end in [false, true] {
            let bytes =
                perry_codegen::stubs::generate_snap_tls_anchor_object(end, target.as_deref())?;
            let path = object_output_dir.join(if end {
                "_perry_snap_tls_end.o"
            } else {
                "_perry_snap_tls_begin.o"
            });
            fs::write(&path, &bytes)?;
            obj_cleanup_paths.push(path.clone());
            if end {
                obj_paths.push(path);
                obj_fingerprints.push(None);
            } else {
                obj_paths.insert(0, path);
                obj_fingerprints.insert(0, None);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::ExtraLinkArgs;

    const VAR: &str = "PERRY_EXTRA_LINK_ARGS";

    fn failing_link(section: &str) -> anyhow::Result<()> {
        let _args = ExtraLinkArgs::append(section);
        assert_eq!(
            std::env::var(VAR).unwrap(),
            "-Wl,-why_live,_x -Wl,--section"
        );
        anyhow::bail!("B1 link failed")
    }

    #[test]
    fn failed_image_link_restores_extra_link_args() {
        let _env = crate::test_env_lock::env_lock();
        let saved = std::env::var(VAR).ok();
        unsafe { std::env::set_var(VAR, "-Wl,-why_live,_x") };
        assert!(failing_link("-Wl,--section").is_err());
        assert_eq!(std::env::var(VAR).unwrap(), "-Wl,-why_live,_x");
        unsafe { std::env::remove_var(VAR) };
        drop(ExtraLinkArgs::append("-Wl,--section"));
        assert!(std::env::var_os(VAR).is_none());
        match saved {
            Some(v) => unsafe { std::env::set_var(VAR, v) },
            None => unsafe { std::env::remove_var(VAR) },
        }
    }
}
