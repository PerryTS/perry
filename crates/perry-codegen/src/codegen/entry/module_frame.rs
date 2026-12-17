//! Static stack identity of source-executing module bodies.

use super::*;

pub(super) fn record(llmod: &mut LlModule, hir: &HirModule, body: &str, source: Option<&str>) {
    // CommonJS source runs inside its already named factory (labelled
    // `commonjs_frame_label` at lowering). Its initializer only calls that
    // factory and must not add a second source frame. Without a factory (the
    // flat emission: R-CJS-FLAT, #4933) the initializer runs the source and
    // is the CommonJS top-level frame.
    use perry_hir::source_remap::{baked_path, commonjs_frame_label, COMMONJS_FRAME};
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
        let url = file_url(&path());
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

fn file_url(path: &str) -> String {
    // `--source-root-target @entry`: the install root is known only at run
    // time. The mark stays as is, and the runtime puts in the URL form of the
    // root when it renders the frame.
    let mark = perry_hir::source_remap::INSTALL_ROOT_MARK;
    if let Some(rest) = path.strip_prefix(mark) {
        let mut url = format!("file://{mark}");
        for byte in rest.replace('\\', "/").bytes() {
            url_byte(&mut url, byte);
        }
        return url;
    }
    let path = path.replace('\\', "/");
    let path = if let Some(rest) = path.strip_prefix("//?/UNC/") {
        format!("//{rest}")
    } else {
        path.strip_prefix("//?/").unwrap_or(&path).to_string()
    };
    let mut url = if path.starts_with("//") {
        "file:"
    } else if path.starts_with('/') {
        "file://"
    } else {
        "file:///"
    }
    .to_string();
    for byte in path.bytes() {
        url_byte(&mut url, byte);
    }
    url
}

/// One path byte of a `file:` URL; `perry_runtime::install_root` encodes the
/// run-time root the same way.
fn url_byte(url: &mut String, byte: u8) {
    use std::fmt::Write;
    if byte <= b' ' || byte >= 0x7f || b"\"#%<>?`{}".contains(&byte) {
        write!(url, "%{byte:02X}").unwrap();
    } else {
        url.push(char::from(byte));
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn source_paths_keep_file_url_syntax() {
        assert_eq!(
            super::file_url("/app/a b#c%.mjs"),
            "file:///app/a%20b%23c%25.mjs"
        );
        assert_eq!(super::file_url(r"\\?\C:\app\a.mjs"), "file:///C:/app/a.mjs");
        assert_eq!(
            super::file_url(r"\\?\UNC\server\share\a.mjs"),
            "file://server/share/a.mjs"
        );
    }

    #[test]
    fn an_install_root_mark_stays_for_the_runtime() {
        let mark = perry_hir::source_remap::INSTALL_ROOT_MARK;
        assert_eq!(
            super::file_url(&format!("{mark}/lib/a b.mjs")),
            format!("file://{mark}/lib/a%20b.mjs")
        );
    }
}
