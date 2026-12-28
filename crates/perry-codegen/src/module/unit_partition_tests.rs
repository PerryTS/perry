//! Regression coverage for globals retained without function-body references.

use super::LlModule;
use crate::types::{PTR, VOID};

#[test]
fn owner_only_dispatch_resolves_bytes_in_another_unit() {
    for target in [
        "x86_64-unknown-linux-gnu",
        "x86_64-pc-windows-msvc",
        "arm64-apple-macosx15.0.0",
    ] {
        let mut module = LlModule::new(target);
        module.add_named_string_constant("m_.str.67.bytes", 8, "c\"segment\\00\"");
        module.add_raw_global(
            "@m_.str.67.dispatch = private unnamed_addr constant { i32, i32, i64, ptr } \
             { i32 7, i32 0, i64 0, ptr @m_.str.67.bytes }"
                .to_string(),
        );
        module.declare_function("consume", VOID, &[PTR]);
        // The largest function takes unit 0; only the smaller function uses
        // the bytes. The unreferenced dispatch descriptor falls back to unit 0.
        let block = module
            .define_function("big", VOID, vec![])
            .create_block("entry");
        for _ in 0..20 {
            block.call_void("consume", &[(PTR, "null")]);
        }
        block.ret_void();
        module
            .define_function("bytes_user", PTR, vec![])
            .create_block("entry")
            .ret(PTR, "@m_.str.67.bytes");

        let parts = module.codegen_unit_parts(2);
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0].funcs[0].name, "big");
        assert_eq!(parts[1].funcs[0].name, "bytes_user");
        assert!(parts[0].pre.contains("@m_.str.67.dispatch ="));
        assert!(!parts[1].pre.contains("@m_.str.67.dispatch ="));

        // Parse the skeleton itself: this is where native construction failed
        // in #10152, before there were any function bodies to dump.
        #[cfg(feature = "llvm-inprocess")]
        for part in &parts {
            let context = inkwell::context::Context::create();
            let skeleton = format!("{}{}", part.pre, part.post);
            crate::inprocess::parse_ir_text(&context, &skeleton, "dispatch_skeleton")
                .expect("retained dispatch initializer must resolve its bytes")
                .verify()
                .expect("valid unit skeleton");
        }

        if target.contains("apple") {
            for part in &parts {
                assert!(part.pre.contains(
                    "@m_.str.67.bytes = linkonce_odr hidden unnamed_addr constant [8 x i8]"
                ));
            }
        } else {
            assert!(
                parts[0]
                    .pre
                    .contains("@m_.str.67.bytes = external hidden constant [8 x i8]")
            );
            assert!(
                parts[1]
                    .pre
                    .contains("@m_.str.67.bytes = hidden unnamed_addr constant [8 x i8]")
            );
        }
    }
}

#[test]
fn owner_only_global_dependencies_are_transitive() {
    let mut module = LlModule::new("x86_64-unknown-linux-gnu");
    module.add_internal_constant("anchor", PTR, "@middle");
    module.add_internal_constant("middle", PTR, "@payload");
    module.add_internal_constant("payload", PTR, "null");
    module.declare_function("consume", VOID, &[PTR]);
    let block = module
        .define_function("big", VOID, vec![])
        .create_block("entry");
    for _ in 0..20 {
        block.call_void("consume", &[(PTR, "null")]);
    }
    block.ret_void();
    module
        .define_function("middle_user", PTR, vec![])
        .create_block("entry")
        .ret(PTR, "@middle");

    let units = module.render_codegen_units(2);
    assert!(units[0].contains("@anchor = hidden constant ptr @middle"));
    assert!(units[0].contains("@middle = external hidden constant ptr"));
    assert!(units[0].contains("@payload = external hidden constant ptr"));
    assert!(units[1].contains("@middle = hidden constant ptr @payload"));
    assert!(units[1].contains("@payload = hidden constant ptr null"));
    assert!(!units[1].contains("@anchor ="));
}

#[test]
fn cross_unit_globals_keep_local_binding_and_tls_model() {
    use crate::types::I64;
    for target in [
        "x86_64-unknown-linux-gnu",
        "x86_64-pc-windows-msvc",
        "arm64-apple-macosx15.0.0",
    ] {
        let mut module = LlModule::new(target);
        module.add_internal_global("module_slot", I64, "7");
        module
            .add_raw_global("@module_tls = internal thread_local(initialexec) global i64 9".into());
        module.declare_function("consume", VOID, &[PTR]);
        for name in ["first", "second"] {
            let block = module
                .define_function(name, VOID, vec![])
                .create_block("entry");
            block.call_void("consume", &[(PTR, "@module_slot")]);
            block.call_void("consume", &[(PTR, "@module_tls")]);
            block.ret_void();
        }
        let units = module.render_codegen_units(2);
        assert_eq!(units.len(), 2);
        for (name, prefix, init) in [
            ("module_slot", "", "7"),
            ("module_tls", "thread_local(initialexec) ", "9"),
        ] {
            if target.contains("apple") {
                for unit in &units {
                    assert!(
                        unit.contains(&format!(
                            "@{name} = linkonce_odr hidden {prefix}global i64 {init}"
                        )),
                        "{unit}"
                    );
                }
            } else {
                assert_eq!(
                    units
                        .iter()
                        .filter(|unit| unit
                            .contains(&format!("@{name} = hidden {prefix}global i64 {init}")))
                        .count(),
                    1,
                    "one hidden owning definition: {units:?}"
                );
                assert_eq!(
                    units
                        .iter()
                        .filter(|unit| unit
                            .contains(&format!("@{name} = external hidden {prefix}global i64")))
                        .count(),
                    1,
                    "one hidden cross-unit declaration: {units:?}"
                );
            }
        }
        #[cfg(feature = "llvm-inprocess")]
        for unit in &units {
            let context = inkwell::context::Context::create();
            crate::inprocess::parse_ir_text(&context, unit, "hidden_unit")
                .unwrap()
                .verify()
                .unwrap();
        }
    }
}

#[test]
fn executable_definitions_are_hidden_but_imports_and_library_exports_stay_visible() {
    use crate::types::I64;
    let mut module = LlModule::new("x86_64-unknown-linux-gnu");
    module.add_global("module_public", I64, "7");
    module.add_external_global("embedder_data", I64);
    for name in ["first", "second"] {
        module
            .define_function(name, PTR, vec![])
            .create_block("entry")
            .ret(PTR, "@module_public");
    }
    let library = module.render_codegen_units(2);
    assert!(
        library
            .iter()
            .any(|unit| unit.contains("@module_public = global i64 7"))
    );
    assert!(
        library
            .iter()
            .any(|unit| unit.contains("@module_public = external global i64"))
    );
    module.bind_generated_globals_to_image();
    let executable = module.render_codegen_units(2);
    assert!(
        executable
            .iter()
            .any(|unit| unit.contains("@module_public = hidden global i64 7"))
    );
    assert!(
        executable
            .iter()
            .any(|unit| unit.contains("@module_public = external hidden global i64"))
    );
    assert!(
        executable
            .iter()
            .any(|unit| unit.contains("@embedder_data = external global i64"))
    );
    assert!(
        !executable
            .iter()
            .any(|unit| unit.contains("@embedder_data = external hidden"))
    );
}

#[cfg(all(
    feature = "llvm-inprocess",
    target_os = "linux",
    target_arch = "x86_64"
))]
#[test]
fn split_global_declarations_match_native_and_text_streams() {
    use crate::types::I64;
    fn fixture() -> LlModule {
        let mut module = LlModule::new("x86_64-unknown-linux-gnu");
        module.add_internal_global("module_slot", I64, "7");
        // Lowering can import a symbol before defining it. The definition is
        // authoritative; native freeze must not append this stale declaration.
        module.declarations.push((
            "module_slot".into(),
            "@module_slot = external global i64".into(),
        ));
        for name in ["first", "second"] {
            let block = module
                .define_function(name, I64, vec![])
                .create_block("entry");
            let value = block.load(I64, "@module_slot");
            block.ret(I64, &value);
        }
        module
    }
    let _native = crate::codegen::helpers::NativeRootsPin::native();
    let text =
        crate::linker::compile_streamed_units_to_object(fixture().into_codegen_unit_texts(2), None)
            .unwrap();
    let native = crate::native_emit::compile_module_units_native(
        &mut fixture(),
        2,
        None,
        "split_global_declarations",
    )
    .unwrap();
    assert_eq!(
        native, text,
        "global visibility must be identical in both streams"
    );
}

#[test]
fn hidden_image_literals_keep_cross_module_coalescing() {
    use super::{hidden_global_definition, make_unique_owner_global};
    let definition = hidden_global_definition("@image = weak_odr constant [2 x i8] c\"a\\00\"");
    assert_eq!(
        definition,
        "@image = weak_odr hidden constant [2 x i8] c\"a\\00\""
    );
    assert_eq!(make_unique_owner_global(&definition), definition);
}

/// fn_record's image descriptor is `linkonce_odr` in every module, one copy per
/// program. In a split module its owner must keep it weak: a strong owner and
/// the other modules' weak copies share one COMDAT group, which lld rejects.
#[test]
fn cross_module_linkonce_owner_stays_weak() {
    use super::make_unique_owner_global;
    for format in [
        crate::fn_record::RecordFormat::Elf,
        crate::fn_record::RecordFormat::MachO,
    ] {
        for (_, line) in crate::fn_record::image_lines(format) {
            if !line.contains(" = linkonce_odr ") {
                continue;
            }
            let owned = make_unique_owner_global(&line);
            assert_eq!(owned, line.replacen(" = linkonce_odr ", " = weak_odr ", 1));
        }
    }
    assert_eq!(
        make_unique_owner_global("@g = linkonce hidden constant i32 0"),
        "@g = weak hidden constant i32 0"
    );
}

#[test]
fn mach_o_offset_alias_has_one_hidden_owner() {
    fn fixture() -> LlModule {
        let mut module = LlModule::new("arm64-apple-macosx15.0.0");
        module.add_raw_global("@payload = weak_odr constant [4 x i8] c\"abc\\00\"".into());
        module.add_raw_global(
            "@fnname = private alias i8, getelementptr (i8, ptr @payload, i64 1)".into(),
        );
        for name in ["first", "second"] {
            module
                .define_function(name, PTR, vec![])
                .create_block("entry")
                .ret(PTR, "@fnname");
        }
        module.bind_generated_globals_to_image();
        module
    }
    let units = fixture().render_codegen_units(2);
    assert_eq!(
        units
            .iter()
            .filter(|unit| unit.contains("@fnname = hidden alias i8,"))
            .count(),
        1
    );
    assert_eq!(
        units
            .iter()
            .filter(|unit| unit.contains("@fnname = external hidden global i8"))
            .count(),
        1
    );
    assert!(
        units
            .iter()
            .all(|unit| !unit.contains("@fnname = linkonce_odr"))
    );
    #[cfg(all(feature = "llvm-inprocess", target_os = "macos"))]
    {
        let _native = crate::codegen::helpers::NativeRootsPin::native();
        let object = crate::native_emit::compile_module_units_native(
            &mut fixture(),
            2,
            None,
            "hidden_offset_alias",
        )
        .expect("hidden Mach-O offset aliases must survive the partial link");
        assert!(!object.is_empty());
    }
}

#[test]
fn binding_generated_data_preserves_named_metadata() {
    let mut module = LlModule::new("x86_64-unknown-linux-gnu");
    // The fallback probe descriptor is carried by add_raw_global too; it is
    // metadata rather than a data symbol and cannot carry visibility.
    module.add_raw_global(
        "!llvm.pseudo_probe_desc = !{!17}\n!17 = !{i64 7, i64 1, !\"probe\"}".into(),
    );
    for name in ["first", "second"] {
        module
            .define_function(name, VOID, vec![])
            .create_block("entry")
            .ret_void();
    }
    module.bind_generated_globals_to_image();
    let units = module.render_codegen_units(2);
    assert!(units[0].contains("!llvm.pseudo_probe_desc = !{!17}"));
    #[cfg(feature = "llvm-inprocess")]
    for unit in &units {
        let context = inkwell::context::Context::create();
        crate::inprocess::parse_ir_text(&context, unit, "metadata_binding")
            .unwrap()
            .verify()
            .unwrap();
    }
}

/// A split shared helper can have every caller in a different unit. Compile
/// the actual text parts: merely checking define_header(true) missed the text
/// renderer retaining discardable linkage while native headers used weak_odr.
#[cfg(all(feature = "llvm-inprocess", not(target_os = "windows")))]
#[test]
fn split_shared_helpers_keep_their_owner_without_local_users() {
    use crate::types::{DOUBLE, I32};
    use std::{
        fs,
        process::Command,
        time::{SystemTime, UNIX_EPOCH},
    };

    let _shadow = crate::codegen::helpers::NativeRootsPin::shadow();
    let triple = crate::codegen::default_target_triple();
    let scratch = std::env::temp_dir().join(format!(
        "perry-split-shared-helper-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&scratch).unwrap();
    // The shared emitter audit found these three owner-defined functions.
    // Their small test bodies isolate linkage from allocation/index semantics;
    // the birth names also exercise their preserve_most calling convention.
    for helper in [
        "perry_array_index_normalize_i32",
        "perry_birth_class",
        "perry_birth_empty_array",
    ] {
        let mut module = LlModule::new(&triple);
        let function = module.define_function(helper, I32, vec![(DOUBLE, "%key".into())]);
        function.linkage = "linkonce_odr".into();
        function.no_inline = true;
        function.create_block("entry").ret(I32, "7");
        let main = module
            .define_function("main", I32, vec![])
            .create_block("entry");
        let answer = main.call(I32, helper, &[(DOUBLE, "1.0")]);
        let status = main.sub(I32, &answer, "7");
        main.ret(I32, &status);

        let units = module.render_codegen_units(2);
        assert_eq!(units.len(), 2);
        let owner = units
            .iter()
            .find(|unit| {
                unit.lines().any(|line| {
                    line.starts_with("define ") && line.contains(&format!("@{helper}("))
                })
            })
            .unwrap();
        let header = owner
            .lines()
            .find(|line| line.starts_with("define "))
            .unwrap();
        assert!(header.starts_with("define weak_odr "), "{header}");
        assert!(
            !owner
                .lines()
                .any(|line| line.trim_start().starts_with("call ")
                    && line.contains(&format!("@{helper}(")))
        );
        assert!(units.iter().any(|unit| {
            unit.lines()
                .any(|line| line.starts_with("declare ") && line.contains(&format!("@{helper}(")))
        }));

        let mut objects = Vec::new();
        for (i, unit) in units.iter().enumerate() {
            let object = crate::linker::compile_ll_to_object(unit, Some(&triple)).unwrap();
            let path = scratch.join(format!("{helper}-{i}.o"));
            fs::write(&path, object).unwrap();
            objects.push(path);
        }
        // A second module can publish the same shared helper too. Extract its
        // real rendered definition so linkers must both retain and coalesce it.
        let start = owner.find("define ").unwrap();
        let end = start + owner[start..].find("\n}\n").unwrap() + 3;
        let duplicate = format!("target triple = \"{triple}\"\n{}", &owner[start..end]);
        let path = scratch.join(format!("{helper}-second-owner.o"));
        fs::write(
            &path,
            crate::linker::compile_ll_to_object(&duplicate, Some(&triple)).unwrap(),
        )
        .unwrap();
        objects.push(path);
        let executable = scratch.join(helper);
        let link = Command::new("cc")
            .args(&objects)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            link.status.success(),
            "{}",
            String::from_utf8_lossy(&link.stderr)
        );
        let run = Command::new(&executable).status().unwrap();
        assert!(run.success(), "{helper}: {run}");
    }
    fs::remove_dir_all(scratch).unwrap();
}

/// ld64's `section$start` / `section$end` symbols are spelled quoted
/// (`@"\01section$start$..."`). A unit that emits a global naming them must
/// declare them too; the reference scan once read only unquoted names, so
/// every unit but the first failed to parse ("use of undefined value").
#[test]
fn quoted_external_declarations_follow_their_users_into_every_unit() {
    let mut refs = std::collections::HashSet::new();
    super::collect_symbol_refs(
        "@b = constant { ptr, ptr } { ptr @\"\\01section$start$__TEXT$__s\", ptr @plain }, c\"x@\"",
        &mut refs,
    );
    assert!(
        refs.contains("@\"\\01section$start$__TEXT$__s\""),
        "{refs:?}"
    );
    assert!(refs.contains("@plain"), "{refs:?}");

    let mut module = LlModule::new("x86_64-apple-macosx13.0.0");
    module.add_raw_global("@\"\\01section$start$__TEXT$__s\" = external hidden global i8".into());
    module
        .add_raw_global("@bounds = internal constant ptr @\"\\01section$start$__TEXT$__s\"".into());
    for name in ["first", "second"] {
        module
            .define_function(name, PTR, vec![])
            .create_block("entry")
            .ret(PTR, "@bounds");
    }
    let units = module.render_codegen_units(2);
    assert_eq!(units.len(), 2);
    for unit in &units {
        assert!(unit.contains("@bounds = "), "{unit}");
        assert!(
            unit.contains("@\"\\01section$start$__TEXT$__s\" = external hidden global i8"),
            "{unit}"
        );
    }
}

/// A unit that names the retained source text without owning it is the same
/// text for every length of the source, compressed or not.
#[test]
fn a_referring_unit_does_not_state_the_source_length() {
    for triple in ["x86_64-unknown-linux-gnu", "x86_64-pc-windows-msvc"] {
        for compressed in [false, true] {
            let units = |source: &str| {
                let mut module = LlModule::new(triple);
                let (text, _) = if compressed {
                    module.add_compressed_retained_source_constant(source.as_bytes())
                } else {
                    module.add_retained_source_constant(source)
                };
                for name in ["first", "second"] {
                    module
                        .define_function(name, PTR, vec![])
                        .create_block("entry")
                        .ret(PTR, &format!("@{text}"));
                }
                (text, module.render_codegen_units(2))
            };
            let (text, short) = units("function f() {}");
            let (_, long) = units("function f() { return \"a, section \\\"b\"; }");
            let declaration = format!("@{text} = external hidden constant [0 x i8]\n");
            let referring: Vec<usize> = (0..2)
                .filter(|&u| short[u].contains(&declaration))
                .collect();
            assert_eq!(referring.len(), 1, "{triple}: one unit owns the text");
            let (referring, owner) = (referring[0], 1 - referring[0]);
            assert_eq!(short[referring], long[referring], "{triple}");
            assert_ne!(short[owner], long[owner], "{triple}");
            assert!(short[owner].contains("constant [15 x i8] c\"function f() {}\""));
        }
    }
}

/// The retained source text, its symbols and their positions are in one unit.
/// Another unit declares the symbols it names and nothing of the text, on
/// Mach-O too, where ordinary globals are replicated.
#[test]
fn only_the_owner_of_an_alias_needs_its_target() {
    for triple in ["x86_64-unknown-linux-gnu", "arm64-apple-macosx15.0.0"] {
        let units = |source: &str, second: usize| {
            let mut module = LlModule::new(triple);
            let (text, _) = module.add_retained_source_constant(source);
            for (name, at) in [("first", 0), ("second", second)] {
                let symbol = format!("{text}${name}");
                module.add_raw_global(crate::fn_info::source_symbol_definition(&symbol, &text, at));
                module
                    .define_function(name, PTR, vec![])
                    .create_block("entry")
                    .ret(PTR, &format!("@{symbol}"));
            }
            module.render_codegen_units(2)
        };
        let before = units("ab", 1);
        let after = units("aaab", 3);
        let owner = before
            .iter()
            .position(|unit| unit.contains("c\"ab\""))
            .expect("the text is defined");
        for unit in [&before, &after] {
            assert_eq!(unit[owner].matches(" = hidden alias [0 x i8], ").count(), 2);
            let other = &unit[1 - owner];
            assert!(
                other.contains(" = external hidden global [0 x i8]\n"),
                "{other}"
            );
            assert!(!other.contains("@.perry.retained_source ="), "{other}");
        }
        assert_eq!(before[1 - owner], after[1 - owner], "{triple}");
        assert_ne!(before[owner], after[owner], "{triple}");
    }
}
