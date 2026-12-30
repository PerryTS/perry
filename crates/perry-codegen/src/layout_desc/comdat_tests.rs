use super::*;
use crate::layout_desc::ImageDescriptorHead;

#[test]
fn comdat_atoms_preserve_identity_and_keep_local_bindings_distinct() {
    for target in [
        "x86_64-unknown-linux-gnu",
        "x86_64-pc-windows-msvc",
        "aarch64-apple-darwin",
    ] {
        COLOURS.with(|c| c.borrow_mut().clear());
        let mut m = LlModule::new(target);
        let mut strings = StringPool::with_prefix("comdat".into());
        let mut emitted = BTreeMap::new();
        let string = atom(&mut m, &mut strings, &mut emitted, "shared").unwrap();
        let mut weak = vec![string];
        for key in [
            create_families::ImageKey::WellKnown(0),
            create_families::ImageKey::Registered("shared".into()),
        ] {
            weak.push(symbol_atom(&mut m, &mut strings, &mut emitted, "a", &key).0);
        }
        let key = create_families::ImageKey::Local(1);
        let a = symbol_atom(&mut m, &mut strings, &mut emitted, "a", &key).0;
        let b = symbol_atom(&mut m, &mut strings, &mut emitted, "b", &key).0;
        assert_ne!(a, b);
        // Two codegen units must preserve weak ownership and declare COMDATs
        // only alongside their sole defining unit, including orphaned atoms.
        for name in ["first", "second"] {
            let block = m
                .define_function(name, crate::types::PTR, vec![])
                .create_block("entry");
            block.ret(crate::types::PTR, &format!("@{}", weak[0]));
        }
        let whole = m.to_ir();
        #[cfg(feature = "llvm-inprocess")]
        assert_eq!(
            m.skeleton_ir().contains(" = comdat any"),
            !target.contains("apple")
        );
        let units = m.render_codegen_units(2);
        for name in &weak {
            let storage = if target.contains("windows") {
                "constant"
            } else {
                "global"
            };
            let definition = format!("@{name} = weak_odr {storage}");
            assert!(whole.contains(&definition));
            assert!(units.iter().any(|ir| ir.contains(&definition)));
            for ir in std::iter::once(&whole).chain(units.iter()) {
                if ir.contains(&definition) {
                    assert_eq!(
                        ir.contains(&format!("${name} = comdat any")),
                        !target.contains("apple")
                    );
                    if target.contains("windows") {
                        assert!(ir.contains(&format!(" /INCLUDE:{name}")));
                    }
                } else {
                    assert!(!ir.contains(&format!("${name} = comdat any")));
                }
            }
        }
        for name in [a, b] {
            let storage = if target.contains("windows") {
                "constant"
            } else {
                "global"
            };
            assert!(whole.contains(&format!("@{name} = internal {storage}")));
            assert!(!whole.contains(&format!("${name} = comdat")));
            assert!(!whole.contains(&format!(" /INCLUDE:{name}")));
        }
    }
}

#[cfg(feature = "llvm-inprocess")]
#[test]
fn coff_comdat_atom_retention_survives_object_emission() {
    let target = "x86_64-pc-windows-msvc";
    let mut m = LlModule::new(target);
    m.add_coalesced_global(
        "iteration_atom",
        "@iteration_atom = weak_odr constant i64 123, section \".perryatm$m\", align 8".into(),
    );
    // Literal contents must never be mistaken for the global's attributes.
    m.add_coalesced_global(
        "literal",
        "@literal = weak_odr constant [17 x i8] c\"weak_odr global \\00\", section \".perrystr$m\", align 8".into(),
    );
    let ir = m.to_ir();
    assert!(!ir.contains(" /INCLUDE:literal"));
    let objects = crate::inprocess::compile_ll_to_object_inprocess(
        ir,
        target,
        &["-O2".into()],
        "comdat-atom-test",
        false,
    )
    .expect("COFF data COMDAT and retention directive must assemble");
    assert_eq!(objects.len(), 1);
    assert!(
        objects[0]
            .windows(b" /INCLUDE:iteration_atom".len())
            .any(|bytes| bytes == b" /INCLUDE:iteration_atom")
    );
}

/// A namespace layout is one descriptor per content. Two modules with
/// equal (name, attributes) lists name and define the same descriptor, its
/// key and index arrays and its image key list, each `weak_odr` in a COMDAT
/// (none on Mach-O): the arrays in their own, the list in the descriptor's,
/// before its ELF `!associated` tie. A different list is another descriptor.
#[test]
fn equal_namespace_layouts_coalesce_into_one_descriptor() {
    let keys = |attrs: u8| vec![("count".to_string(), attrs), ("label".to_string(), 0u8)];
    let desc = namespace_desc_symbol(&keys(0));
    assert_eq!(desc, namespace_desc_symbol(&keys(0)));
    assert_ne!(desc, namespace_desc_symbol(&keys(1)));
    assert_ne!(desc, namespace_desc_symbol(&[("count".to_string(), 0)]));
    for target in [
        "x86_64-unknown-linux-gnu",
        "x86_64-pc-windows-msvc",
        "aarch64-apple-darwin",
    ] {
        let mut irs = Vec::new();
        for module in ["a", "b"] {
            COLOURS.with(|c| c.borrow_mut().clear());
            crate::layout_ordinals::begin_module(module, Default::default(), true);
            let mut m = LlModule::new(target);
            let mut strings = StringPool::with_prefix(module.into());
            let mut emitted = BTreeMap::new();
            let image_keys: Vec<(String, u64, u8)> = keys(0)
                .iter()
                .map(|(k, attrs)| {
                    let a = atom(&mut m, &mut strings, &mut emitted, k).unwrap();
                    (a, fnv1a(k.as_bytes()), *attrs)
                })
                .collect();
            let sect = section(
                target,
                "perry_layouts",
                "__DATA,__perry_layouts",
                ".perrylay$m",
            );
            emit_image_descriptor(
                &mut m,
                &sect,
                &desc,
                &image_keys,
                ImageDescriptorHead {
                    family: (fnv1a(desc.as_bytes()) as u32) & 0x7FFF_FFFF,
                    proto: "1",
                    variant: crate::runtime_abi::LAYOUT_VARIANT_NAMESPACE,
                    integrity: crate::runtime_abi::LAYOUT_INTEGRITY_NON_EXTENSIBLE,
                    coalesced: true,
                },
            );
            let inputs = crate::layout_ordinals::take_module_layout_inputs();
            assert_eq!(inputs.len(), 1);
            irs.push((inputs, m.to_ir()));
        }
        assert_eq!(irs[0].0, irs[1].0, "one plan key in both modules");
        for (_, ir) in &irs {
            for name in [
                desc.clone(),
                format!("perry_layout_keys_{desc}"),
                format!("perry_layout_index_{desc}"),
                format!("{desc}_image_keys"),
            ] {
                let line = ir
                    .lines()
                    .find(|l| l.starts_with(&format!("@{name} = ")))
                    .unwrap_or_else(|| panic!("{target}: no @{name}"));
                assert!(line.contains(" = weak_odr "), "{line}");
                // The image key list is tied to its descriptor (`!associated`)
                // and shares its COMDAT, so a link keeps both or neither.
                let leader = if name.ends_with("_image_keys") {
                    &desc
                } else {
                    &name
                };
                let comdat = format!("comdat(${leader})");
                assert_eq!(line.contains(&comdat), !target.contains("apple"), "{line}");
                assert_eq!(
                    ir.contains(&format!("${name} = comdat any")),
                    !target.contains("apple") && leader == &name
                );
                assert_eq!(
                    crate::module::comdat_leader(line),
                    (leader != &name && !target.contains("apple")).then(|| format!("@{desc}"))
                );
                if let Some(at) = line.find(", !associated") {
                    assert!(target.contains("linux"));
                    assert!(line.find(&comdat).unwrap() < at, "{line}");
                }
            }
        }
        #[cfg(feature = "llvm-inprocess")]
        if !target.contains("windows") {
            // Image literals are defined by the linked image; a module only
            // declares them.
            let mut ir = irs[0].1.clone();
            let literals: std::collections::BTreeSet<String> = ir
                .match_indices("@perry_image_literal_")
                .map(|(at, _)| {
                    ir[at + 1..]
                        .chars()
                        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                        .collect()
                })
                .collect();
            for name in literals {
                if !ir.contains(&format!("@{name} = ")) {
                    ir.push_str(&format!("@{name} = external global i8\n"));
                }
            }
            let objects = crate::inprocess::compile_ll_to_object_inprocess(
                ir,
                target,
                &["-O2".into()],
                "namespace-coalesce-test",
                false,
            )
            .expect("a coalesced namespace descriptor must assemble");
            assert_eq!(objects.len(), 1);
        }
    }
}
