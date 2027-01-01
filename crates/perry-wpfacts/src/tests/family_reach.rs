//! `family_reach`: one test per rule (L0 to L4), each with its negative
//! twin, and the invariants of the realm index the rules read.
use super::*;
use crate::family_reach::FamilyReach;
use perry_runtime_manifest::families;

fn facts_cfg(src: &str, cfg: &FactsConfig) -> ProgramFacts {
    let path = "main.ts".to_string();
    let module = perry_parser::parse_typescript(src, &path).expect("parses");
    let hir = perry_hir::lower_module(&module, "main", &path).expect("lowers");
    let list: Vec<(String, &perry_hir::Module)> = vec![(path, &hir)];
    crate::compute(&list, cfg)
}

fn reach(src: &str) -> FamilyReach {
    let mut cfg = FactsConfig::default();
    cfg.max_work.get_or_insert(50_000_000);
    facts_cfg(src, &cfg)
        .family_reach
        .expect("the fact is computed for a whole program")
}

fn reason(r: &FamilyReach, family: &str) -> String {
    r.families
        .iter()
        .find(|f| f.family == family)
        .unwrap_or_else(|| panic!("no family {family}"))
        .reason
        .clone()
}

fn live(r: &FamilyReach) -> Vec<&'static str> {
    r.families
        .iter()
        .filter(|f| f.live)
        .map(|f| f.family)
        .collect()
}

/// A closed program that touches no family: classes, arrays, a loop,
/// `console.log`, one member of `process`.
const PLAIN: &str = "class P { x: number; constructor(x: number) { this.x = x; } }\n\
     const a: P[] = [];\n\
     for (let i = 0; i < 10; i++) a.push(new P(i));\n\
     let s = 0;\n\
     for (const p of a) s += p.x;\n\
     console.log('plain ' + s + ' ' + process.argv.length);\n";

#[test]
fn a_closed_program_that_names_no_family_has_every_family_never() {
    let r = reach(PLAIN);
    assert_eq!(live(&r), Vec::<&str>::new(), "{:?}", r.dump_lines());
    assert_eq!(r.never(), families::all_families());
    assert_eq!(r.families.len(), families::RUNTIME_FAMILIES.len());
    assert!(!r.live("typedarray"));
    // A family this fact does not list is not claimed.
    assert!(r.live("no_such_family"));
}

#[test]
fn the_dump_has_one_line_per_family() {
    let mut cfg = FactsConfig::default();
    cfg.max_work.get_or_insert(50_000_000);
    let text = facts_cfg(PLAIN, &cfg).dump_text();
    let lines: Vec<&str> = text
        .lines()
        .filter(|l| l.starts_with("# family_reach "))
        .collect();
    assert_eq!(lines.len(), families::RUNTIME_FAMILIES.len());
    assert!(lines.contains(&"# family_reach typedarray never reason=none"));
}

#[test]
fn l1_an_unknown_value_makes_every_family_live() {
    // The result of a body-less `declare function`: an unknown value. (A
    // member of `process` the realm does not declare reads undefined under
    // REALMVAL, cliff 285e2f45a5.)
    let r = reach(
        "declare function hostValue(): any;\nconst h = hostValue();\nconsole.log(typeof h);\n",
    );
    assert_eq!(r.never(), 0, "{:?}", r.dump_lines());
    assert!(
        reason(&r, "regex_engine").starts_with("L1:"),
        "{}",
        reason(&r, "regex_engine")
    );
    // Twin: a global nothing declares is `undefined`, a known value.
    let r = reach("const h = external();\nconsole.log(typeof h);\n");
    assert!(!r.live("typedarray"), "{:?}", r.dump_lines());
    assert!(!r.live("regex_engine"), "{:?}", r.dump_lines());
}

#[test]
fn l1_the_global_object_under_an_unknown_key_makes_every_family_live() {
    let r = reach(
        "const k = process.argv[2] ?? 'Uint8Array';\n\
         const C = (globalThis as any)[k];\nconsole.log(typeof C);\n",
    );
    assert_eq!(r.never(), 0, "{:?}", r.dump_lines());
    // Twin: a constant computed key is a static key, and names one global.
    let r = reach("const C = (globalThis as any)['Uint8' + 'Array'];\nconsole.log(typeof C);\n");
    assert!(r.live("typedarray"));
    assert!(!r.live("temporal"), "{:?}", r.dump_lines());
    assert!(!r.live("regex_engine"), "{:?}", r.dump_lines());
}

#[test]
fn listing_the_global_objects_keys_observes_no_family() {
    let r = reach("const ks = Object.keys(globalThis);\nconsole.log(ks.length >= 0);\n");
    assert!(!r.live("typedarray"), "{:?}", r.dump_lines());
}

#[test]
fn l2_a_birth_the_solve_resolves_is_live_by_the_solve() {
    let r = reach(
        "let n = 0;\n[4].forEach((x: number) => { n = new Uint8Array(x).length; });\nconsole.log(n);\n",
    );
    assert!(r.live("typedarray"));
    assert!(
        reason(&r, "typedarray").starts_with("L2:"),
        "{}",
        reason(&r, "typedarray")
    );
    // Twin: the same shape with an Array.
    let r = reach(
        "let n = 0;\n[4].forEach((x: number) => { n = new Array(x).length; });\nconsole.log(n);\n",
    );
    assert!(!r.live("typedarray"), "{:?}", r.dump_lines());
}

#[test]
fn l2_is_at_member_granularity_on_a_core_holder() {
    // `process.argv` is not `process`: the holder's declared births (a
    // Buffer from `process.stdin`) do not follow from one member.
    let r = reach("console.log(process.argv.length);\n");
    assert!(!r.live("typedarray"), "{:?}", r.dump_lines());
    // Twin: the holder as a value reaches every member.
    let r = reach("const p: any = process;\nconsole.log(typeof p);\n");
    assert!(r.live("typedarray"), "{:?}", r.dump_lines());
}

#[test]
fn l2_an_alias_of_a_constructor_is_live() {
    let r = reach(
        "const U = Uint8Array;\nfunction make(C: any, n: number) { return new C(n); }\n\
         console.log(make(U, 5).length);\n",
    );
    assert!(r.live("typedarray"));
    let r = reach(
        "const U = Array;\nfunction make(C: any, n: number) { return new C(n); }\n\
         console.log(make(U, 5).length);\n",
    );
    assert!(!r.live("typedarray"), "{:?}", r.dump_lines());
}

#[test]
fn an_observation_without_a_birth_is_live() {
    for src in [
        "console.log(typeof Uint8Array);\n",
        "console.log(Buffer.poolSize);\n",
        "console.log(typeof Object.getPrototypeOf(Int8Array));\n",
        "const x: any = [1];\nconsole.log(x instanceof Uint8Array);\n",
        "const x: any = [1];\nconsole.log(ArrayBuffer.isView(x));\n",
    ] {
        let r = reach(src);
        assert!(r.live("typedarray"), "{src}: {:?}", r.dump_lines());
    }
}

#[test]
fn l3_a_birth_in_a_body_generation_does_not_walk_is_live_by_the_text() {
    // The spread callback is not activated (reach class G): the solve holds
    // no typed-array template, the text names the constructor.
    let r = reach(
        "let n = 0;\n[4].forEach(...[(x: number) => { n = new Uint8Array(x).length; }]);\nconsole.log(n);\n",
    );
    assert!(r.live("typedarray"), "{:?}", r.dump_lines());
    // A function nothing calls: live by the text as well.
    let r =
        reach("function never(n: number) { return new Uint8Array(n).length; }\nconsole.log(1);\n");
    assert!(r.live("typedarray"));
    assert!(
        reason(&r, "typedarray").starts_with("L3:"),
        "{}",
        reason(&r, "typedarray")
    );
    // Twin.
    let r = reach("function never(n: number) { return new Array(n).length; }\nconsole.log(1);\n");
    assert!(!r.live("typedarray"), "{:?}", r.dump_lines());
}

#[test]
fn l3_a_type_only_mention_is_live() {
    // Codegen chooses typed-array lowering from the static type.
    let r = reach(
        "function g(a: Float64Array | null): boolean { return a === null; }\nconsole.log(g(null));\n",
    );
    assert!(r.live("typedarray"), "{:?}", r.dump_lines());
    let r = reach(
        "function g(a: number[] | null): boolean { return a === null; }\nconsole.log(g(null));\n",
    );
    assert!(!r.live("typedarray"), "{:?}", r.dump_lines());
}

#[test]
fn l3_a_static_member_key_names_the_member_of_a_family_on_a_core_holder() {
    let r = reach(
        "function f(s: string, on: boolean) { return on ? s.normalize('NFC') : s; }\nconsole.log(f('a', false));\n",
    );
    assert!(r.live("string_normalize"), "{:?}", r.dump_lines());
    assert!(!r.live("typedarray"));
    let r = reach(
        "function f(s: string, on: boolean) { return on ? s.trim() : s; }\nconsole.log(f('a', false));\n",
    );
    assert!(!r.live("string_normalize"), "{:?}", r.dump_lines());
}

#[test]
fn l3_a_computed_key_in_a_body_that_is_not_walked_names_every_prototype_member() {
    let r = reach("function dead(o: any, k: string) { return o[k]; }\nconsole.log(1);\n");
    assert!(r.live("string_normalize"), "{:?}", r.dump_lines());
    assert!(
        reason(&r, "string_normalize").starts_with("L3:a computed key"),
        "{}",
        reason(&r, "string_normalize")
    );
    // No byte cell is on a core prototype: the part is empty for them.
    assert!(!r.live("typedarray"), "{:?}", r.dump_lines());
    // Twin: no computed key.
    let r = reach("function dead(o: any) { return o.k; }\nconsole.log(1);\n");
    assert!(!r.live("string_normalize"), "{:?}", r.dump_lines());
}

#[test]
fn l4_a_live_family_makes_what_it_requires_live() {
    let r = reach("const t = performance.now();\nconsole.log(t >= 0);\n");
    assert!(r.live("perf_hooks"), "{:?}", r.dump_lines());
    for required in ["event_target", "thread", "typedarray"] {
        assert!(
            reason(&r, required).starts_with("L4:required by "),
            "{required}: {}",
            reason(&r, required)
        );
    }
    assert!(!r.live("regex_engine"));
}

#[test]
fn l4_a_linked_interpreter_makes_byte_cells_and_every_dispatch_group_live() {
    let mut cfg = FactsConfig::default();
    cfg.max_work.get_or_insert(50_000_000);
    assert_eq!(live(&reach(PLAIN)), Vec::<&str>::new());
    cfg.dynamic_code = Some("vm".into());
    let r = facts_cfg(PLAIN, &cfg).family_reach.expect("computed");
    assert!(reason(&r, "dyn_eval").starts_with("input:"));
    for id in families::UNSEEN_CODE_FAMILIES {
        assert_eq!(reason(&r, id), "L4:required by dyn_eval", "{id}");
    }
    assert!(!r.live("regex_engine"));
}

/// Each limit that stops the analysis, on its own: nothing is `never`. The
/// flag is what the driver's watch on memory and on time sets.
#[test]
fn l0_a_stopped_analysis_makes_every_family_live() {
    static STOP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
    let limits: [(&str, fn(&mut FactsConfig)); 3] = [
        ("work", |cfg| cfg.max_work = Some(1)),
        ("size", |cfg| cfg.max_pts = Some(1)),
        ("memory or time", |cfg| cfg.stop = Some(&STOP)),
    ];
    for (what, limit) in limits {
        let mut cfg = FactsConfig::default();
        limit(&mut cfg);
        let facts = facts_cfg(PLAIN, &cfg);
        assert!(facts.stats.aborted, "{what}");
        assert_eq!(facts.family_reach.map_or(0, |r| r.never()), 0, "{what}");
    }
}

const PROTO_HELD: &str = "L2:EventTarget.prototype is held as a value";

#[test]
fn a_question_about_a_prototype_holds_no_value() {
    // The read of a getter `performance` inherits asks each interface
    // prototype for a write of the key; the program names none of them.
    let r = reach("console.log(performance.timeOrigin > 0);\n");
    assert!(r.live("perf_hooks"), "{:?}", r.dump_lines());
    assert_ne!(
        reason(&r, "event_target"),
        PROTO_HELD,
        "{:?}",
        r.dump_lines()
    );
}

#[test]
fn a_prototype_the_program_holds_is_held_whenever_it_is_asked() {
    // The questions come before the value and after it.
    for src in [
        "const t = performance.now();\n\
         const p: any = Object.getPrototypeOf(Object.getPrototypeOf(performance));\n\
         console.log(t >= 0, typeof p);\n",
        "const p: any = Object.getPrototypeOf(Object.getPrototypeOf(performance));\n\
         console.log(performance.now() >= 0, typeof p);\n",
        // Held only once a store puts it into a field.
        "const o: any = { p: null };\n\
         const t = performance.now();\n\
         o.p = Object.getPrototypeOf(Object.getPrototypeOf(performance));\n\
         console.log(t >= 0, typeof o.p);\n",
    ] {
        let r = reach(src);
        assert_eq!(
            reason(&r, "event_target"),
            PROTO_HELD,
            "{src}{:?}",
            r.dump_lines()
        );
    }
}

/// A token first named by a question becomes held when a rule names it as a
/// value, and when it arrives in a set by its number alone. Control
/// `heldarrival`: the arrival is ignored.
#[test]
fn an_asked_token_is_held_once_a_set_receives_it() {
    use crate::model::TokKind;
    for ignored in [false, true] {
        let mut m = super::copy_solver_model();
        m.held_arrival_sabotage = ignored;
        let kind = TokKind::native_proto("EventTarget");
        let asked = m.tok_asked(kind.clone());
        assert!(!m.toks.held(asked));
        let n = m.node_l("value");
        m.add_tok(n, asked);
        assert_eq!(m.toks.held(asked), !ignored);
        // Asked again, it stays held; named as a value, it is held.
        assert_eq!(m.tok_asked(kind.clone()), asked);
        assert_eq!(m.toks.held(asked), !ignored);
        assert_eq!(m.tok(kind), asked);
        assert!(m.toks.held(asked));
    }
}

#[test]
fn l4_an_observed_entry_makes_what_it_declares_born_live() {
    // `TextEncoder` declares the birth of a Uint8Array.
    let r = reach("console.log(new TextEncoder().encode('abc').length);\n");
    assert!(r.live("global_text"), "{:?}", r.dump_lines());
    assert!(r.live("typedarray"), "{:?}", r.dump_lines());
    // Twin: a core constructor declares none.
    let r = reach("console.log(new Map([[1, 2]]).size);\n");
    assert!(!r.live("typedarray"), "{:?}", r.dump_lines());
}

#[test]
fn a_date_under_an_unknown_key_keeps_temporal_live() {
    // `Date.prototype.toTemporalInstant` is the one Temporal entry outside
    // the `Temporal` binding: a computed key on a Date may name it.
    let r = reach(
        "const k = process.argv[2] ?? 'getTime';\n\
         const d: any = new Date(0);\nconsole.log(typeof d[k]());\n",
    );
    assert!(r.live("temporal"), "{:?}", r.dump_lines());
    // The member read by name is the entry, L2.
    let r = reach("const d: any = new Date(0);\nconsole.log(typeof d.toTemporalInstant);\n");
    assert_eq!(
        reason(&r, "temporal"),
        "L2:Date.prototype.toTemporalInstant",
        "{:?}",
        r.dump_lines()
    );
    // Twin: a static key of another member names no Temporal entry.
    let r = reach("const d = new Date(0);\nconsole.log(d.getTime());\n");
    assert!(!r.live("temporal"), "{:?}", r.dump_lines());
}

#[test]
fn every_realm_entry_is_classified() {
    for e in crate::native_effects::realm() {
        assert!(
            families::entry_families(e.name).is_some(),
            "{}: its holder `{}` is neither a family holder nor in CORE_HOLDERS / CORE_MODULES \
             (perry-runtime-manifest families.rs)",
            e.name,
            families::entry_root(e.name)
        );
        for b in e.births {
            assert!(
                families::entry_families(b).is_some(),
                "{} births {b}",
                e.name
            );
        }
    }
    // Every holder and member a row names exists in the realm.
    let names: std::collections::BTreeSet<&str> = crate::native_effects::realm()
        .iter()
        .map(|e| e.name)
        .collect();
    let roots: std::collections::BTreeSet<&str> =
        names.iter().map(|n| families::entry_root(n)).collect();
    for f in families::RUNTIME_FAMILIES {
        for h in f.holders {
            assert!(
                roots.contains(h),
                "{}: holder {h} is not in the realm",
                f.id
            );
        }
    }
}

#[test]
fn byte_cells_are_on_no_core_prototype() {
    // The computed-key part of the text rule is empty for the typed-array
    // family: none of its entries, and no producer of one, is a member of a
    // core prototype.
    let bytes = families::family_bit("typedarray");
    assert_eq!(crate::family_reach::index().computed_families() & bytes, 0);
    assert_ne!(
        crate::family_reach::index().computed_families() & families::family_bit("string_normalize"),
        0
    );
}

#[test]
fn every_generic_mint_site_is_classified() {
    // A `builtin_fn(m, "<why>")` site this list does not name makes every
    // program that reaches it an unknown world (L1). Each listed site runs
    // under a hooked load (`tok_load`, `prim_load`, `chain_load`): add a new
    // one to `family_reach::GENERIC_MINTS` once that holds for it.
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = vec![src.join("builtins.rs")];
    let mut dirs = vec![src.join("builtins")];
    while let Some(dir) = dirs.pop() {
        let entries = std::fs::read_dir(&dir)
            .unwrap_or_else(|e| panic!("{}: cannot scan: {e}", dir.display()));
        for path in entries.map(|e| e.expect("directory entry").path()) {
            if path.is_dir() {
                dirs.push(path);
            } else {
                files.push(path);
            }
        }
    }
    let mut seen = 0;
    for file in files {
        let Ok(text) = std::fs::read_to_string(&file) else {
            continue;
        };
        for site in text.split("builtin_fn(m, \"").skip(1) {
            let why = site.split('"').next().unwrap_or("");
            seen += 1;
            assert!(
                crate::family_reach::GENERIC_MINTS.contains(&why),
                "{}: builtin_fn site {why:?} is not in family_reach::GENERIC_MINTS",
                file.display()
            );
        }
    }
    assert!(seen >= 12, "the mint sites were not found ({seen})");
}

#[test]
fn the_famreach_sabotage_says_never_at_the_source() {
    // The negative control of check mode's family claim.
    let src = "const a = new Uint8Array(4);\nconsole.log(a.length);\n";
    assert!(reach(src).live("typedarray"));
    let mut cfg = FactsConfig::default();
    cfg.max_work.get_or_insert(50_000_000);
    cfg.sabotage = Some("famreach:typedarray".into());
    let r = facts_cfg(src, &cfg).family_reach.expect("computed");
    assert!(!r.live("typedarray"));
    assert_eq!(reason(&r, "typedarray"), "none");
    assert_ne!(r.never() & families::family_bit("typedarray"), 0);
}

// R-TOP-HOLDS (design TEMPKEY1 §5): an unknown value holds only what the
// program hands unknown code and what the realm entries that make one birth.

/// A ⊤ function value called with `arg`: what the runtime hands a
/// `process.stdin` 'data' listener (a process event handler only the
/// runtime calls; its parameters hold what ⊤ holds, bounded by the stream's
/// holder), called when it is a function.
fn top_call(arg: &str) -> String {
    format!(
        "process.stdin.on('data', (v: any) => {{ if (typeof v === 'function') v({arg}); }});\n\
         console.log('ok');\n"
    )
}

#[test]
fn r_top_holds_an_unknown_callee_given_no_date_keeps_temporal_never() {
    // (a)
    let r = reach(&top_call("1"));
    assert!(!r.live("temporal"), "{:?}", r.dump_lines());
}

#[test]
fn r_top_holds_a_date_handed_to_an_unknown_callee_keeps_temporal_live() {
    // (b)
    let r = reach(&top_call("new Date(0)"));
    assert!(r.live("temporal"), "{:?}", r.dump_lines());
}

#[test]
fn r_top_holds_a_computed_key_on_a_date_keeps_temporal_live() {
    // (c)
    let r = reach(
        "const k = process.argv[2] ?? 'getTime';\nconst d: any = new Date(0);\nconsole.log(typeof d[k]);\n",
    );
    assert!(r.live("temporal"), "{:?}", r.dump_lines());
}

#[test]
fn r_top_holds_the_member_name_built_from_constants_keeps_temporal_live() {
    // (d)
    let r = reach(
        "const n = 'toTemporal' + 'Instant';\nconst d: any = new Date(0);\nconsole.log(typeof d[n]);\n",
    );
    assert!(r.live("temporal"), "{:?}", r.dump_lines());
}

#[test]
fn r_top_holds_the_global_object_under_an_unknown_key_keeps_temporal_live() {
    // (e)
    let r = reach(
        "const k = process.argv[2] ?? 'Math';\nconst g: any = (globalThis as any)[k];\nconsole.log(typeof g);\n",
    );
    assert!(r.live("temporal"), "{:?}", r.dump_lines());
}

#[test]
fn r_top_holds_a_date_birthing_entry_handed_to_unknown_code_keeps_temporal_live() {
    // (f) fs.statSync births the Dates of a Stats (fs/stats.rs).
    let r = reach(&format!(
        "import * as fs from 'fs';\n{}",
        top_call("fs.statSync")
    ));
    assert!(r.live("temporal"), "{:?}", r.dump_lines());
    let r = reach(&format!(
        "import * as fs from 'fs';\n{}",
        top_call("fs.statSync('.')")
    ));
    assert!(r.live("temporal"), "{:?}", r.dump_lines());
    // Twin: an entry that births no Date.
    let r = reach(&format!(
        "import * as fs from 'fs';\n{}",
        top_call("fs.existsSync")
    ));
    assert!(!r.live("temporal"), "{:?}", r.dump_lines());
}

#[test]
fn r_top_holds_an_unbounded_origin_makes_every_family_live() {
    // (g) A body-less `declare function`'s result: no rule bounds it.
    let r = reach(
        "declare function hostValue(): any;\nconst h = hostValue();\nconsole.log(typeof h);\n",
    );
    assert_eq!(r.never(), 0, "{:?}", r.dump_lines());
}

/// A spawn whose ChildProcess unknown code holds, with options `opts`.
fn spawn_with(opts: &str) -> String {
    format!(
        "import {{ spawn }} from 'child_process';\n\
         const child: any = spawn('true', ['-x'], {opts});\n\
         child.on('message', (m: any) => console.log(typeof m));\n"
    )
}

#[test]
fn r_top_holds_a_spawn_without_advanced_serialization_births_no_date() {
    for opts in [
        "{ stdio: 'inherit' }",
        "{ stdio: ['pipe', 'pipe', 'pipe', 'ipc'], serialization: 'json' }",
    ] {
        let r = reach(&spawn_with(opts));
        assert!(!r.live("temporal"), "{opts}: {:?}", r.dump_lines());
    }
}

#[test]
fn r_top_holds_a_spawn_that_may_use_advanced_serialization_keeps_temporal_live() {
    for opts in [
        "{ stdio: ['pipe', 'pipe', 'pipe', 'ipc'], serialization: 'advanced' }",
        "{ serialization: process.argv[2] as any }",
        "JSON.parse(process.argv[2] ?? '{}')",
    ] {
        let r = reach(&spawn_with(opts));
        assert!(r.live("temporal"), "{opts}: {:?}", r.dump_lines());
    }
}

#[test]
fn r_top_holds_every_runtime_date_birth_is_declared() {
    // Every non-test runtime path that makes a Date states the realm members
    // whose births hold it (directly or through a birth site): a path that
    // calls the date hooks (`date_hook_slots`: code outside the Date
    // family's own), and every caller of a reader that makes Dates from what
    // it reads, whoever wrote it (`READERS`: the structured-clone reader,
    // the v8 deserializer, their wrappers). The Date is a birth of the member
    // that reads, never of a whole family.
    enum By {
        /// The Date family's own entry (the `Date` callable / constructor).
        Date,
        /// A reader itself (its callers are listed).
        Reader,
        Entries(&'static [&'static str]),
        /// The read value can hold no Date: why.
        NoDate(&'static str),
    }
    const READERS: &[&str] = &[
        "deserialize_nanbox_on_current_thread",
        "deserialize_message",
        "deserialize_message_event",
        "dispatch_port_message",
        "clone_with_transfers",
        "v8_deserialize",
        "v8_class_deserializer_read_value",
        "take_runtime_port_message",
        "deserialize_received_message",
    ];
    const PROCESS_LISTENERS: &[&str] = &[
        "process.on",
        "process.once",
        "process.addListener",
        "process.prependListener",
        "process.prependOnceListener",
    ];
    const SPAWNS: &[&str] = &[
        "node:child_process.spawn",
        "node:child_process.exec",
        "node:child_process.execFile",
        "node:child_process.fork",
    ];
    let declared: &[(&str, By)] = &[
        (
            "perry-runtime/src/object/global_this/fetch_globals.rs",
            By::Date,
        ),
        (
            "perry-runtime/src/object/class_registry/construct/builtin.rs",
            By::Date,
        ),
        ("perry-runtime/src/child_process/v8_serde.rs", By::Reader),
        (
            "perry-runtime/src/child_process/reactor.rs",
            By::Entries(SPAWNS),
        ),
        (
            "perry-runtime/src/process/ipc.rs",
            By::Entries(PROCESS_LISTENERS),
        ),
        (
            "perry-runtime/src/fs/stats.rs",
            By::Entries(&[
                "node:fs.stat",
                "node:fs.statSync",
                "node:fs.lstat",
                "node:fs.lstatSync",
                "node:fs.fstat",
                "node:fs.fstatSync",
                "node:fs.watchFile",
                "node:fs.Stats",
                "node:fs/promises.stat",
                "node:fs/promises.lstat",
                "node:fs/promises.open",
            ]),
        ),
        (
            "perry-stdlib/src/crypto/x509.rs",
            By::Entries(&["node:crypto.X509Certificate"]),
        ),
        ("perry-runtime/src/thread/clone_read.rs", By::Reader),
        (
            "perry-runtime/src/node_api_host/values.rs",
            By::Entries(&["process.dlopen"]),
        ),
        (
            "perry-runtime/src/builtins/globals.rs",
            By::Entries(&["structuredClone"]),
        ),
        (
            "perry-runtime/src/perf_hooks.rs",
            By::Entries(&[
                "Performance.prototype.mark",
                "Performance.prototype.measure",
            ]),
        ),
        (
            "perry-runtime/src/thread.rs",
            By::Entries(&["node:perry/thread"]),
        ),
        (
            "perry-runtime/src/thread/agent_slots.rs",
            By::Entries(&["node:perry/thread"]),
        ),
        (
            "perry-runtime/src/thread/class_statics.rs",
            By::Entries(&["node:perry/thread"]),
        ),
        (
            "perry-runtime/src/thread/pending_results.rs",
            By::Entries(&["node:perry/thread"]),
        ),
        (
            "perry-runtime/src/node_v8.rs",
            By::Entries(&[
                "node:v8.deserialize",
                "node:v8.Deserializer",
                "node:v8.DefaultDeserializer",
            ]),
        ),
        (
            "perry-runtime/src/process/worker_restrictions.rs",
            By::NoDate("a worker's argv: strings (worker_options.rs argv_string)"),
        ),
        (
            "perry-runtime/src/node_submodules/diagnostics.rs",
            By::Entries(&[
                "node:diagnostics_channel.subscribe",
                "%DiagChannelSubscribe%",
                "%DiagChannelBindStore%",
                "%DiagTraceSubscribe%",
            ]),
        ),
        (
            "perry-runtime/src/messaging.rs",
            By::Entries(&[
                "MessagePort.prototype",
                "node:worker_threads.receiveMessageOnPort",
            ]),
        ),
        (
            "perry-stdlib/src/worker_threads.rs",
            By::Entries(&["node:worker_threads.receiveMessageOnPort"]),
        ),
        (
            "perry-stdlib/src/worker_threads/channel_pump.rs",
            By::Entries(&["MessagePort.prototype", "BroadcastChannel.prototype"]),
        ),
        (
            "perry-stdlib/src/worker_threads/direct_message.rs",
            By::Entries(PROCESS_LISTENERS),
        ),
        (
            "perry-stdlib/src/worker_threads/environment_data.rs",
            By::Entries(&[
                "node:worker_threads",
                "node:worker_threads.getEnvironmentData",
            ]),
        ),
        (
            "perry-stdlib/src/worker_threads/worker_pump.rs",
            By::Entries(&["node:worker_threads.Worker"]),
        ),
        (
            "perry-stdlib/src/worker_threads/worker_error.rs",
            By::Entries(&["node:worker_threads.Worker"]),
        ),
        (
            "perry-stdlib/src/worker_threads/worker_error/properties.rs",
            By::Entries(&["node:worker_threads.Worker"]),
        ),
    ];
    // A call of `f` in `code`: `f(` not part of a longer name, not its `fn`.
    let calls = |code: &str, f: &str| {
        let pat = format!("{f}(");
        code.match_indices(&pat).any(|(i, _)| {
            let before = &code[..i];
            !before.ends_with(|c: char| c.is_alphanumeric() || c == '_') && !before.ends_with("fn ")
        })
    };
    let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut found = std::collections::BTreeSet::new();
    let mut stack = vec![
        crates.join("perry-runtime/src"),
        crates.join("perry-stdlib/src"),
    ];
    while let Some(dir) = stack.pop() {
        for e in std::fs::read_dir(&dir).unwrap() {
            let p = e.unwrap().path();
            let name = p.file_name().unwrap().to_string_lossy().to_string();
            if p.is_dir() {
                if name != "tests" {
                    stack.push(p);
                }
                continue;
            }
            if !name.ends_with(".rs") || name.contains("test") || name == "date_hook_slots.rs" {
                continue;
            }
            let text = std::fs::read_to_string(&p).unwrap();
            // The file's own code: without its out-of-line test modules
            // (`#[cfg(test)] mod x;`), up to its inline one.
            let lines: Vec<&str> = text.lines().collect();
            let mut code = String::new();
            let mut i = 0;
            while i < lines.len() {
                let next = lines.get(i + 1).map(|l| l.trim());
                if lines[i].trim() == "#[cfg(test)]"
                    && next.is_some_and(|l| l.starts_with("mod ") && l.ends_with(';'))
                {
                    i += 2;
                    continue;
                }
                code.push_str(lines[i]);
                code.push('\n');
                i += 1;
            }
            let code = code.split("#[cfg(test)]\nmod ").next().unwrap();
            let hooks = ["alloc_date_cell(", "js_date_new(", "js_date_new_from_"]
                .iter()
                .any(|f| code.contains(&format!("date_hook_slots::{f}")));
            if hooks || READERS.iter().any(|f| calls(code, f)) {
                let rel = p
                    .strip_prefix(&crates)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                found.insert(rel);
            }
        }
    }
    let listed: std::collections::BTreeSet<String> =
        declared.iter().map(|(f, _)| f.to_string()).collect();
    assert_eq!(
        found, listed,
        "a runtime path births or reads a Date: declare it (R-TOP-HOLDS G2)"
    );
    let realm = crate::native_effects::realm();
    let born = |name: &str| -> Vec<&'static str> {
        realm
            .iter()
            .find(|e| e.name == name)
            .map_or(Vec::new(), |e| e.births.to_vec())
    };
    for (file, by) in declared {
        match by {
            By::Date | By::Reader => {}
            By::NoDate(why) => assert!(!why.is_empty(), "{file}: say why"),
            By::Entries(es) => {
                for e in *es {
                    assert!(
                        realm.iter().any(|x| x.name == *e),
                        "{file}: {e} is no realm entry"
                    );
                    let bs = born(e);
                    assert!(
                        bs.iter().any(|b| *b == "Date" || born(b).contains(&"Date")),
                        "{file}: {e} births {bs:?}, no Date"
                    );
                }
            }
        }
    }
}

#[test]
fn r_top_holds_a_bound_method_hands_out_its_receiver_only_through_its_body() {
    // `existsSync` answers a boolean and reads no `this`: a call makes no
    // `node:fs.default`. An fs member whose body is undeclared keeps it.
    let realm = crate::native_effects::realm();
    let entry = |n: &str| realm.iter().find(|e| e.name == n).unwrap();
    let exists = entry("node:fs.existsSync");
    assert!(exists.births.contains(&"node:fs.default"));
    assert!(!crate::family_reach::call_births(exists).contains(&"node:fs.default"));
    // A declared birth stays: statSync makes the Dates of a Stats.
    assert!(crate::family_reach::call_births(entry("node:fs.statSync")).contains(&"Date"));
    // A member with an undeclared body may return its receiver.
    let open: Vec<&str> = realm
        .iter()
        .filter(|e| e.name.starts_with("node:fs.") && e.effects.is_empty())
        .filter(|e| e.births.contains(&"node:fs.default"))
        .filter(|e| !crate::family_reach::call_births(e).contains(&"node:fs.default"))
        .map(|e| e.name)
        .collect();
    assert!(open.is_empty(), "{open:?}");
}

#[test]
fn r_top_holds_a_named_read_on_the_stdin_chain_is_its_declared_member() {
    // A key on the TTY layout's chain (`setRawMode`, `pipe`) or owned by
    // both layouts (`isPaused`, `readableFlowing`) reads its declaration,
    // never the generic built-in function.
    let src = format!(
        "const s: any = process.stdin;\n\
         const w = [s.setRawMode, s.pipe, s.isPaused, s.readableFlowing, s.prependListener];\n\
         {}",
        top_call("w")
    );
    let r = reach(&src);
    assert!(!r.live("temporal"), "{:?}", r.dump_lines());
}

#[test]
fn r_top_holds_a_spawn_argument_list_of_any_strings_requests_no_advanced_serialization() {
    // bash.ts / mcp.ts: `spawn("bash", ["-c", command], { stdio })`, the
    // argument list holding strings the program reads: an Array operand is
    // the argument list (node normalizeSpawnArguments), never the options.
    let src = "import { spawn } from 'child_process';\n\
         const cmd = process.argv[2] ?? 'true';\n\
         const child: any = spawn('bash', ['-c', cmd], { stdio: ['pipe', 'pipe', 'pipe', 'ipc'] });\n\
         child.on('message', (m: any) => console.log(typeof m));\n";
    let r = reach(src);
    assert!(!r.live("temporal"), "{:?}", r.dump_lines());
    // Twin: the same strings as the options' `serialization` may request it.
    let src = "import { spawn } from 'child_process';\n\
         const cmd = process.argv[2] ?? 'json';\n\
         const child: any = spawn('bash', ['-c', cmd], { stdio: ['pipe', 'pipe', 'pipe', 'ipc'], serialization: cmd as any });\n\
         child.on('message', (m: any) => console.log(typeof m));\n";
    let r = reach(src);
    assert!(r.live("temporal"), "{:?}", r.dump_lines());
}
#[test]
fn r_top_holds_a_computed_read_on_stdin_is_bounded_by_its_members() {
    // An unknown key on `process.stdin` selects one of its members, of its
    // chain, or nothing: unknown code handed the value reaches no Date.
    let read = "const w: any = (process.stdin as any)[process.argv[3] ?? 'pipe'];\n";
    let r = reach(&format!("{read}{}", top_call("w")));
    assert!(!r.live("temporal"), "{:?}", r.dump_lines());
    // Twin: the program writes a Date onto the stream under some key; the
    // computed read may find it.
    let write = "(process.stdin as any)[process.argv[4] ?? 'when'] = new Date(0);\n";
    let r = reach(&format!("{write}{read}{}", top_call("w")));
    assert!(r.live("temporal"), "{:?}", r.dump_lines());
}

#[test]
fn r_top_holds_for_await_over_stdin_reads_its_chunks_only() {
    // admin.ts: `for await (const c of process.stdin) chunks.push(c)`; the
    // chunks go to unknown code. The stream's async iterator hands out its
    // chunks (strings or Buffers): unknown code handed them reaches no Date.
    let src = format!(
        "const chunks: any[] = [];\n\
         async function main() {{ for await (const c of process.stdin) chunks.push(c); }}\n\
         main().then(() => {{ {} }});\n",
        top_call("chunks")
    );
    let r = reach(&src);
    assert!(!r.live("temporal"), "{:?}", r.dump_lines());
}

#[test]
fn r_top_holds_fs_sync_writes_hand_out_no_fs_namespace() {
    // Freehand's config writer: writeFileSync, appendFileSync, chmodSync,
    // copyFileSync, renameSync and closeSync answer undefined, read no `this`
    // and call no program function (node's sync forms take a string or an
    // ArrayBufferView, never an iterable or a Promise). A call makes no
    // `node:fs.default`, so unknown code handed the results reaches no
    // `fs/promises` Date.
    let realm = crate::native_effects::realm();
    for n in [
        "writeFileSync",
        "appendFileSync",
        "chmodSync",
        "closeSync",
        "copyFileSync",
        "renameSync",
    ] {
        let e = realm
            .iter()
            .find(|e| e.name == format!("node:fs.{n}"))
            .unwrap();
        assert!(!e.effects.is_empty(), "{n}");
        assert!(
            !crate::family_reach::call_births(e).contains(&"node:fs.default"),
            "{n}"
        );
    }
    let calls = "fs.writeFileSync('/tmp/a', 'x'), fs.appendFileSync('/tmp/a', 'y'), \
                 fs.chmodSync('/tmp/a', 0o600), fs.copyFileSync('/tmp/a', '/tmp/b'), \
                 fs.renameSync('/tmp/b', '/tmp/c'), fs.closeSync(fs.openSync('/tmp/a', 'r'))";
    let r = reach(&format!(
        "import * as fs from 'fs';\n{}",
        top_call(&format!("[{calls}]"))
    ));
    assert!(!r.live("temporal"), "{:?}", r.dump_lines());
    // Twin: a Stats among the results holds Dates.
    let r = reach(&format!(
        "import * as fs from 'fs';\n{}",
        top_call(&format!("[{calls}, fs.statSync('.')]"))
    ));
    assert!(r.live("temporal"), "{:?}", r.dump_lines());
}

#[test]
fn r_top_holds_hash_and_hmac_hand_out_no_crypto_namespace() {
    // Freehand's transcript key: createHash(..).update(..).digest(..). The
    // calls are declared (node 26): createHash / createHmac make a Hash /
    // Hmac on its prototype, update returns `this`, digest a string or a
    // Buffer, copy another Hash. None of them makes the `node:crypto`
    // namespace, so unknown code handed the results reaches no X509
    // Certificate Date.
    let realm = crate::native_effects::realm();
    for n in [
        "node:crypto.createHash",
        "node:crypto.createHmac",
        "node:crypto.Hash.prototype.update",
        "node:crypto.Hash.prototype.digest",
        "node:crypto.Hash.prototype.copy",
        "node:crypto.Hmac.prototype.update",
        "node:crypto.Hmac.prototype.digest",
    ] {
        let e = realm
            .iter()
            .find(|e| e.name == n)
            .unwrap_or_else(|| panic!("{n}"));
        assert!(!e.effects.is_empty(), "{n}");
        assert!(
            !crate::family_reach::call_births(e).contains(&"node:crypto"),
            "{n}"
        );
    }
    // What unknown code is handed: the digests and the random hex, as in
    // Freehand. The hash objects stay with the program.
    let src = "import { createHash, createHmac, randomBytes } from 'node:crypto';\n\
               const h = createHash('sha256'); h.update('x'); const c = h.copy(); c.update('y');\n\
               const m = createHmac('sha256', 'k').update('x');\n";
    let calls = "createHash('sha256').update(JSON.stringify([1])).digest('hex'), h.digest('hex'), \
                 c.digest(), m.digest('base64'), randomBytes(3).toString('hex')";
    let r = reach(&format!("{src}{}", top_call(&format!("[{calls}]"))));
    assert!(!r.live("temporal"), "{:?}", r.dump_lines());
    // Twin: a Hash object handed to unknown code is still bounded by its
    // module root (node:crypto > X509Certificate > Date): a node module
    // object is no holder of its own (`Index::objects`; the generic rule is
    // a design note, DESIGN-module-object-bound.md).
    let r = reach(&format!("{src}{}", top_call(&format!("[{calls}, h]"))));
    assert!(r.live("temporal"), "{:?}", r.dump_lines());
}
