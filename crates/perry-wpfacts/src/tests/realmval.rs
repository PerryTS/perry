//! REALMVAL: a read of a realm member is the value its declaration gives
//! (the generated realm table, from the runtime's `realm_decl!` sites), never
//! ⊤; a computed key reads the union of the declared members it may spell
//! and the program's stores.
use super::*;
use crate::model::prim;
use perry_hir::realm_manifest::RealmKind;

/// The kind of each `h.k<i> = reads[i]` after `prelude`.
fn kinds(prelude: &str, reads: &[String]) -> Vec<crate::derive::KindFact> {
    let mut src = String::from("class H {");
    for i in 0..reads.len() {
        src += &format!(" k{i}: any = 0;");
    }
    src += " }\nconst h = new H();\n";
    src += prelude;
    for (i, r) in reads.iter().enumerate() {
        src += &format!("h.k{i} = {r};\nconsole.log(h.k{i});\n");
    }
    let pf = facts(&src);
    let t = tmpl(&pf, "H");
    (0..reads.len())
        .map(|i| field(t, &format!("k{i}")).kind.clone())
        .collect()
}

/// The reads of `reads` that hold ⊤.
fn top_reads(prelude: &str, reads: Vec<String>) -> Vec<String> {
    let ks = kinds(prelude, &reads);
    reads
        .into_iter()
        .zip(ks)
        .filter(|(_, k)| k.top)
        .map(|(r, _)| r)
        .collect()
}

fn own_keys(owner: &str) -> Vec<&'static str> {
    crate::builtins::members::realm_entry(owner)
        .unwrap_or_else(|| panic!("{owner} declared"))
        .own
        .iter()
        .filter(|p| !p.symbol && p.key != "__proto__")
        .map(|p| p.key)
        .collect()
}

/// `globalThis[k]` under a key the solver knows nothing of: the declared
/// members (NaN: a number, `undefined`), the program's store
/// (`globalThis.myG = 1`) and `undefined` (absent), not ⊤ (was: loads.rs
/// `globalThis.[computed]`, the c09/m2 stop).
#[test]
fn realmval_global_computed_reads_declared_and_program_values() {
    let ks = kinds(
        "(globalThis as any).myG = 1;\nconst k: string = String(Date.now());\n",
        &["(globalThis as any)[k]".to_string()],
    );
    assert!(!ks[0].top, "{:?}", ks[0]);
    assert_eq!(
        ks[0].prims & (prim::NUM | prim::UNDEF),
        prim::NUM | prim::UNDEF,
        "{:?}",
        ks[0]
    );
}

/// Every member `%Global%` owns reads its declared value, by
/// `globalThis.k` and by the bare name.
#[test]
fn realmval_every_global_member_has_a_value() {
    let keys = own_keys("%Global%");
    assert!(keys.len() > 100, "{keys:?}");
    let mut reads: Vec<String> = keys
        .iter()
        .map(|k| format!("(globalThis as any)[{k:?}]"))
        .collect();
    reads.extend(
        keys.iter()
            .filter(|k| !matches!(**k, "eval"))
            .map(|k| format!("(({k}) as any)")),
    );
    let tops = top_reads("", reads);
    assert!(tops.is_empty(), "⊤ reads: {tops:?}");
}

/// Every member of `process` and of every node module the realm declares
/// reads its declared value (a primitive of its kind, a host string array
/// or record, a native function, a namespace, a declared getter's result);
/// a computed key reads their union.
#[test]
fn realmval_every_host_member_has_a_value() {
    let mut reads: Vec<String> = own_keys("process")
        .iter()
        .filter(|k| !crate::builtins::declared_any("process", k))
        .map(|k| format!("(process as any)[{k:?}]"))
        .collect();
    reads.push("(process as any)[k]".into());
    let mut prelude = String::from("const k: string = String(Date.now());\n");
    let mods: Vec<&'static str> = crate::native_effects::realm()
        .iter()
        .filter(|e| {
            e.kind == RealmKind::Namespace
                && e.name.starts_with("node:")
                && !e.name.contains(['.', '@', '/'])
                && !e.name.starts_with("node:__")
        })
        .map(|e| e.name)
        // A module `perry compile` resolves (HIR's builtin module set; an
        // npm-provided namespace such as `node:cheerio` lowers only from its
        // package).
        .filter(|md| {
            let src = format!("import * as M from {md:?};\nconsole.log(M);\n");
            let module = perry_parser::parse_typescript(&src, "t.ts").expect("parses");
            perry_hir::lower_module(&module, "t", "t.ts").is_ok()
        })
        .collect();
    assert!(mods.len() > 20, "{mods:?}");
    let mut skipped = Vec::new();
    for (i, md) in mods.iter().copied().enumerate() {
        prelude += &format!("import * as M{i} from {md:?};\n");
        for (j, key) in own_keys(md).into_iter().enumerate() {
            // A member declared `any` (`process.permission`) is unknown by
            // declaration.
            if crate::builtins::declared_any(md, key) {
                continue;
            }
            reads.push(format!("(M{i} as any)[{key:?}]"));
            // The same member through the module's export cell: `M.key`, and
            // a named import.
            if key != "default" {
                reads.push(format!("(M{i}.{key} as any)"));
                // A member the host platform's namespace omits (#3902: the
                // Linux-only `node:constants` `O_DIRECT` off Linux) is no
                // named export there, and importing it fails to lower, as
                // Node's ESM instantiation does.
                let named = format!("import {{ {key} as m }} from {md:?};\nconsole.log(m);\n");
                let module = perry_parser::parse_typescript(&named, "t.ts").expect("parses");
                let lowers = perry_hir::lower_module(&module, "t", "t.ts").is_ok();
                assert!(lowers || md == "node:constants", "{md} exports no {key}");
                if lowers {
                    prelude += &format!("import {{ {key} as m{i}_{j} }} from {md:?};\n");
                    reads.push(format!("(m{i}_{j} as any)"));
                }
            }
        }
        // The union of the declared members is no answer where the declaration
        // states none: that read is unknown.
        let entry = crate::builtins::members::realm_entry(md).expect("declared");
        // Nor where the module is declared by name alone, with no own key and
        // no [[Prototype]] (tests/unstated.rs).
        if entry.own.is_empty() && entry.proto.is_none() {
            continue;
        }
        if crate::builtins::members::members_unstated(entry) {
            skipped.push(md);
        } else {
            reads.push(format!("(M{i} as any)[k]"));
        }
    }
    assert_eq!(
        skipped,
        ["node:streams"],
        "a module declaration lost its members"
    );
    assert!(crate::builtins::declared_any("process", "permission"));
    assert!(crate::builtins::declared_any("node:process", "permission"));
    let tops = top_reads(&prelude, reads);
    assert!(tops.is_empty(), "{} ⊤ reads: {tops:?}", tops.len());
}

/// The declarations that state only `__module__`, so that any other key of
/// theirs is unknown (`members_unstated`). One more here is a declaration that
/// lost its members, and with them what the analysis knows of them.
#[test]
fn the_declarations_without_members_are_the_known_ones() {
    let mut unstated: Vec<&str> = crate::native_effects::realm()
        .iter()
        .filter(|e| crate::builtins::members::members_unstated(e))
        .map(|e| e.name)
        .collect();
    unstated.sort_unstable();
    assert_eq!(
        unstated,
        [
            "node:crypto.constants",
            "node:crypto.default.constants",
            "node:crypto.subtle",
            "node:crypto.webcrypto",
            "node:fs.constants",
            "node:os.constants",
            "node:readline.default",
            "node:streams",
            "node:string_decoder.default",
            "node:v8.default.startupSnapshot",
            "node:v8.startupSnapshot",
        ],
        "a declaration lost its members"
    );
}

/// `Blob.prototype.type` is a getter whose declaration returns a string
/// (proto_methods.rs `Blob.prototype.type.<get>`, `returns(prim(str))`).
#[test]
fn realmval_blob_type_reads_its_declared_result() {
    let ks = kinds("", &["new Blob([]).type".to_string()]);
    assert!(!ks[0].top, "{:?}", ks[0]);
    assert_eq!(ks[0].prims & prim::STR, prim::STR, "{:?}", ks[0]);
}

/// STOP3 (c09 stop, builtins.rs:430 `argument of builtin Module("Atomics")
/// .toJSON`): a named-key call on a host namespace object calls what [[Get]]
/// of the key reads. `Atomics` and `Intl` own no `toJSON`/`foo` (the read is
/// `undefined`, the call a TypeError: no value), and `toString` is
/// `Object.prototype.toString` (a string): no result is ⊤.
#[test]
fn stop3_host_namespace_call_calls_the_read_value() {
    let reads: Vec<String> = [
        "(Atomics as any).toJSON()",
        "(Atomics as any).foo(1)",
        "(Intl as any).toJSON()",
        "(Atomics as any).toString()",
        "(process as any).toJSON()",
        "(globalThis as any).toJSON()",
        // NSPRIM: ToPrimitive looks up `@@toPrimitive` first (7.1.1), a
        // named key read like any other: absent, so `valueOf`/`toString`.
        "+(Atomics as any)",
        "`${Atomics as any}`",
        "(Intl as any) + \"\"",
        "+(process as any)",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    assert_eq!(top_reads("", reads), Vec::<String>::new());
}

/// STOP5 (c09 rule-wide): a named-key call on the global object or
/// `process` calls what [[Get]] reads: the callee a program stored there
/// runs (its result is the argument, a number), and a key neither the realm
/// declares nor the program stores has no callee (no result).
#[test]
fn stop5_host_object_call_runs_the_stored_callee() {
    let prelude = "(globalThis as any).idg = (x: any) => x;\n\
                   (process as any).idp = (x: any) => x;\n";
    let ks = kinds(
        prelude,
        &[
            "(globalThis as any).idg(7)".to_string(),
            "(process as any).idp(7)".to_string(),
        ],
    );
    for k in &ks {
        assert!(!k.top, "{k:?}");
        assert_eq!(k.prims & prim::NUM, prim::NUM, "{k:?}");
    }
    assert_eq!(
        top_reads(
            "",
            vec![
                "(process as any).someAbsentKey(1)".to_string(),
                "(globalThis as any).someAbsentKey(1)".to_string(),
            ]
        ),
        Vec::<String>::new()
    );
}

/// Every form that names `node:process` reads the members the one process
/// object declares: a member the runtime gives by a runtime value (`argv`,
/// `title`), a native function (`umask`), and the module's `default`.
#[test]
fn process_module_members_read_as_the_global_process() {
    let prelude = "import * as ns from \"node:process\";\n\
                   import { argv, title, umask } from \"node:process\";\n";
    let reads = [
        "process.title",
        "ns.title",
        "(title as any)",
        "(process as any).argv",
        "(ns as any).argv",
        "(argv as any)",
        "(process as any).umask",
        "ns.umask",
        "(umask as any)",
    ]
    .map(String::from);
    let ks = kinds(prelude, &reads);
    for (r, k) in reads.chunks(3).zip(ks.chunks(3)) {
        assert!(!k[0].top, "{r:?}: {k:?}");
        assert_eq!(format!("{:?}", k[0]), format!("{:?}", k[1]), "{r:?}");
        assert_eq!(format!("{:?}", k[0]), format!("{:?}", k[2]), "{r:?}");
    }
    // `title` reads as `execPath` does: the String the runtime declares
    // (`runtime(process.title, string)`).
    let control = kinds(prelude, &["process.execPath".to_string()]);
    assert_eq!(ks[0].prims, control[0].prims, "{:?}", ks[0]);
    assert!(ks[0].prims & prim::STR != 0, "{:?}", ks[0]);
    // `umask` is the declared function, not `undefined`.
    assert!(ks[6].funcs > 0 || !ks[6].objs.is_empty(), "{:?}", ks[6]);
    let d = kinds(prelude, &["(ns as any).default.title".to_string()]);
    assert!(!d[0].top && d[0].prims & prim::STR != 0, "{:?}", d[0]);
}
