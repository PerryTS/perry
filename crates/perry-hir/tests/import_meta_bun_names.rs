//! `import.meta.dir`, `file` and `path` exist only where the driver says the
//! program has them.

use perry_hir::{
    Expr, Stmt, lower_module, set_import_meta_bun_names, take_import_meta_bun_names_missed,
};
use perry_parser::parse_typescript;

fn lower(source: &str, present: bool) -> (perry_hir::Module, bool) {
    let parsed = parse_typescript(source, "/tmp/owner/entry.ts").unwrap();
    set_import_meta_bun_names(present);
    let module = lower_module(&parsed, "entry", "/tmp/owner/entry.ts").unwrap();
    let missed = take_import_meta_bun_names_missed();
    set_import_meta_bun_names(false);
    (module, missed)
}

fn init_of<'a>(module: &'a perry_hir::Module, binding: &str) -> &'a Expr {
    module
        .init
        .iter()
        .find_map(|stmt| match stmt {
            Stmt::Let {
                name,
                init: Some(init),
                ..
            } if name == binding => Some(init),
            _ => None,
        })
        .unwrap()
}

const READS: &str = "export const dir = import.meta.dir;
    export const file = import.meta['file'];
    export const path = import.meta.path;";

#[test]
fn the_names_are_the_directory_the_base_name_and_the_file() {
    let (module, missed) = lower(READS, true);
    for (binding, expected) in [
        ("dir", "/tmp/owner"),
        ("file", "entry.ts"),
        ("path", "/tmp/owner/entry.ts"),
    ] {
        assert!(
            matches!(init_of(&module, binding), Expr::String(value) if value == expected),
            "{binding}: {:?}",
            init_of(&module, binding)
        );
    }
    assert!(!missed);
}

#[test]
fn without_the_names_a_read_is_undefined_and_reported() {
    let (module, missed) = lower(READS, false);
    for binding in ["dir", "file", "path"] {
        assert!(matches!(init_of(&module, binding), Expr::Undefined));
    }
    assert!(missed);
}

#[test]
fn the_object_has_the_names_only_when_the_program_does() {
    let source = "export const meta = import.meta;";
    let (with, missed) = lower(source, true);
    assert!(format!("{:?}", with.init).contains(r#"("dir", "#));
    assert!(!missed);
    let (without, missed) = lower(source, false);
    assert!(!format!("{:?}", without.init).contains(r#"("dir", "#));
    assert!(missed);
}

#[test]
fn a_module_that_reads_only_nodes_names_reports_nothing() {
    let (_, missed) = lower("export const dir = import.meta.dirname;", false);
    assert!(!missed);
}
