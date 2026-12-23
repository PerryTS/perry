use super::*;

#[test]
fn native_type_flags_do_not_use_tsc_enum_values() {
    for (flags, text, expected) in [
        (4, "undefined", Type::Void),
        (8, "null", Type::Null),
        (16, "void", Type::Void),
        (32, "string", Type::String),
        (64, "number", Type::Number),
        (128, "bigint", Type::BigInt),
        (256, "boolean", Type::Boolean),
        (512, "symbol", Type::Symbol),
        (1024, "\"hello\"", Type::String),
        (2048, "123", Type::Number),
        (4096, "123n", Type::BigInt),
        (8192, "true", Type::Boolean),
        (262144, "never", Type::Never),
    ] {
        assert_eq!(ts_flags_to_perry_type(flags, text), expected, "{text}");
    }
}

#[test]
fn swc_positions_become_utf16_offsets_without_the_bom() {
    let source = "/*😀é*/ a b";
    let at = |name: &str| (source.find(name).unwrap() as u32 + 1, name.to_owned());
    let positions = [
        at("b"),
        at("a"),
        (0, String::new()),
        (4, String::new()),
        (99, String::new()),
    ];
    let expected = vec![Some(10), Some(8), None, None, None];
    assert_eq!(utf16_offsets(source, &positions), expected);
    assert_eq!(
        utf16_offsets(&format!("\u{feff}{source}"), &positions),
        expected
    );
}

#[test]
fn nearest_typescript_package_decides_the_compiler() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let modules = root.join("node_modules");
    let app = root.join("packages/app");
    let exe = modules.join(format!(
        "@typescript/{}/lib/tsc{}",
        platform_package(),
        std::env::consts::EXE_SUFFIX
    ));
    std::fs::create_dir_all(modules.join("typescript")).unwrap();
    std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
    std::fs::create_dir_all(&app).unwrap();
    std::fs::write(&exe, "").unwrap();
    assert_eq!(find_typescript_binary(&app).unwrap(), exe);

    std::fs::remove_file(&exe).unwrap();
    let error = find_typescript_binary(&app).unwrap_err().to_string();
    assert!(error.contains("typescript@7.1.2"), "{error}");
}

fn project_with_real_typescript() -> tempfile::TempDir {
    let package =
        std::env::var_os("TYPESCRIPT_TEST_PACKAGE").expect("TYPESCRIPT_TEST_PACKAGE required");
    let dir = tempfile::tempdir().unwrap();
    let modules = dir.path().join("node_modules");
    std::fs::create_dir_all(&modules).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&package, modules.join("typescript")).unwrap();
    #[cfg(windows)]
    std::os::windows::fs::symlink_dir(&package, modules.join("typescript")).unwrap();
    dir
}

// The RPC protocol is unversioned, so these opt-in tests need the exact release.
#[test]
#[ignore = "set TYPESCRIPT_TEST_PACKAGE to an installed node_modules/typescript 7.1.2"]
fn real_typescript_snapshot_handles_types_and_utf16_positions() {
    let dir = project_with_real_typescript();
    let config = dir.path().join("tsconfig.json");
    std::fs::write(
        &config,
        r#"{"compilerOptions":{"strict":true,"noEmit":true,"target":"ES2022"}}"#,
    )
    .unwrap();
    let source = "// 😀é\nexport const value = 42; export const text = 'hello'; const u = 1n;\n";
    // The project holds canonical paths; the temp directory can be a symlink.
    let file = dir.path().canonicalize().unwrap().join("main.ts");
    std::fs::write(&file, source).unwrap();
    let mut client = TsGoClient::spawn(dir.path()).unwrap();
    client.load_project(&config).unwrap();
    assert!(client.diagnostics().unwrap().is_empty());
    let mut params = client.project_params().unwrap();
    params["file"] = file.to_str().unwrap().into();
    let ast = client
        .send_request_binary("getSourceFile", &params)
        .unwrap();
    assert!(ast.len() > 64, "binary source-file AST should be present");
    let values = client
        .get_types_at_positions(
            file.to_str().unwrap(),
            &[
                source[..source.find("value").unwrap()]
                    .encode_utf16()
                    .count() as u32,
                source[..source.find("text").unwrap()]
                    .encode_utf16()
                    .count() as u32,
            ],
        )
        .unwrap();
    let value = values[0].as_ref().unwrap();
    assert_eq!(value.type_string, "42");
    assert_eq!(
        ts_flags_to_perry_type(value.flags, &value.type_string),
        Type::Number
    );
    let text = values[1].as_ref().unwrap();
    assert_eq!(
        ts_flags_to_perry_type(text.flags, &text.type_string),
        Type::String
    );
    let mut cache = perry_diagnostics::SourceCache::new();
    let parsed = perry_parser::parse_typescript_with_cache(source, "main.ts", &mut cache).unwrap();
    let positions = collect_untyped_positions(&parsed.module);
    let resolved =
        resolve_types_for_file(&mut client, file.to_str().unwrap(), source, &positions).unwrap();
    assert_eq!(resolved.get(&positions[0].0), Some(&Type::Number));
    assert_eq!(resolved.get(&positions[1].0), Some(&Type::String));
    assert_eq!(resolved.get(&positions[2].0), Some(&Type::BigInt));
    let error = client
        .send_request("notARealMethod", &serde_json::Value::Null)
        .unwrap_err();
    assert!(matches!(
        error.downcast_ref::<ApiError>(),
        Some(ApiError::Remote { .. })
    ));
}

#[test]
#[ignore = "set TYPESCRIPT_TEST_PACKAGE to an installed node_modules/typescript 7.1.2"]
fn real_typescript_reports_removed_compiler_options() {
    let dir = project_with_real_typescript();
    let config = dir.path().join("tsconfig.json");
    std::fs::write(
        &config,
        r#"{"compilerOptions":{"baseUrl":".","target":"es5","noEmit":true}}"#,
    )
    .unwrap();
    std::fs::write(dir.path().join("main.ts"), "export const a = 1;\n").unwrap();
    let mut client = TsGoClient::spawn(dir.path()).unwrap();
    client.load_project(&config).unwrap();
    let diagnostics = client.diagnostics().unwrap();
    let errors: Vec<_> = diagnostics.iter().map(|d| (d.code, d.category)).collect();
    assert_eq!(errors, [(5102, 1), (5108, 1)]);
}
