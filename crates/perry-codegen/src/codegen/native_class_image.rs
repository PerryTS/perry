//! Immutable class-template ownership. Fresh evaluation objects retain upstream semantics.
use crate::module::LlModule;
use anyhow::{Result, bail};
use perry_hir::Module;

pub(super) fn emit(llmod: &mut LlModule, hir: &Module, prefix: &str) -> Result<()> {
    let Some((start, limit, used_end)) = hir.native_class_image else {
        return Ok(());
    };
    if !(start > 0 && start <= used_end && used_end <= limit && limit <= 0x7fff_ff30) {
        bail!("Invalid native class image bounds");
    }
    let mut ids: Vec<u32> = hir.classes.iter().map(|class| class.id).collect();
    ids.sort_unstable();
    if !ids.windows(2).all(|pair| pair[0] != pair[1]) {
        bail!("Duplicate native class ownership");
    }
    if !ids.iter().all(|id| *id >= start && *id < used_end) {
        bail!("Native class ownership outside image");
    }
    let table = format!("perry_native_module_class_ids_{prefix}");
    let pointer = if ids.is_empty() {
        "null".to_owned()
    } else {
        llmod.add_raw_global(format!(
            "@{table} = constant [{} x i32] [{}]",
            ids.len(),
            ids.iter()
                .map(|id| format!("i32 {id}"))
                .collect::<Vec<_>>()
                .join(", ")
        ));
        format!("@{table}")
    };
    // The artifact owner emits this shared lexical token once before either descriptor.
    let token = super::native_module_token::symbol(prefix);
    let descriptor = format!("perry_native_module_class_image_{prefix}");
    llmod.add_raw_global(format!("@{descriptor} = constant {{ i32, i32, ptr, ptr, i64, i32, i32, i32, i32 }} {{ i32 1, i32 0, ptr @{token}, ptr {pointer}, i64 {}, i32 {start}, i32 {limit}, i32 {used_end}, i32 0 }}", ids.len()));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn emit(llmod: &mut LlModule, hir: &Module, prefix: &str) -> Result<()> {
        super::super::native_module_token::emit(llmod, prefix);
        super::emit(llmod, hir, prefix)
    }

    fn image(ids: &[u32], end: u32) -> Module {
        let ast = perry_parser::parse_typescript("class A {}", "image.ts").unwrap();
        let mut hir = perry_hir::lower_module_full(
            &ast,
            "image",
            "image.ts",
            41,
            perry_hir::LowerOptions::default(),
        )
        .unwrap()
        .0;
        let template = hir.classes[0].clone();
        hir.classes = ids
            .iter()
            .map(|id| {
                let mut class = template.clone();
                class.id = *id;
                class
            })
            .collect();
        hir.native_class_image = Some((41, 90, end));
        hir
    }
    #[test]
    fn descriptor_has_sorted_inventory_and_token_relocation() {
        let mut ll = LlModule::new("x86_64-pc-windows-msvc");
        emit(&mut ll, &image(&[44, 41], 45), "classes").unwrap();
        let ir = ll.to_ir();
        assert!(ir.contains(
            "@perry_native_module_class_ids_classes = constant [2 x i32] [i32 41, i32 44]"
        ));
        assert!(ir.contains("@perry_native_module_token_classes = constant i8 0"));
        assert!(ir.contains("i32 1, i32 0, ptr @perry_native_module_token_classes, ptr @perry_native_module_class_ids_classes, i64 2, i32 41, i32 90, i32 45, i32 0"));
    }
    #[test]
    fn empty_member_keeps_image_end_and_malformed_ownership_fails_closed() {
        let mut ll = LlModule::new("x86_64-pc-windows-msvc");
        emit(&mut ll, &image(&[], 45), "empty").unwrap();
        assert!(
            ll.to_ir()
                .contains("ptr null, i64 0, i32 41, i32 90, i32 45, i32 0")
        );
        for ids in [&[41, 41][..], &[0][..], &[45][..]] {
            assert!(emit(&mut ll, &image(ids, 45), "bad").is_err());
        }
    }
    #[test]
    fn split_units_preserve_one_descriptor_definition_and_its_token() {
        let mut ll = LlModule::new("x86_64-pc-windows-msvc");
        emit(&mut ll, &image(&[41], 42), "split").unwrap();
        for name in ["first", "second"] {
            ll.define_function(name, crate::types::I32, vec![])
                .create_block("entry")
                .ret(crate::types::I32, "0");
        }
        let units = ll.render_codegen_units(2);
        assert_eq!(units.len(), 2, "exercise the split path");
        let definitions = |name: &str| {
            units
                .iter()
                .flat_map(|unit| unit.lines())
                .filter(|line| line.starts_with(name) && !line.contains(" = external "))
                .count()
        };
        assert_eq!(definitions("@perry_native_module_class_image_split ="), 1);
        assert_eq!(definitions("@perry_native_module_token_split ="), 1);
        assert_eq!(definitions("@perry_native_module_class_ids_split ="), 1);
    }
}
