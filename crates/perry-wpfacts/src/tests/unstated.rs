//! R-UNSTATED (UNMODEL3): what a description of a builtin does not state is
//! unknown. A key a description calls absent reads `undefined` alone only
//! when the realm declaration, which the runtime's self-check compares with
//! the live object (perry-runtime declaration_keys_tests.rs), says so; a
//! parameter past the arguments a builtin model passes to a callback holds
//! what the runtime may pass. Each test failed before: the model judged a
//! body that runs never-run (`PERRY_VERIFY_FACTS=1` stops, exit 86).
use super::*;

/// The dump line of the read/call site of `.key` (first one).
fn site(src: &str, key: &str) -> String {
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let cfg = FactsConfig {
        max_work: Some(50_000_000),
        ..FactsConfig::default()
    };
    let pf = crate::compute(&[("t.ts".to_string(), &hir)], &cfg);
    let pat = format!(" .{key} ");
    pf.dump_text()
        .lines()
        .find(|l| l.starts_with("S ") && l.contains(&pat))
        .unwrap_or_else(|| panic!("no site .{key}\n{}", pf.dump_text()))
        .to_string()
}

/// Mechanism A: `node:trace_events` exports `createTracing` and
/// `getEnabledCategories` on its namespace; the declaration listed only
/// `default`, so the call "threw" and every later site was dead.
#[test]
fn a_trace_events_export_read_then_called_returns() {
    let src = r#"
        import * as te from "node:trace_events";
        const cats = te.getEnabledCategories();
        const t = te.createTracing({ categories: ["v8"] });
        console.log(cats, t.enabled);
    "#;
    let l = site(src, "enabled");
    assert!(!l.contains("verdict=dead"), "{l}");
}

/// Mechanism A2: a declared VALUE was wrong: `node:test/reporters` declared
/// `dot = undefined`, the runtime's namespace holds a function.
#[test]
fn a_test_reporters_export_is_the_function_the_runtime_holds() {
    let src = r#"
        import { dot } from "node:test/reporters";
        const d: any = dot;
        if (typeof d === "function") console.log(d.name);
    "#;
    let l = site(src, "name");
    assert!(!l.contains("verdict=dead"), "{l}");
}

/// `process.hrtime` holds `bigint` (perry-runtime `nm_attach_process`); its
/// declaration listed only `length` and `name`, so a test of the member took
/// the other branch.
#[test]
fn a_function_member_the_runtime_attaches_is_not_claimed_absent() {
    let src = r#"
        const plain: any = { yes: 1 };
        const h: any = process.hrtime;
        const read: any = h.bigint;
        if (read) console.log(plain.yes);
    "#;
    let l = site(src, "yes");
    assert!(!l.contains("verdict=dead"), "{l}");
}

/// The same for `process.memoryUsage.rss` and `native` of `fs.realpath` and
/// `fs.realpathSync` (`nm_attach_process`, `nm_attach_fs`).
#[test]
fn members_of_memory_usage_and_realpath_are_not_claimed_absent() {
    for read in [
        "const f: any = process.memoryUsage; const read: any = f.rss;",
        "import * as fs from 'node:fs'; const f: any = fs.realpath; const read: any = f.native;",
        "import * as fs from 'node:fs'; const f: any = fs.realpathSync; const read: any = f.native;",
    ] {
        let src =
            format!("{read} const plain: any = {{ yes: 1 }}; if (read) console.log(plain.yes);");
        let l = site(&src, "yes");
        assert!(!l.contains("verdict=dead"), "{read}: {l}");
    }
}

/// Mechanism C: the reviver's third argument (the parse context, Node
/// >= 21's JSON.parse source text access, json/reviver.rs
/// > `create_reviver_context`) is a fresh object, not `undefined`: a read of
/// > it is no dead site.
#[test]
fn a_json_reviver_third_parameter_is_the_parse_context() {
    let src = r#"
        const v = JSON.parse("[1]", function (k: string, v: unknown, ctx?: any) {
            if (ctx !== undefined) console.log(ctx.source);
            return v;
        });
        console.log(v);
    "#;
    let l = site(src, "source");
    assert!(!l.contains("verdict=dead"), "{l}");
}

/// A checked absence keeps its precision: `Object` has no `@@species` and
/// no `newInstance` (the realm declaration of `Object`, self-checked, says
/// so), so the guarded body stays dead and no ⊤ enters (the knob's .text
/// growth on oxipng and AWFY came from these two reads).
#[test]
fn a_realm_confirmed_absence_still_reads_undefined() {
    let src = r#"
        const O: any = Object;
        if (O.newInstance !== undefined) console.log("never");
    "#;
    let l = site(src, "newInstance");
    assert!(
        l.contains("top=0") && l.contains("verdict=own-data-or-absent"),
        "{l}"
    );
}

/// The require() value of a node submodule has no `@@toStringTag` (Node's
/// CommonJS object), its `import * as` namespace has "Module", and
/// `process.permission` exists only under `--permission`: the branch each
/// path takes at run time is no dead site.
#[test]
fn a_submodule_tag_and_process_permission_are_not_claimed_absent() {
    let src = r#"
        import { createRequire } from "node:module";
        import * as tp from "node:timers/promises";
        const require = createRequire(import.meta.url);
        const r: any = require("node:timers/promises");
        if (r[Symbol.toStringTag] === undefined) console.log(r.setTimeout);
        if ((tp as any)[Symbol.toStringTag] === "Module") console.log((tp as any).setImmediate);
        const p: any = process;
        if (p.permission !== undefined) console.log(p.permission.has);
    "#;
    for key in ["setTimeout", "setImmediate", "has"] {
        let l = site(src, key);
        assert!(!l.contains("verdict=dead"), "{l}");
    }
}

/// Mechanism D: `node:os.constants`, `node:fs.constants`,
/// `node:crypto.constants` and `node:v8.startupSnapshot` declare only
/// `__module__`; their members come from a runtime table. A member read, by
/// name or under a computed key, is not `undefined`, so the branch it takes
/// runs, and a value stored on `os.constants.errno` is read back.
#[test]
fn a_constant_table_member_is_not_claimed_absent() {
    for (module, member) in [
        ("os", "constants.errno"),
        ("fs", "constants.O_EXCL"),
        ("crypto", "constants.SSL_OP_ALL"),
        ("v8", "startupSnapshot.isBuildingSnapshot"),
        ("os", "constants[process.argv[2]]"),
        ("fs", "constants[process.argv[2]]"),
    ] {
        let src = format!(
            r#"
            import * as m from "node:{module}";
            const plain: any = {{ yes: 1, no: 2 }};
            const c: any = m.{member};
            if (typeof c !== "string" && c) console.log(plain.yes);
            "#
        );
        let l = site(&src, "yes");
        assert!(!l.contains("verdict=dead"), "{module}.{member}: {l}");
    }
    let src = r#"
        import * as os from "node:os";
        class C { ["a" + "bc"]() { const r: any = { inner: 1 }; return r.inner; } }
        const table: any = os.constants.errno;
        table.extra = new C();
        console.log(table.extra.abc());
    "#;
    let l = site(src, "inner");
    assert!(!l.contains("verdict=dead"), "{l}");
}

/// An object declared to extend an interface prototype owns nothing: a key
/// that its declared chain lacks reads `undefined`, by name, under a
/// computed key and as the `toJSON` JSON.stringify looks up (ECMA-262
/// 25.5.2.2 step 2.a), so the branch a value would take is dead.
#[test]
fn an_absent_member_of_a_platform_object_is_absent() {
    for holder in ["webcrypto", "webcrypto.subtle"] {
        for read in ["o.toJSON", "o.nope", "({ in: { o } }).in.o.toJSON"] {
            let l = site(
                &format!(
                    r#"
                    import {{ webcrypto }} from "node:crypto";
                    const plain: any = {{ yes: 1 }};
                    const o: any = {holder};
                    const v: any = {read};
                    if (v) console.log(plain.yes);
                    console.log(JSON.stringify({{ o }}));
                    "#
                ),
                "yes",
            );
            assert!(l.contains("verdict=dead"), "{holder} {read}: {l}");
        }
    }
}

/// The same reads after the program gave the chain the key: on the object,
/// on `Crypto.prototype` (by name, under an unknown key, by a definition) or
/// by another [[Prototype]]. The value is read, before and after the store.
#[test]
fn a_member_written_on_a_platform_objects_chain_is_read() {
    for write in [
        "o.extra = f;",
        "P.extra = f;",
        "P[process.argv[2]] = f;",
        "o[process.argv[2]] = f;",
        "Object.defineProperty(P, \"extra\", { value: f });",
        "Object.defineProperty(P, \"extra\", { get() { return f; } });",
        "Object.assign(P, { extra: f });",
        "Object.setPrototypeOf(o, { extra: f });",
        "Object.setPrototypeOf(P, { extra: f });",
    ] {
        for read in ["o.extra", "o[process.argv[3]]"] {
            let l = site(
                &format!(
                    r#"
                    import {{ webcrypto }} from "node:crypto";
                    const plain: any = {{ yes: 1 }};
                    const o: any = webcrypto;
                    const P: any = Object.getPrototypeOf(o);
                    const f: any = () => 1;
                    function look() {{ const v: any = {read}; if (v === f) console.log(plain.yes); }}
                    look();
                    {write}
                    look();
                    "#
                ),
                "yes",
            );
            assert!(!l.contains("verdict=dead"), "{write} {read}: {l}");
        }
    }
}

/// A native package's module object is declared by name alone: no own key,
/// no [[Prototype]]. Its exports are added by name at run time, so a read of
/// one is unknown, never `undefined`: `new Database(..)` made no value and
/// `if (!db)` stayed true, so every call opened a database again.
#[test]
fn a_native_constructor_the_realm_does_not_describe_makes_a_value() {
    for (import, birth) in [
        (
            "import Database from \"better-sqlite3\";",
            "new Database(\":memory:\")",
        ),
        (
            "import { Database } from \"better-sqlite3\";",
            "new Database(\":memory:\")",
        ),
        (
            "import * as B from \"better-sqlite3\";",
            "new (B as any).default(\":memory:\")",
        ),
        (
            "import { WebSocketServer } from \"ws\";",
            "new WebSocketServer({ noServer: true })",
        ),
        (
            "import { DatabaseSync } from \"node:sqlite\";",
            "new DatabaseSync(\":memory:\")",
        ),
        ("import sharp from \"sharp\";", "(sharp as any)(\"a.png\")"),
        (
            "import * as S from \"sharp\";",
            "(S as any)[process.argv[2]](\"a.png\")",
        ),
    ] {
        let l = site(
            &format!(
                "{import}\n\
                 let made: any;\n\
                 function get() {{ if (!made) made = {birth}; return made; }}\n\
                 get();\n\
                 if (get()) console.log(get().probe);\n"
            ),
            "probe",
        );
        assert!(!l.contains("verdict=dead"), "{birth}: {l}");
    }
}

/// Every module object the realm declares by name alone reads each export as
/// unknown, whichever module it is; one that states its properties keeps
/// their absence.
#[test]
fn an_undescribed_module_export_is_never_absent() {
    let mut seen = 0;
    for e in crate::native_effects::realm() {
        use perry_hir::realm_manifest::RealmKind;
        if e.kind != RealmKind::Namespace || !e.own.is_empty() || e.proto.is_some() {
            continue;
        }
        seen += 1;
        assert!(
            matches!(
                crate::builtins::members::realm_chain_find(e, "default"),
                crate::builtins::members::RealmFind::Unstated
            ),
            "{}",
            e.name
        );
    }
    assert!(seen > 0);
    // No value at all: the branch is dead, or the read throws on undefined.
    let l = site(
        "import * as p from \"node:path\";\n\
         if ((p as any).noSuchExport !== undefined) console.log((p as any).noSuchExport.probe);\n",
        "probe",
    );
    assert!(
        l.contains("top=0") && (l.contains("verdict=dead") || l.contains("verdict=throws")),
        "{l}"
    );
}

/// `node:ffi`, `node:punycode` and `node:sqlite` declare every key and no
/// value: a declared export is unknown and a key none of them has is absent,
/// through each import form. `process.getBuiltinModule` gives an unknown
/// value for any module here, so only the first half holds through it.
#[test]
fn a_module_with_undescribed_exports_keeps_its_absent_keys() {
    for (module, export) in [
        ("node:ffi", "dlopen"),
        ("node:punycode", "decode"),
        ("node:sqlite", "backup"),
    ] {
        for import in [
            format!("import * as m from \"{module}\";"),
            format!("import m from \"{module}\";"),
            format!(
                "import {{ createRequire }} from \"node:module\";\nconst m = createRequire(import.meta.url)(\"{module}\");"
            ),
            format!("const m = (process as any).getBuiltinModule(\"{module}\");"),
        ] {
            let read = |key: &str| {
                site(
                    &format!(
                        "{import}\nconst v: any = (m as any).{key};\n\
                         if (v !== undefined) console.log(v.probe);\n"
                    ),
                    "probe",
                )
            };
            let l = read(export);
            assert!(!l.contains("verdict=dead"), "{import} .{export}: {l}");
            if import.contains("getBuiltinModule") {
                continue;
            }
            let l = read("noSuchExport");
            assert!(l.contains("verdict=dead"), "{import} .noSuchExport: {l}");
        }
    }
}

/// An undescribed export may do anything with what it is given: an object
/// passed to it is not the literal it was (`backup(db, path, options)` calls
/// `options.progress` later).
#[test]
fn an_undescribed_export_may_change_its_argument() {
    for (module, export) in [
        ("node:ffi", "dlopen"),
        ("node:punycode", "decode"),
        ("node:sqlite", "backup"),
        ("node:sqlite", "DatabaseSync"),
    ] {
        for call in ["", "new "] {
            let l = site(
                &format!(
                    "import * as m from \"{module}\";\n\
                     const o: any = {{ hit: undefined, cb() {{ o.hit = {{ probe: 1 }}; }} }};\n\
                     {call}(m as any).{export}(o);\n\
                     if (o.hit) console.log(o.hit.probe);\n"
                ),
                "probe",
            );
            assert!(!l.contains("verdict=dead"), "{call}{export}: {l}");
        }
    }
}

/// The object `require` returns is an ordinary one: a program's own member is
/// read back.
#[test]
fn a_member_stored_on_a_required_module_is_read_back() {
    for module in ["node:ffi", "node:punycode", "node:sqlite"] {
        let l = site(
            &format!(
                "import {{ createRequire }} from \"node:module\";\n\
                 const m: any = createRequire(import.meta.url)(\"{module}\");\n\
                 m.V = {{ probe: 1 }};\n\
                 if (m.V) console.log(m.V.probe);\n"
            ),
            "probe",
        );
        assert!(!l.contains("verdict=dead"), "{module}: {l}");
    }
}

/// A well-known symbol the live prototype holds is no absent key:
/// `Worker.prototype[Symbol.asyncDispose]` is a function and
/// `URLPattern.prototype[Symbol.toStringTag]` a string.
#[test]
fn a_symbol_member_of_a_declared_prototype_is_not_absent() {
    for (import, read) in [
        (
            "import { Worker } from \"node:worker_threads\";",
            "(Worker.prototype as any)[Symbol.asyncDispose]",
        ),
        (
            "",
            "(globalThis as any).URLPattern.prototype[Symbol.toStringTag]",
        ),
    ] {
        let l = site(
            &format!(
                "{import}\nconst d: any = {read};\nif (d) console.log(({{ a: 1 }} as any).probe);\n"
            ),
            "probe",
        );
        assert!(!l.contains("verdict=dead"), "{read}: {l}");
    }
}
