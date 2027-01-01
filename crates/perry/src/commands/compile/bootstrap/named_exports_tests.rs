use super::*;
use perry_hir::types::Type;
use perry_hir::{
    Export, Expr, Import, ImportSpecifier, Module, ModuleKind, Stmt, TypeAugmentation, TypeExport,
};

fn fixture(source: &str, name: &str) -> CompilationContext {
    let mut ctx = CompilationContext::new(PathBuf::from("/repo"));
    let mut importer = Module::new("main");
    importer.imports.push(Import {
        source: source.to_string(),
        specifiers: vec![ImportSpecifier::Named {
            imported: name.into(),
            local: "local_alias".into(),
        }],
        is_native: false,
        module_kind: ModuleKind::NativeCompiled,
        resolved_path: Some("/repo/target.ts".into()),
        type_only: false,
        runtime_erased: false,
        is_dynamic: false,
        is_deferred: false,
        is_dynamic_target: false,
        is_deferred_require: false,
        is_adopted_require: false,
    });
    // Read the binding as a value so the TypeScript importer is held to it.
    importer.init.push(Stmt::Expr(Expr::ExternFuncRef {
        name: "local_alias".into(),
        param_types: vec![],
        return_type: Type::Any,
    }));
    ctx.native_modules
        .insert(PathBuf::from("/repo/main.ts"), importer);
    let mut target = Module::new("target");
    target.exports.push(Export::Named {
        local: "existing".into(),
        exported: "existing".into(),
    });
    ctx.native_modules
        .insert(PathBuf::from("/repo/target.ts"), target);
    ctx
}

#[test]
fn missing_named_export_fails_before_codegen() {
    for source in ["./target.ts", "mini"] {
        let mut ctx = fixture(source, "missing");
        let message = enforce_static_import_exports(&mut ctx)
            .expect_err("missing export must fail before creating a linker symbol")
            .to_string();
        for expected in [source, "missing", "local_alias", "main.ts", "target.ts"] {
            assert!(message.contains(expected), "{message}");
        }
    }
}

#[test]
fn known_named_and_namespace_exports_are_accepted() {
    let mut ctx = fixture("./target.ts", "existing");
    enforce_static_import_exports(&mut ctx).unwrap();
    ctx.native_modules
        .get_mut(Path::new("/repo/target.ts"))
        .unwrap()
        .exports = vec![Export::NamespaceReExport {
        source: "node:fs".into(),
        name: "existing".into(),
    }];
    enforce_static_import_exports(&mut ctx).unwrap();
}

#[test]
fn erased_dynamic_and_require_edges_are_not_static_named_imports() {
    for flag in 0..5 {
        let mut ctx = fixture("./target.ts", "missing");
        let import = &mut ctx
            .native_modules
            .get_mut(Path::new("/repo/main.ts"))
            .unwrap()
            .imports[0];
        match flag {
            0 => import.type_only = true,
            1 => import.runtime_erased = true,
            2 => import.is_dynamic = true,
            3 => import.is_native = true,
            _ => import.is_adopted_require = true,
        }
        enforce_static_import_exports(&mut ctx).unwrap();
    }
}

fn add_module(ctx: &mut CompilationContext, name: &str, exports: Vec<Export>) {
    let path = PathBuf::from(format!("/repo/{name}.ts"));
    let mut module = Module::new(name);
    module.exports = exports;
    ctx.native_modules.insert(path.clone(), module);
    ctx.resolve_cache.insert(
        (format!("./{name}.ts"), PathBuf::from("/repo")),
        Some((path, ModuleKind::NativeCompiled)),
    );
}

#[test]
fn renamed_and_star_reexports_resolve_before_validation() {
    let mut ctx = fixture("./target.ts", "alias");
    add_module(
        &mut ctx,
        "target",
        vec![Export::ReExport {
            source: "./barrel.ts".into(),
            imported: "leaf".into(),
            exported: "alias".into(),
        }],
    );
    add_module(
        &mut ctx,
        "barrel",
        vec![Export::ExportAll {
            source: "./leaf.ts".into(),
        }],
    );
    add_module(
        &mut ctx,
        "leaf",
        vec![Export::Named {
            local: "value".into(),
            exported: "leaf".into(),
        }],
    );
    enforce_static_import_exports(&mut ctx).unwrap();
    ctx.native_modules
        .get_mut(Path::new("/repo/leaf.ts"))
        .unwrap()
        .exports
        .clear();
    assert!(
        enforce_static_import_exports(&mut ctx)
            .unwrap_err()
            .to_string()
            .contains("alias")
    );
}

#[test]
fn reexport_cycles_terminate_and_still_find_valid_exports() {
    let mut ctx = fixture("./target.ts", "missing");
    add_module(
        &mut ctx,
        "target",
        vec![Export::ExportAll {
            source: "./loop.ts".into(),
        }],
    );
    add_module(
        &mut ctx,
        "loop",
        vec![Export::ExportAll {
            source: "./target.ts".into(),
        }],
    );
    assert!(enforce_static_import_exports(&mut ctx).is_err());
    ctx.native_modules
        .get_mut(Path::new("/repo/loop.ts"))
        .unwrap()
        .exports
        .push(Export::Named {
            local: "value".into(),
            exported: "missing".into(),
        });
    enforce_static_import_exports(&mut ctx).unwrap();
}

#[test]
fn builtin_reexports_are_not_mistaken_for_missing_exports() {
    let mut ctx = fixture("./target.ts", "readFileSync");
    add_module(
        &mut ctx,
        "target",
        vec![Export::ExportAll {
            source: "node:fs".into(),
        }],
    );
    ctx.resolve_cache
        .insert(("node:fs".into(), PathBuf::from("/repo")), None);
    enforce_static_import_exports(&mut ctx).unwrap();
}

#[test]
fn cjs_default_object_does_not_imply_named_exports() {
    let mut ctx = fixture("mini", "get");
    add_module(
        &mut ctx,
        "target",
        vec![Export::Named {
            local: "exports".into(),
            exported: "default".into(),
        }],
    );
    let error = enforce_static_import_exports(&mut ctx)
        .unwrap_err()
        .to_string();
    assert!(error.contains("default import"));
    assert!(error.contains("get"));
}

/// #11454: mongodb's `src/bson.ts` does `import { BSON, type DeserializeOptions,
/// .. } from 'bson'`-style imports of names that only exist as types in the
/// target (bson re-exports them with `export type { .. }`, which leaves no
/// runtime export). TypeScript elides such a specifier because it is never
/// read as a value, so a TypeScript importer must not be rejected for it.
#[test]
fn typescript_importer_is_held_only_to_names_used_as_values() {
    let mut ctx = fixture("bson", "DeserializeOptions");
    ctx.native_modules
        .get_mut(Path::new("/repo/main.ts"))
        .unwrap()
        .init
        .clear();
    enforce_static_import_exports(&mut ctx).unwrap();

    // Reading it as a value (here: `new local_alias()`) re-arms the check.
    ctx.native_modules
        .get_mut(Path::new("/repo/main.ts"))
        .unwrap()
        .init
        .push(Stmt::Expr(Expr::New {
            byte_end: 0,
            class_name: "local_alias".into(),
            args: vec![],
            type_args: vec![],
            byte_offset: 0,
            cap_args_appended: 0,
        }));
    assert!(
        enforce_static_import_exports(&mut ctx)
            .unwrap_err()
            .to_string()
            .contains("DeserializeOptions")
    );
}

/// A JavaScript importer has no type-only elision: Node rejects every named
/// specifier that the target does not export, used or not.
#[test]
fn javascript_importer_is_held_to_every_named_specifier() {
    let mut ctx = fixture("./target.ts", "missing");
    let mut importer = ctx
        .native_modules
        .remove(Path::new("/repo/main.ts"))
        .unwrap();
    importer.init.clear();
    ctx.native_modules
        .insert(PathBuf::from("/repo/main.js"), importer);
    assert!(
        enforce_static_import_exports(&mut ctx)
            .unwrap_err()
            .to_string()
            .contains("main.js")
    );
}

#[test]
fn native_manifest_exports_reach_the_ffi_router() {
    for name in ["doThing", "js_foo_do_thing"] {
        let mut ctx = fixture("foo", name);
        ctx.native_libraries
            .push(super::super::types::NativeLibraryManifest {
                handed_only: false,
                module: "foo".into(),
                abi_version: None,
                functions: vec![super::super::types::NativeFunctionDecl {
                    name: "js_foo_do_thing".into(),
                    params: vec![],
                    returns: perry_api_manifest::NativeAbiType::I64,
                }],
                target_config: None,
            });
        enforce_static_import_exports(&mut ctx).unwrap();
        let import = &mut ctx
            .native_modules
            .get_mut(Path::new("/repo/main.ts"))
            .unwrap()
            .imports[0];
        import.specifiers = vec![ImportSpecifier::Named {
            imported: "missing".into(),
            local: "local_alias".into(),
        }];
        assert!(enforce_static_import_exports(&mut ctx).is_err());
        let import = &mut ctx
            .native_modules
            .get_mut(Path::new("/repo/main.ts"))
            .unwrap()
            .imports[0];
        import.source = "other".into();
        import.specifiers = vec![ImportSpecifier::Named {
            imported: name.into(),
            local: "local_alias".into(),
        }];
        assert!(enforce_static_import_exports(&mut ctx).is_err());
    }
}

/// Module linking on the first walk's graph (`named_exports::enforce_link`).
fn link(ctx: &mut CompilationContext) -> anyhow::Result<()> {
    named_exports::enforce_link(ctx)
}

fn unused_fixture(name: &str) -> CompilationContext {
    let mut ctx = fixture("./target.ts", name);
    ctx.native_modules
        .get_mut(Path::new("/repo/main.ts"))
        .unwrap()
        .init
        .clear();
    ctx
}

/// UNUSEDIMP1: a TypeScript specifier never read as a value is still held to
/// tsc's rule (TS2305): it must name an export, in value or type space. A
/// misspelled unused import used to compile silently.
#[test]
fn typescript_unused_specifier_must_name_an_export() {
    let mut ctx = unused_fixture("nosuch");
    let error = link(&mut ctx).unwrap_err().to_string();
    assert!(
        error.contains("does not provide an export named 'nosuch'"),
        "{error}"
    );
    // A value export, or one TypeScript erases, satisfies it.
    for name in ["existing", "Erased"] {
        let mut ctx = unused_fixture(name);
        ctx.native_modules
            .get_mut(Path::new("/repo/target.ts"))
            .unwrap()
            .type_exports
            .push(TypeExport::Name {
                exported: "Erased".into(),
            });
        link(&mut ctx).unwrap();
    }
}

/// `import type` / `import { type X }` edges carry no run-time binding but
/// still name an export for tsc.
#[test]
fn type_only_imports_resolve_in_type_space() {
    for flag in 0..2 {
        let mut ctx = fixture("./target.ts", "missing");
        let import = &mut ctx
            .native_modules
            .get_mut(Path::new("/repo/main.ts"))
            .unwrap()
            .imports[0];
        match flag {
            0 => import.type_only = true,
            _ => import.runtime_erased = true,
        }
        assert!(link(&mut ctx).is_err());
        add_module(&mut ctx, "types", vec![]);
        ctx.native_modules
            .get_mut(Path::new("/repo/types.ts"))
            .unwrap()
            .type_exports
            .push(TypeExport::Name {
                exported: "Leaf".into(),
            });
        ctx.native_modules
            .get_mut(Path::new("/repo/target.ts"))
            .unwrap()
            .type_exports
            .push(TypeExport::From {
                source: "./types.ts".into(),
                imported: "Leaf".into(),
                exported: "missing".into(),
            });
        link(&mut ctx).unwrap();
    }
}

/// Type space perry cannot read is not a missing export: a JavaScript target
/// (typed by a `.d.ts` sidecar), a declaration file, `export =`.
#[test]
fn unreadable_type_space_is_not_a_missing_export() {
    for target in ["/repo/target.js", "/repo/target.d.ts"] {
        let mut ctx = unused_fixture("nosuch");
        let module = ctx
            .native_modules
            .remove(Path::new("/repo/target.ts"))
            .unwrap();
        ctx.native_modules.insert(PathBuf::from(target), module);
        ctx.native_modules
            .get_mut(Path::new("/repo/main.ts"))
            .unwrap()
            .imports[0]
            .resolved_path = Some(target.into());
        link(&mut ctx).unwrap();
    }
    let mut ctx = unused_fixture("nosuch");
    ctx.native_modules
        .get_mut(Path::new("/repo/target.ts"))
        .unwrap()
        .type_exports
        .push(TypeExport::Assignment);
    link(&mut ctx).unwrap();
}

/// A module augmentation (`declare module "./target" { interface Augmented
/// {} }` in another module of the program) adds its names to the target's
/// exports for tsc: importing one is valid, other names still fail.
#[test]
fn module_augmentation_names_are_type_exports_of_their_target() {
    for (augmented, ok) in [("Augmented", true), ("Other", false)] {
        let mut ctx = unused_fixture("Augmented");
        let mut module = Module::new("augment");
        module.type_augmentations.push(TypeAugmentation {
            source: "./target".into(),
            names: vec![augmented.into()],
        });
        ctx.native_modules
            .insert(PathBuf::from("/repo/augment.ts"), module);
        ctx.resolve_cache.insert(
            ("./target".into(), PathBuf::from("/repo")),
            Some((PathBuf::from("/repo/target.ts"), ModuleKind::NativeCompiled)),
        );
        assert_eq!(link(&mut ctx).is_ok(), ok, "{augmented}");
    }
}

fn star_fixture(name: &str, used: bool) -> CompilationContext {
    let mut ctx = fixture("./target.ts", name);
    if !used {
        ctx.native_modules
            .get_mut(Path::new("/repo/main.ts"))
            .unwrap()
            .init
            .clear();
    }
    add_module(
        &mut ctx,
        "target",
        vec![
            Export::ExportAll {
                source: "./s1.ts".into(),
            },
            Export::ExportAll {
                source: "./s2.ts".into(),
            },
        ],
    );
    for (module, only) in [("s1", "p"), ("s2", "q")] {
        add_module(
            &mut ctx,
            module,
            vec![
                Export::Named {
                    local: "amb".into(),
                    exported: "amb".into(),
                },
                Export::Named {
                    local: only.into(),
                    exported: only.into(),
                },
            ],
        );
    }
    ctx
}

/// ResolveExport: two `export *` entries naming different bindings make the
/// name ambiguous, a SyntaxError for an importer of it (used or not), and
/// nothing for importers of the other names.
#[test]
fn conflicting_star_exports_fail_only_when_imported() {
    for used in [true, false] {
        let error = link(&mut star_fixture("amb", used))
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("conflicting star exports for name 'amb'"),
            "{error}"
        );
        for name in ["p", "q"] {
            link(&mut star_fixture(name, used)).unwrap();
        }
    }
    // A used ambiguous name also fails the final graph's check.
    let error = enforce_static_import_exports(&mut star_fixture("amb", true))
        .unwrap_err()
        .to_string();
    assert!(error.contains("conflicting star exports"), "{error}");
}

/// The final (demand-pruned) graph keeps checking only what code reads; the
/// unused names were linked on the first walk.
#[test]
fn final_graph_check_still_skips_names_typescript_elides() {
    enforce_static_import_exports(&mut unused_fixture("nosuch")).unwrap();
}

/// A JavaScript importer links every specifier against the value exports, and
/// a CommonJS target (no static export list) is not held to a name.
#[test]
fn javascript_importer_links_every_specifier_except_against_commonjs() {
    let mut ctx = unused_fixture("nosuch");
    let importer = ctx
        .native_modules
        .remove(Path::new("/repo/main.ts"))
        .unwrap();
    ctx.native_modules
        .insert(PathBuf::from("/repo/main.js"), importer);
    assert!(link(&mut ctx).unwrap_err().to_string().contains("main.js"));
    ctx.native_modules
        .get_mut(Path::new("/repo/target.ts"))
        .unwrap()
        .imports
        .push(Import {
            source: "perry:cjs".into(),
            specifiers: vec![ImportSpecifier::Named {
                imported: "cache".into(),
                local: "__perry_cjs_cache".into(),
            }],
            is_native: false,
            module_kind: ModuleKind::NativeCompiled,
            resolved_path: None,
            type_only: false,
            runtime_erased: false,
            is_dynamic: false,
            is_deferred: false,
            is_dynamic_target: false,
            is_deferred_require: false,
            is_adopted_require: false,
        });
    link(&mut ctx).unwrap();
}

/// Two stars reaching the same declaration export one binding (a diamond),
/// and an explicit export shadows the stars.
#[test]
fn agreeing_or_shadowed_star_exports_are_not_ambiguous() {
    let mut ctx = star_fixture("amb", true);
    add_module(
        &mut ctx,
        "leaf",
        vec![Export::Named {
            local: "amb".into(),
            exported: "amb".into(),
        }],
    );
    for module in ["s1", "s2"] {
        ctx.native_modules
            .get_mut(Path::new(&format!("/repo/{module}.ts")))
            .unwrap()
            .exports = vec![Export::ExportAll {
            source: "./leaf.ts".into(),
        }];
    }
    link(&mut ctx).unwrap();

    let mut ctx = star_fixture("amb", true);
    ctx.native_modules
        .get_mut(Path::new("/repo/target.ts"))
        .unwrap()
        .exports
        .push(Export::Named {
            local: "own".into(),
            exported: "amb".into(),
        });
    link(&mut ctx).unwrap();
}

/// `export *` never supplies `default`.
#[test]
fn a_star_does_not_export_default() {
    let mut ctx = star_fixture("default", true);
    ctx.native_modules
        .get_mut(Path::new("/repo/s1.ts"))
        .unwrap()
        .exports
        .push(Export::Named {
            local: "own".into(),
            exported: "default".into(),
        });
    let error = link(&mut ctx).unwrap_err().to_string();
    assert!(error.contains("named 'default'"), "{error}");
}

/// Modules on a cycle of `export *` export the same names, whichever of them
/// is asked first: an answer the cycle cut short is not taken for another.
#[test]
fn modules_on_a_star_cycle_export_the_same_names() {
    let star = |name: &str| Export::ExportAll {
        source: format!("./{name}.ts"),
    };
    let import = |ctx: &mut CompilationContext, name: &str, targets: &[&str]| {
        let mut importer = Module::new("main");
        for target in targets {
            let mut import = ctx.native_modules[Path::new("/repo/main.ts")].imports[0].clone();
            import.source = format!("./{target}.ts");
            import.resolved_path = Some(format!("/repo/{target}.ts"));
            import.specifiers = vec![ImportSpecifier::Named {
                imported: name.into(),
                local: format!("{name}_{target}"),
            }];
            importer.imports.push(import);
        }
        ctx.native_modules
            .insert(PathBuf::from("/repo/main.ts"), importer);
    };
    let mut ctx = unused_fixture("x");
    for (module, next) in [("a", "b"), ("b", "c"), ("c", "a")] {
        let own = Export::Named {
            local: module.into(),
            exported: format!("from_{module}"),
        };
        let same = Export::Named {
            local: module.into(),
            exported: "conflict".into(),
        };
        let exports = match module {
            "a" => vec![star(next), own],
            _ => vec![star(next), star(&format!("leaf_{module}")), own],
        };
        add_module(&mut ctx, module, exports);
        add_module(&mut ctx, &format!("leaf_{module}"), vec![same]);
    }
    for name in ["from_a", "from_b", "from_c"] {
        import(&mut ctx, name, &["a", "b", "c"]);
        link(&mut ctx).unwrap();
    }
    for target in ["a", "b", "c"] {
        import(&mut ctx, "conflict", &[target]);
        let error = link(&mut ctx).unwrap_err().to_string();
        assert!(error.contains("conflicting star exports"), "{error}");
        import(&mut ctx, "nosuch", &[target]);
        let error = link(&mut ctx).unwrap_err().to_string();
        assert!(error.contains("does not provide an export"), "{error}");
    }
}

/// `export *` of a wrapped CommonJS module does not carry the wrap's record
/// binding: an importer finds no such name, and beside an ES module that
/// exports the same name nothing is ambiguous.
#[test]
fn a_star_does_not_carry_the_record_of_a_wrapped_module() {
    let record = perry_hir::CJS_RECORD_EXPORT;
    let run = |stars: &[&str]| {
        let mut ctx = fixture("./target.ts", record);
        for name in ["cjs", "esm"] {
            let own = Export::Named {
                local: record.into(),
                exported: record.into(),
            };
            add_module(&mut ctx, name, vec![own]);
        }
        let wrap = "import { cache as __perry_cjs_cache } from 'perry:cjs';";
        let ast = perry_parser::parse_typescript(wrap, "cjs.ts").unwrap();
        let wrapped = perry_hir::lower_module(&ast, "cjs", "cjs.ts").unwrap();
        let cjs = ctx.native_modules.get_mut(Path::new("/repo/cjs.ts"));
        cjs.unwrap().imports = wrapped.imports;
        let star = |name: &&str| Export::ExportAll {
            source: format!("./{name}.ts"),
        };
        add_module(&mut ctx, "target", stars.iter().map(star).collect());
        link(&mut ctx).map_err(|error| error.to_string())
    };
    run(&["esm"]).unwrap();
    run(&["cjs", "esm"]).unwrap();
    let error = run(&["cjs"]).unwrap_err();
    assert!(error.contains(record), "{error}");
}
