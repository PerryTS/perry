//! The CommonJS plumbing's own reads are proven one-load sites (lane CJM).
//!
//! A real three-module program goes through the real wrapper and the real
//! support module (`support.rs`), is lowered, and is solved whole-program.
//! Every read the wrapper performs on its own records (`exports`, `link`'s
//! `parent` / `children`) must be proven, `require.cache[<path>]` must reach
//! the cache object only, and
//! no wrapper site may read a `globalThis` property or a property of a
//! builtin `require`. Each of these fails when the corresponding object stops
//! being compiler-owned (the record as a builtin object, the parent link on
//! `globalThis`, the cache as an ordinary map).

use std::path::{Path, PathBuf};

use perry_wpfacts::{FactsConfig, ProgramFacts, Verdict};

use super::support;
use super::wrap::wrap_commonjs_with_body_offset;

/// `(file name, CommonJS source)`, dependencies before dependents; the last
/// one is the entry.
fn solve(sources: &[(&str, &str)]) -> (tempfile::TempDir, Vec<String>, ProgramFacts) {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path().canonicalize().expect("canonical tempdir");
    let paths: Vec<PathBuf> = sources
        .iter()
        .map(|(name, src)| {
            let p = root.join(name);
            std::fs::write(&p, src).expect("write module");
            p
        })
        .collect();
    let keys: Vec<String> = paths
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    let support_path = root.join("perry-cjs.mjs");
    let support_src = support::source(&keys, true);
    let mut texts = vec![(support_path.clone(), support_src)];
    for (i, (_, src)) in sources.iter().enumerate() {
        let entry = i + 1 == sources.len();
        let (wrapped, _) = wrap_commonjs_with_body_offset(src, &paths[i], None, entry, None);
        texts.push((paths[i].clone(), wrapped));
    }
    let resolve = |source: &str| -> Option<String> {
        if source == support::SPECIFIER {
            return Some(support_path.to_string_lossy().into_owned());
        }
        let rel = source.strip_prefix("./")?;
        Some(root.join(rel).to_string_lossy().into_owned())
    };
    let mut modules = Vec::new();
    for (path, text) in &texts {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let ast = perry_parser::parse_typescript(text, &name).expect("wrapped source parses");
        let mut hir =
            perry_hir::lower_module(&ast, &name, &path.to_string_lossy()).expect("lowers");
        for imp in &mut hir.imports {
            if imp.resolved_path.is_none() {
                imp.resolved_path = resolve(&imp.source);
            }
        }
        modules.push((path.to_string_lossy().into_owned(), hir));
    }
    let list: Vec<(String, &perry_hir::Module)> =
        modules.iter().map(|(p, m)| (p.clone(), m)).collect();
    let cfg = FactsConfig {
        max_work: Some(50_000_000),
        ..FactsConfig::default()
    };
    let pf = perry_wpfacts::compute(&list, &cfg);
    let names = modules.iter().map(|(p, _)| p.clone()).collect();
    (dir, names, pf)
}

/// The facts' index of the support module (the solve orders modules itself).
fn support_index(pf: &ProgramFacts) -> u32 {
    pf.dump_text()
        .lines()
        .filter_map(|l| l.strip_prefix("M "))
        .find_map(|l| {
            let (i, path) = l.split_once(' ')?;
            path.ends_with("perry-cjs.mjs")
                .then(|| i.parse().ok())
                .flatten()
        })
        .expect("the support module is one of the solved modules")
}

fn proven(v: &Verdict) -> bool {
    matches!(v, Verdict::T0Mono | Verdict::T0Set)
}

const B: &str = "exports.name = 'b';\nexports.twice = function (n) { return n * 2; };\n";
const C: &str = "const b = require('./b.js');\nexports.name = 'c' + b.name;\n";
const A: &str = "const b = require('./b.js');\nconst c = require('./c.js');\nconsole.log(b.twice(2), c.name, module.exports === exports);\n";

#[test]
fn the_wrappers_own_reads_are_proven_one_load_sites() {
    let (dir, names, pf) = solve(&[("b.js", B), ("c.js", C), ("a.js", A)]);
    let root = dir
        .path()
        .canonicalize()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let dump = pf.dump_text();
    let support = support_index(&pf);
    let wrapped = |s: &perry_wpfacts::SiteFacts| s.module != support;
    // `require.cache["<path>"]`: a key of the cache object and of nothing
    // else. Not at a proven slot: `b.js` may run again after `c.js` added its
    // key (R-RUN-OWN).
    let cache_reads: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| wrapped(s) && s.key.starts_with(&root) && !s.access.is_store())
        .collect();
    // a.js requires b and c, c.js requires b: three static edges, each
    // reading the live entry and, after a reload, the new one.
    assert_eq!(cache_reads.len(), 6, "{names:?}\n{dump}");
    for s in &cache_reads {
        assert!(
            !proven(&s.verdict),
            "cache read {} at a slot\n{dump}",
            s.key
        );
        assert!(
            s.receivers
                .iter()
                .all(|r| r.contains("__PerryDeclaredKeys_")),
            "cache read {} on {:?}\n{dump}",
            s.key,
            s.receivers
        );
    }
    // A record's `exports` (the wrapper's `var exports`, its return, a cached
    // child's exports): the record literal's class, one slot.
    let exports_reads: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| wrapped(s) && s.key == "exports" && !s.is_call && !s.access.is_store())
        .filter(|s| s.receivers.iter().any(|r| r.contains("__AnonShape_")))
        .collect();
    assert!(exports_reads.len() >= 6, "{dump}");
    for s in &exports_reads {
        assert!(proven(&s.verdict), "record exports read not proven\n{dump}");
    }
    // `link`: Node's updateChildren over records.
    for key in ["parent", "children"] {
        let reads: Vec<_> = pf
            .sites
            .iter()
            .filter(|s| s.module == support && s.key == key && !s.is_call && !s.access.is_store())
            .collect();
        assert!(!reads.is_empty(), "no `{key}` read in link\n{dump}");
        for s in reads {
            assert!(proven(&s.verdict), "link reads `{key}` unproven\n{dump}");
        }
    }
    // Nothing the wrapper reads is a `globalThis` property or a property of
    // a builtin `require`.
    for s in pf.sites.iter().filter(|s| wrapped(s)) {
        assert!(
            !s.receivers
                .iter()
                .any(|r| r == "builtin:GlobalThis" || r == "builtin:Require"),
            "wrapper site `{}` reads a builtin receiver {:?}\n{dump}",
            s.key,
            s.receivers
        );
    }
}

/// Every record shares one key sequence, so one slot per key. A key one
/// module adds to its own record is not a birth key: the record's layout
/// holds it after the birth keys, at a slot of its own whose presence is not
/// claimed, so a read is the load plus the hole compare and gives
/// `undefined` until the module adds the key (ECMA-262 10.1.8.1).
#[test]
fn a_key_one_record_adds_is_not_read_at_a_shared_slot() {
    let b = "module.extra = 1;\nexports.extra = module.extra;\n";
    let (_dir, _names, pf) = solve(&[("b.js", b), ("c.js", C), ("a.js", A)]);
    let dump = pf.dump_text();
    let support = support_index(&pf);
    let extra: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| s.module != support && s.key == "extra" && !s.is_call && !s.access.is_store())
        .filter(|s| s.receivers.iter().any(|r| r.contains("__AnonShape_")))
        .collect();
    assert!(!extra.is_empty(), "{dump}");
    let records: Vec<_> = pf
        .templates
        .iter()
        .filter(|t| t.birth_keys.iter().any(|k| k == "__perry_cjs_record"))
        .filter(|t| t.late_keys.iter().any(|k| k == "extra"))
        .collect();
    assert!(!records.is_empty(), "no record adds the key\n{dump}");
    for t in records {
        let f = t.fields.iter().find(|f| f.key == "extra").expect("a row");
        let slot = f.slot.expect("the added key has a slot");
        assert!(slot as usize >= t.birth_keys.len(), "{dump}");
        assert!(
            t.fields
                .iter()
                .all(|g| g.key == "extra" || g.slot != Some(slot)),
            "another key has the added key's slot\n{dump}"
        );
        assert!(!f.definite && f.kind.desc().contains("undef"), "{dump}");
    }
    // The records' shared keys stay proven around it.
    assert!(
        pf.sites
            .iter()
            .filter(|s| s.module != support
                && s.key == "exports"
                && !s.is_call
                && !s.access.is_store())
            .filter(|s| s.receivers.iter().any(|r| r.contains("__AnonShape_")))
            .all(|s| proven(&s.verdict)),
        "{dump}"
    );
}

#[test]
fn the_support_module_is_imported_first() {
    let path = Path::new("/tmp/cjm/x.js");
    let (wrapped, _) = wrap_commonjs_with_body_offset("exports.x = 1;\n", path, None, false, None);
    let first = wrapped
        .lines()
        .find(|l| l.trim_start().starts_with("import "))
        .expect("an import");
    assert!(first.contains(support::SPECIFIER), "{first}");
    assert!(!wrapped.contains("globalThis.__perry_cjs"), "{wrapped}");
}

/// Step 2: a module's born `exports` carries the names it assigns as
/// declared keys, so its own reads and the export snapshots are slots.
#[test]
fn the_born_exports_object_has_the_module_s_export_contract() {
    let b = "exports.name = 'b';\nexports.twice = function (n) { return n * 2; };\nconsole.log(exports.name);\n";
    let (_dir, _names, pf) = solve(&[("b.js", b), ("c.js", C), ("a.js", A)]);
    let dump = pf.dump_text();
    let reads: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| s.key == "name" && !s.is_call && !s.access.is_store())
        .filter(|s| {
            s.receivers
                .iter()
                .all(|r| r.contains("__PerryDeclaredKeysObject_"))
        })
        .collect();
    assert!(!reads.is_empty(), "{dump}");
    for s in reads {
        assert!(proven(&s.verdict), "an exports read is unproven\n{dump}");
    }
}

/// (a) The contract is the born object's only: after `module.exports = X`,
/// a read through `module.exports` may see `X`, which lacks the key.
#[test]
fn the_exports_contract_does_not_follow_a_replacement() {
    let b = "exports.a = 1;\nmodule.exports = { other: 2 };\nconsole.log(module.exports.a);\n";
    let (_dir, _names, pf) = solve(&[("b.js", b), ("c.js", C), ("a.js", A)]);
    let dump = pf.dump_text();
    let reads: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| s.key == "a" && !s.is_call && !s.access.is_store())
        .filter(|s| {
            s.receivers
                .iter()
                .any(|r| !r.contains("__PerryDeclaredKeysObject_"))
        })
        .collect();
    assert!(!reads.is_empty(), "{dump}");
    for s in reads {
        assert!(
            !proven(&s.verdict),
            "a replaced exports read was proven\n{dump}"
        );
    }
}

/// (c) A declared key that becomes an accessor (esbuild's `__export`
/// defines getters) is never read as a data slot.
#[test]
fn a_declared_export_redefined_as_an_accessor_is_not_a_slot() {
    let b = "exports.v = 1;\nObject.defineProperty(exports, 'v', { get() { return 2; } });\nconsole.log(exports.v);\n";
    let (_dir, _names, pf) = solve(&[("b.js", b), ("c.js", C), ("a.js", A)]);
    let dump = pf.dump_text();
    let reads: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| s.key == "v" && !s.is_call && !s.access.is_store())
        .filter(|s| {
            s.receivers
                .iter()
                .any(|r| r.contains("__PerryDeclaredKeysObject_"))
        })
        .collect();
    assert!(!reads.is_empty(), "{dump}");
    for s in reads {
        assert!(
            !proven(&s.verdict),
            "an accessor export was read as a slot\n{dump}"
        );
    }
}

/// (b) A computed store may write a declared key: it probes the key index
/// and lands in the slot, so a static read stays a slot read with the hole
/// compare (and the runtime test pins the value).
#[test]
fn a_computed_exports_store_keeps_declared_reads_sound() {
    let b = "const k = ['x', 'y'][0];\nexports[k] = 'computed';\nexports.x = exports.x + '!';\n";
    let (_dir, _names, pf) = solve(&[("b.js", b), ("c.js", C), ("a.js", A)]);
    let dump = pf.dump_text();
    assert!(
        pf.sites.iter().any(|s| s.key == "x"
            && s.receivers
                .iter()
                .any(|r| r.contains("__PerryDeclaredKeysObject_"))),
        "{dump}"
    );
}

/// Regenerates `perry-wpfacts`'s CommonJS fixtures (`tests/fixtures/cjs_t*`,
/// the per-unit CommonJS tests of `tests/unit_cjs.rs`) from the sources under
/// `tests/fixtures/cjs_src/t*`: the real wrapper output and support module,
/// paths shortened to `/tN`, the `__perry_cjs_open()` arms spliced for a
/// closed program as `cjs_link::resolve_open_sites` does (none of the sets
/// can reach the loader). The entry of a set is its last file.
/// `cargo test -p perry --bin perry -- regenerate_wpfacts_cjs_fixtures --ignored`
#[test]
#[ignore]
fn regenerate_wpfacts_cjs_fixtures() {
    let fixtures =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../perry-wpfacts/src/tests/fixtures");
    // `t6`'s entry requires by a computed specifier: a program that is not
    // closed, its wrappers keep the open arms.
    // `t7`'s `b.js` requires `module` (Node's `Module._cache`): not closed.
    // `t8`'s entry is ESM (`cjs_t8/m.js`, not wrapped): its `createRequire`
    // makes the program not closed, and no wrapped module is the entry.
    // `spec`'s `a.js` requires `process`: not closed, so every static edge
    // keeps its arm that reloads the target by path (R-SPEC).
    let sets: [(&str, &[&str], bool, bool); 8] = [
        ("t1", &["b.js", "a.js", "m.js"], false, true),
        ("t2", &["r.js", "m.js"], false, true),
        (
            "t3",
            &["benchmark.js", "richards.js", "sa_Richards.js"],
            false,
            true,
        ),
        ("t5", &["b.js", "r.js", "m.js"], false, true),
        (
            "t6",
            &["benchmark.js", "som.js", "cd.js", "sa_CD.js"],
            true,
            true,
        ),
        ("t7", &["a.js", "b.js", "m.js"], true, true),
        ("t8", &["l.js"], true, false),
        ("spec", &["b.js", "a.js", "m.js"], true, true),
    ];
    for (t, files, open, cjs_entry) in sets {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().canonicalize().expect("canonical tempdir");
        let root_text = root.to_string_lossy().into_owned();
        let short = format!("/{t}");
        let mut keys = Vec::new();
        for f in files {
            let src = std::fs::read_to_string(fixtures.join("cjs_src").join(t).join(f))
                .expect("fixture source");
            std::fs::write(root.join(f), src).expect("write source");
            keys.push(root.join(f).to_string_lossy().into_owned());
        }
        let out = fixtures.join(format!("cjs_{t}"));
        for (i, f) in files.iter().enumerate() {
            let src = std::fs::read_to_string(root.join(f)).expect("source");
            let entry = cjs_entry && i + 1 == files.len();
            let (wrapped, _) =
                wrap_commonjs_with_body_offset(&src, &root.join(f), None, entry, None);
            let text = resolve_open(&wrapped, open).replace(&root_text, &short);
            std::fs::write(out.join(f), text).expect("write fixture");
        }
        let support =
            resolve_open(&support::source(&keys, cjs_entry), open).replace(&root_text, &short);
        std::fs::write(out.join("perry_cjs.js"), support).expect("write support fixture");
    }
}

/// Keep the arm of every `if (__perry_cjs_open()) { … } else { … }` a closed
/// (or, `open_program`, a not closed) program takes, in text (the HIR pass
/// does the same on the lowered module).
fn resolve_open(text: &str, open_program: bool) -> String {
    let marker = "if (__perry_cjs_open()) {";
    let mut text = text.to_string();
    while let Some(start) = text.find(marker) {
        let open = start + marker.len() - 1;
        let close = matching_brace(&text, open);
        let after = &text[close + 1..];
        let trimmed = after.trim_start();
        let then_arm = text[open + 1..close].to_string();
        let (end, replacement) = if let Some(rest) = trimmed.strip_prefix("else {") {
            let else_open = text.len() - rest.len() - 1;
            let else_close = matching_brace(&text, else_open);
            let else_arm = text[else_open + 1..else_close].to_string();
            (
                else_close + 1,
                if open_program { then_arm } else { else_arm },
            )
        } else {
            (
                close + 1,
                if open_program {
                    then_arm
                } else {
                    String::new()
                },
            )
        };
        text.replace_range(start..end, &replacement);
    }
    text
}

fn matching_brace(text: &str, open: usize) -> usize {
    let bytes = text.as_bytes();
    let mut depth = 0usize;
    for (i, &b) in bytes.iter().enumerate().skip(open) {
        match b {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return i;
                }
            }
            _ => {}
        }
    }
    panic!("unbalanced braces after offset {open}");
}

/// The `require.cache` reads of `pf` in the wrapped modules, by the file
/// name their key ends with, and whether each is proven.
fn cache_reads(dir: &tempfile::TempDir, pf: &ProgramFacts) -> Vec<(String, bool)> {
    let root = dir
        .path()
        .canonicalize()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let support = support_index(pf);
    pf.sites
        .iter()
        .filter(|s| s.module != support && s.key.starts_with(&root) && !s.access.is_store())
        .map(|s| {
            let name = s
                .key
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or_default()
                .to_string();
            (name, proven(&s.verdict))
        })
        .collect()
}

/// R-RUN-OWN: every module's body adds its own cache key, and each body may
/// run again (its entry left the cache: a deletion, an overwrite, a throw)
/// and then adds its key after the others. So a key before another module's
/// has no slot, whatever the order the modules evaluate in.
#[test]
fn a_cache_key_before_another_modules_key_is_not_a_slot() {
    for order in [
        [("b.js", B), ("c.js", C), ("a.js", A)],
        [("c.js", C), ("b.js", B), ("a.js", A)],
    ] {
        let (dir, _names, pf) = solve(&order);
        let dump = pf.dump_text();
        let reads = cache_reads(&dir, &pf);
        for key in ["b.js", "c.js"] {
            assert!(reads.iter().any(|(k, _)| k == key), "{reads:?}\n{dump}");
        }
        assert!(reads.iter().all(|(_, p)| !p), "{reads:?}\n{dump}");
    }
}

/// R-RUN-OWN: a deleted cache entry lets the runtime run the module's body
/// again. Each run fills its own exports object in the order of the text, so
/// the exports keys keep their slots; the cache, HARD after the delete, has
/// none.
#[test]
fn a_cache_deletion_keeps_the_order_of_one_run() {
    let a = "const b = require('./b.js');\nconst k = Object.keys(require.cache)[0];\ndelete require.cache[k];\nconsole.log(b.name);\n";
    let b = "exports.name = 'b';\nexports.twice = function (n) { return n * 2; };\nconsole.log(exports.name);\n";
    // The same keys on an object an earlier run may have made.
    let old = "globalThis.o ||= exports;\nglobalThis.o.name = 'b';\nexports.twice = function (n) { return n * 2; };\nconsole.log(exports.name);\n";
    for (b, ordered) in [(b, true), (old, false)] {
        let (dir, _names, pf) = solve(&[("b.js", b), ("c.js", C), ("a.js", a)]);
        let dump = pf.dump_text();
        for (k, p) in cache_reads(&dir, &pf) {
            assert!(!p, "cache read {k} proven after a deletion\n{dump}");
        }
        let reads: Vec<_> = pf
            .sites
            .iter()
            .filter(|s| s.key == "name" && !s.is_call && !s.access.is_store())
            .filter(|s| {
                s.receivers
                    .iter()
                    .all(|r| r.contains("b.js:__PerryDeclaredKeysObject_"))
            })
            .collect();
        assert!(!reads.is_empty(), "{dump}");
        for s in reads {
            assert_eq!(proven(&s.verdict), ordered, "{b}\n{dump}");
        }
    }
}

/// RPG1b: a store in a loop runs again after the stores that follow it: an
/// exports key first added in a loop keeps no order before a later key.
#[test]
fn an_export_added_in_a_loop_keeps_no_order() {
    let b = "for (let i = 0; i < 2; i++) { if (i === 1) exports.name = 'b'; exports.twice = function (n) { return n * 2; }; }\nconsole.log(exports.name);\n";
    let (_dir, _names, pf) = solve(&[("b.js", b), ("c.js", C), ("a.js", A)]);
    let dump = pf.dump_text();
    let reads: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| s.key == "name" && !s.is_call && !s.access.is_store())
        .filter(|s| {
            s.receivers
                .iter()
                .all(|r| r.contains("b.js:__PerryDeclaredKeysObject_"))
        })
        .collect();
    assert!(!reads.is_empty(), "{dump}");
    for s in reads {
        assert!(
            !proven(&s.verdict),
            "a loop-added export read is proven\n{dump}"
        );
    }
}

/// A `require` of a module that is no CommonJS module goes through the
/// loader, with a path the solve knows only the start of. That path names no
/// builtin module, so the result does not hold all of them: with every module
/// object in the program, these solves took over 500 million units (#17772).
#[test]
fn a_require_of_a_path_the_loader_resolves_solves_in_few_steps() {
    let copy_loop = "const m = require('./e2.mjs');\n\
        for (const k in m) Object.defineProperty(exports, k, { enumerable: true, get: function () { return m[k]; } });\n\
        console.log(typeof require.cache);\n";
    let late_reads = "const late = () => require('./e2.mjs');\n\
        const other = () => require('./e3.mjs');\n\
        Object.keys(late()).forEach(function (k) { Object.defineProperty(exports, k, { enumerable: true, get: function () { return late()[k]; } }); });\n\
        Object.keys(other()).forEach(function (k) { Object.defineProperty(exports, k, { enumerable: true, get: function () { return other()[k]; } }); });\n\
        console.log(typeof require.cache);\n";
    for src in [copy_loop, late_reads] {
        let (_dir, _names, pf) = solve(&[("z.cjs", src)]);
        assert!(!pf.stats.aborted, "{src}");
        assert!(
            pf.stats.phase_work < 1_000_000,
            "{} {src}",
            pf.stats.phase_work
        );
    }
}
