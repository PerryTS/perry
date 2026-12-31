//! Static stack identity of source-executing module bodies.

use super::*;

pub(super) fn record(llmod: &mut LlModule, hir: &HirModule, body: &str, source: Option<&str>) {
    // CommonJS source runs inside its already named factory (labelled
    // `commonjs_frame_label` at lowering). Its initializer only calls that
    // factory and must not add a second source frame. Without a factory (the
    // flat emission: R-CJS-FLAT, #4933) the initializer runs the source and
    // is the CommonJS top-level frame.
    use perry_hir::source_remap::{COMMONJS_FRAME, baked_path, commonjs_frame_label};
    let path = || baked_path(source.unwrap_or(&hir.name));
    let name = if crate::collectors::is_cjs_wrapped_module(hir) {
        if hir
            .closure_display_names
            .values()
            .any(|n| n.starts_with(COMMONJS_FRAME))
        {
            None
        } else {
            let (global, byte_len) = llmod.add_string_constant(&commonjs_frame_label(&path()));
            Some(crate::fn_info::RetainedName {
                global,
                byte_len,
                image: false,
            })
        }
    } else {
        let url = perry_hir::source_remap::baked_url(&path());
        let (global, byte_len) = llmod.add_string_constant(&url);
        Some(crate::fn_info::RetainedName {
            global,
            byte_len,
            image: false,
        })
    };
    llmod.note_fn_info(body, |facts| {
        facts.module_frame = true;
        facts.name = name;
    });
}

#[cfg(test)]
mod tests {
    use perry_hir::source_remap::baked_url;

    #[test]
    fn source_paths_keep_file_url_syntax() {
        assert_eq!(baked_url("/app/a b#c%.mjs"), "file:///app/a%20b%23c%25.mjs");
        assert_eq!(baked_url(r"\\?\C:\app\a.mjs"), "file:///C:/app/a.mjs");
        assert_eq!(
            baked_url(r"\\?\UNC\server\share\a.mjs"),
            "file://server/share/a.mjs"
        );
    }

    #[test]
    fn an_install_root_mark_stays_for_the_runtime() {
        let mark = perry_hir::source_remap::INSTALL_ROOT_MARK;
        assert_eq!(
            baked_url(&format!("{mark}/lib/a b.mjs")),
            format!("file://{mark}/lib/a%20b.mjs")
        );
    }
}
