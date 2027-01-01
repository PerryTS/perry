//! The walk of the byte-cell births check on small graphs.
use super::*;
use crate::graph::{DataSection, Node};
use std::collections::BTreeSet;
use std::sync::Arc;

const NONE: &[&str] = &[];

/// A graph of functions `(name, calls, takes the address of)`; `data` are
/// data sections `(name, holds the address of)`.
fn graph(functions: &[(&str, &[&str], &[&str])], data: &[(&str, &[&str])]) -> Graph {
    let obj: Arc<str> = "runtime.perry_runtime.hash.rcgu.o".into();
    let strings = |names: &[&str]| names.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
    let nodes: Vec<Node> = functions
        .iter()
        .map(|&(name, calls, refs)| {
            let mut n = Node::new(
                obj.clone(),
                ".text".into(),
                0,
                crate::instructions::Format::Elf,
            );
            n.names.push(name.to_owned());
            n.calls.extend(strings(calls));
            n.refs.extend(strings(refs));
            n
        })
        .collect();
    let globals = nodes
        .iter()
        .map(|n| (obj.clone(), n.names[0].clone()))
        .collect();
    let held = data
        .iter()
        .map(|&(name, targets)| DataSection {
            obj: obj.clone(),
            names: strings(&[name]),
            targets: strings(targets),
        })
        .collect();
    Graph::new(nodes, globals, held).unwrap()
}

fn native(name: &str, symbols: &[&str]) -> Body {
    Body {
        name: name.to_owned(),
        symbols: symbols.iter().map(|s| (*s).to_owned()).collect(),
        info: None,
        bucket: None,
        how: "own body",
    }
}

/// The failures of a check of `natives`, which declare no birth.
fn failures(g: &Graph, rules: &str, natives: &[Body]) -> Result<Vec<String>> {
    let rules = crate::rules::load_rules(rules)?;
    let slots = vec![Vec::new(); g.nodes.len()];
    let report = check(g, &slots, &rules, natives, &HashMap::new(), &[])?;
    let lines: Vec<String> = report
        .lines
        .into_iter()
        .filter(|l| l.contains("FAIL:"))
        .collect();
    assert_eq!(lines.len(), report.failures, "{lines:#?}");
    Ok(lines)
}

const BIRTH: &str = "birth exact alloc -- the one allocation of the fixture\n";
const CUT: &str = "in-hand exact dispatch -- the receiver is a byte cell\n";
const CALLER: &str = "caller exact call_method -- it tests the receiver's kind first\n";

/// `trim` reaches the birth through a dispatch on a receiver.
fn dispatching(extra: &[(&str, &[&str], &[&str])]) -> Graph {
    let mut functions: Vec<(&str, &[&str], &[&str])> = vec![
        ("alloc", NONE, NONE),
        ("dispatch", &["alloc"], NONE),
        ("call_method", &["dispatch"], NONE),
        ("trim", &["call_method"], NONE),
    ];
    functions.extend(extra);
    graph(&functions, &[])
}

#[test]
fn a_cut_with_its_callers_covers_the_native_behind_it() {
    let natives = [native("String.prototype.trim", &["trim"])];
    let g = dispatching(&[]);
    let rules = format!("{BIRTH}{CUT}{CALLER}");
    assert_eq!(failures(&g, &rules, &natives).unwrap(), NONE);
    // Without the cut the native fails: the cut is what covers it.
    let open = failures(&g, BIRTH, &natives).unwrap();
    assert_eq!(open.len(), 1, "{open:#?}");
    assert!(open[0].starts_with("String.prototype.trim: FAIL: its body can reach"));
}

#[test]
fn a_new_caller_of_a_cut_fails_until_it_is_reviewed() {
    let rules = format!("{BIRTH}{CUT}{CALLER}");
    let called = dispatching(&[("fresh", &["dispatch"], NONE)]);
    let lines = failures(&called, &rules, &[]).unwrap();
    assert_eq!(lines.len(), 1, "{lines:#?}");
    assert!(lines[0].contains("NEW CALLER of a cut: fresh calls it"));
    // Whoever takes the address of the cut can call it too.
    let taken = dispatching(&[("fresh", NONE, &["dispatch"])]);
    let lines = failures(&taken, &rules, &[]).unwrap();
    assert_eq!(lines.len(), 1, "{lines:#?}");
    assert!(lines[0].contains("NEW CALLER of a cut: fresh takes its address"));
    // A cut without caller lines has only new callers.
    let lines = failures(&dispatching(&[]), &format!("{BIRTH}{CUT}"), &[]).unwrap();
    assert_eq!(lines.len(), 1, "{lines:#?}");
    assert!(lines[0].contains("NEW CALLER of a cut: call_method calls it"));
}

#[test]
fn a_caller_through_a_slot_is_a_caller() {
    let g = dispatching(&[("wrapper", NONE, NONE)]);
    let rules = crate::rules::load_rules(&format!("{BIRTH}{CUT}{CALLER}")).unwrap();
    let node = |name: &str| g.nodes.iter().position(|n| n.names[0] == name).unwrap();
    let mut slots = vec![Vec::new(); g.nodes.len()];
    slots[node("dispatch")].push(node("wrapper"));
    let report = check(&g, &slots, &rules, &[], &HashMap::new(), &[]).unwrap();
    assert_eq!(report.failures, 1, "{:#?}", report.lines);
    assert!(report.lines[0].contains("NEW CALLER of a cut: wrapper calls it by a slot"));
    // An install that stores the cut in a slot nobody delegates hides callers.
    let g = dispatching(&[("install", NONE, &["dispatch"])]);
    let install = "fills exact install -- it stores the dispatch\n";
    let lines = failures(&g, &format!("{BIRTH}{CUT}{CALLER}{install}"), &[]).unwrap();
    assert_eq!(lines.len(), 1, "{lines:#?}");
    assert!(lines[0].contains("install stores dispatch in a slot no GC rule delegates"));
}

/// Who names the slot a cut is stored in can call it: a `slot` line makes each
/// reader a caller.
#[test]
fn every_reader_of_a_slot_is_a_caller() {
    let install = "fills exact install -- it stores the dispatch\n";
    let slot = "slot exact SLOT -- the install stores the dispatch in it\n";
    let rules = format!("{BIRTH}{CUT}{CALLER}{slot}{install}");
    let stored: (&str, &[&str], &[&str]) = ("install", NONE, &["dispatch", ".bss.SLOT.0#7"]);
    let read = |extra: &[(&str, &[&str], &[&str])]| {
        let mut functions: Vec<(&str, &[&str], &[&str])> = vec![
            ("alloc", NONE, NONE),
            ("dispatch", &["alloc"], NONE),
            ("call_method", NONE, &["SLOT"]),
            stored,
        ];
        functions.extend(extra);
        graph(&functions, &[("TABLE", &["SLOT"])])
    };
    assert_eq!(failures(&read(&[]), &rules, &[]).unwrap(), NONE);
    // One more reader, by name or by data that holds the slot's address.
    for by in ["SLOT", "TABLE"] {
        let lines = failures(&read(&[("fifth", NONE, &[by])]), &rules, &[]).unwrap();
        assert_eq!(lines.len(), 1, "{lines:#?}");
        assert!(lines[0].contains("NEW CALLER of a cut: fifth names its slot"));
    }
    // An install that names none of the listed slots stores it elsewhere.
    let elsewhere = read(&[("install_more", NONE, &["dispatch", "OTHER"])]);
    let rules = rules.replace("exact install ", "prefix install ");
    let lines = failures(&elsewhere, &rules, &[]).unwrap();
    assert_eq!(lines.len(), 1, "{lines:#?}");
    assert!(lines[0].contains("install_more stores dispatch in a slot"));
    // A slot no function names.
    let rules = rules.replace("exact SLOT", "exact GONE");
    let lines = failures(&read(&[]), &rules, &[]).unwrap();
    assert!(
        lines.iter().any(|l| l.contains("slot GONE: FAIL")),
        "{lines:#?}"
    );
}

#[test]
fn a_cut_whose_address_sits_in_unread_data_fails() {
    let g = graph(
        &[
            ("alloc", NONE, NONE),
            ("dispatch", &["alloc"], NONE),
            ("call_method", &["dispatch"], NONE),
        ],
        &[("TABLE", &["dispatch"])],
    );
    let lines = failures(&g, &format!("{BIRTH}{CUT}{CALLER}"), &[]).unwrap();
    assert_eq!(lines.len(), 1, "{lines:#?}");
    assert!(lines[0].contains("its callers are unknown"));
}

#[test]
fn a_rule_left_over_from_older_code_fails() {
    let stale = "caller exact trim -- it called the dispatch once\n";
    let rules = format!("{BIRTH}{CUT}{CALLER}{stale}");
    let lines = failures(&dispatching(&[]), &rules, &[]).unwrap();
    assert_eq!(lines.len(), 1, "{lines:#?}");
    assert!(lines[0].contains("caller trim: FAIL: it names no caller of the cut any more"));
    // A cut that stops nothing.
    let g = dispatching(&[("length", NONE, NONE), ("size", &["length"], NONE)]);
    let idle = "in-hand exact length -- the receiver is a byte cell\n\
                caller exact size -- it tests the receiver's kind first\n";
    let lines = failures(&g, &format!("{BIRTH}{CUT}{CALLER}{idle}"), &[]).unwrap();
    assert_eq!(lines.len(), 1, "{lines:#?}");
    assert!(lines[0].contains("in-hand length: FAIL: the cut stops no path to a birth"));
    // A rule that matches no function is an error of the whole check.
    let gone = format!("{BIRTH}{CUT}{CALLER}origin exact renamed -- the timer calls it\n");
    let error = failures(&dispatching(&[]), &gone, &[]).unwrap_err();
    assert!(error.to_string().contains("origin renamed"), "{error}");
}

/// What makes the thing a cut has in hand stands for the birth: a native
/// that makes it must be covered.
#[test]
fn a_native_that_reaches_a_carrier_must_be_covered() {
    let g = graph(
        &[
            ("alloc", NONE, NONE),
            ("run_steps", &["alloc"], NONE),
            ("off", &["run_steps"], NONE),
            ("hooked", NONE, NONE),
            ("create_codec", &["hooked"], NONE),
        ],
        &[],
    );
    let rules = format!(
        "{BIRTH}carrier exact hooked -- its stream allocates its output later\n\
         in-hand exact run_steps -- the stream was made through hooked\n\
         caller exact off -- the stream it is given has the hooks\n"
    );
    let of_family = [
        native("node:events.EventEmitter.prototype.off", &["off"]),
        native("node:crypto.createHash", &["create_codec"]),
    ];
    assert_eq!(failures(&g, &rules, &of_family).unwrap(), NONE);
    let of_core = [native("console.log", &["create_codec"])];
    let lines = failures(&g, &rules, &of_core).unwrap();
    assert_eq!(lines.len(), 1, "{lines:#?}");
    assert!(lines[0].starts_with("console.log: FAIL: its body can reach"));
}

#[test]
fn a_native_without_a_body_in_the_archives_fails() {
    let g = dispatching(&[]);
    let rules = format!("{BIRTH}{CUT}{CALLER}");
    let lines = failures(&g, &rules, &[native("console.log", &["elsewhere"])]).unwrap();
    assert_eq!(lines.len(), 1, "{lines:#?}");
    assert!(lines[0].starts_with("console.log: FAIL: UNCHECKED"));
}

/// The export body holds what the member's call runs. A declared body that
/// was inlined into it has no symbol; the member is checked all the same.
#[test]
fn an_inlined_declared_body_is_checked_in_the_export_body() {
    let g = |export_calls: &'static [&'static str]| {
        graph(
            &[
                ("alloc", NONE, NONE),
                (ROUTER, NONE, NONE),
                ("getter", NONE, &["export_body"]),
                ("export_body", export_calls, NONE),
            ],
            &[],
        )
    };
    let member = [native("console.log", &[ROUTER, "inlined", "&getter"])];
    assert_eq!(failures(&g(NONE), BIRTH, &member).unwrap(), NONE);
    let lines = failures(&g(&["alloc"]), BIRTH, &member).unwrap();
    assert!(
        lines[0].starts_with("console.log: FAIL: its body can reach"),
        "{lines:#?}"
    );
    // Without the export body, the missing symbol leaves it unchecked.
    let member = [native("console.log", &[ROUTER, "inlined"])];
    let lines = failures(&g(NONE), BIRTH, &member).unwrap();
    assert!(lines[0].contains("UNCHECKED"), "{lines:#?}");
}

#[test]
fn a_caller_line_belongs_to_a_cut() {
    let load = |text: &str| crate::rules::load_rules(text);
    let rules = load(&format!("{BIRTH}{CUT}{CALLER}")).unwrap();
    assert_eq!(rules.len(), 2);
    assert_eq!(rules[1].callers.len(), 1);
    assert!(load(&format!("{BIRTH}{CALLER}")).is_err());
    assert!(load(CALLER).is_err());
}

/// The identifier `s` starts with.
fn word(s: &str) -> &str {
    let ends = |c: char| !c.is_alphanumeric() && c != '_';
    &s[..s.find(ends).unwrap_or(s.len())]
}

/// What stands before and after each place where `code` names one of
/// `names`.
fn naming<'a>(code: &'a str, names: &'a [&str]) -> impl Iterator<Item = (&'a str, &'a str)> {
    names.iter().flat_map(move |name| {
        code.match_indices(name)
            .map(move |(at, _)| (&code[..at], &code[at + name.len()..]))
            .filter(|(before, after)| {
                word(after).is_empty()
                    && !before.ends_with(|c: char| c.is_alphanumeric() || c == '_')
            })
    })
}

fn crates() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn file_names(file: &str, text: &str) -> bool {
    std::fs::read_to_string(crates().join(file))
        .unwrap()
        .contains(text)
}

/// Calls `f(file, function, code)` for each line of code of all crates, test
/// files left out.
fn each_code_line(mut f: impl FnMut(&str, &str, &str)) {
    let mut stack: Vec<_> = std::fs::read_dir(crates())
        .unwrap()
        .map(|e| e.unwrap().path().join("src"))
        .filter(|p| p.is_dir())
        .collect();
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().to_string();
            if path.is_dir() {
                if name != "tests" {
                    stack.push(path);
                }
                continue;
            }
            if !name.ends_with(".rs") || name.contains("test") {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            let file = path.strip_prefix(crates()).unwrap().to_string_lossy();
            let mut function = String::new();
            for line in text.lines() {
                let code = line.trim_start();
                if code.starts_with("//") {
                    continue;
                }
                if let Some((before, after)) = code.split_once("fn ")
                    && (before.is_empty() || before.ends_with(' '))
                {
                    function = word(after).to_owned();
                }
                f(&file, &function, code);
                if line == "}" {
                    function.clear();
                }
            }
        }
    }
}

/// The function whose argument list `before` ends in.
fn callee(before: &str) -> &str {
    let mut open = 0;
    for (at, c) in before.char_indices().rev() {
        match c {
            ')' => open += 1,
            '(' if open > 0 => open -= 1,
            '(' => {
                let ends = |c: char| !c.is_alphanumeric() && c != '_';
                let name = &before[..at];
                return &name[name.rfind(ends).map_or(0, |i| i + 1)..];
            }
            _ => {}
        }
    }
    ""
}

/// `EventEmitter.off` is cut because only a readable stream resumes, and what
/// marks one (`Slot::ReadableFlag`) is a carrier. A third writer of the flag
/// would make streams the walk does not see. The type `Slot` has no maker but
/// its names, so whoever writes the flag names it: every line that does is a
/// read call or is listed here.
#[test]
fn only_the_carriers_mark_a_readable_stream() {
    const NAMES: [&str; 3] = [
        "ReadableFlag",
        "READABLE_FLAG_KEY",
        "hidden_readable_flag_key",
    ];
    const READS: [&str; 3] = ["get_hidden_value", "has_truthy_hidden", "read_slot"];
    // The carriers: `initialize_slots` (its one caller with the flag) and
    // `create_incoming_record`. The other lines declare a name or read.
    const KNOWN: &[(&str, &str, &str)] = &[
        (
            "node_stream.rs",
            "",
            "const READABLE_FLAG_KEY: Slot = Slot::ReadableFlag;",
        ),
        ("node_stream/state_record.rs", "", "ReadableFlag,"),
        (
            "node_stream/state_record.rs",
            "create_incoming_record",
            "words[Slot::ReadableFlag as usize] = TAG_TRUE;",
        ),
        (
            "node_stream/state_record.rs",
            "follow_replaced_state",
            "if word(Slot::ReadableFlag) == crate::value::TAG_UNDEFINED {",
        ),
        (
            "node_stream_constructors.rs",
            "init_readable_state",
            "(Slot::ReadableFlag, bool_value(true)),",
        ),
        (
            "node_stream_keys.rs",
            "hidden_readable_flag_key",
            "READABLE_FLAG_KEY",
        ),
        (
            "node_stream_keys.rs",
            "hidden_readable_flag_key",
            "pub(super) fn hidden_readable_flag_key() -> Slot {",
        ),
        (
            "node_stream_readwrite.rs",
            "flow_readable_stream",
            "[Slot::ReadableFlag, Slot::Destroyed, Slot::ReadableSideFlags],",
        ),
        (
            "node_stream_readwrite.rs",
            "resume_readable_stream",
            "[Slot::ReadableFlag, Slot::Destroyed, Slot::ReadableSideFlags],",
        ),
    ];
    let mut found = Vec::new();
    each_code_line(|file, function, code| {
        let Some(file) = file.strip_prefix("perry-runtime/src/") else {
            return;
        };
        if naming(code, &NAMES).any(|(before, _)| !READS.contains(&callee(before))) {
            found.push(format!("{file}: {function}: {code}"));
        }
    });
    found.sort();
    let mut known: Vec<_> = KNOWN
        .iter()
        .map(|(file, function, code)| format!("{file}: {function}: {code}"))
        .collect();
    known.sort();
    assert_eq!(
        found, known,
        "does a new place write the flag? Then it is a carrier: write its rule"
    );
}

/// A slot of `typedarray_hook_slots` that leads to a cut has its `slot` line
/// below that cut, so whoever reads the slot is a caller. The slots come from
/// the installs, and the rules say what leads to a cut: the stored function is
/// of the cut, or a `caller` line of it, or what a GC rule delegates a wrapper
/// of the cut to. The check itself sees which slots an install names, not
/// which function it stores in which.
#[test]
fn every_slot_that_leads_to_a_cut_has_a_line() {
    const FILE: &str = "perry-runtime/src/typedarray_hook_slots.rs";
    let mut text = String::new();
    // The full names of the functions of the runtime, by their last segment.
    let mut defined: HashMap<String, Vec<String>> = HashMap::new();
    let mut wrappers = Vec::new();
    each_code_line(|file, function, code| {
        if file == FILE {
            text.push_str(code);
        }
        let Some(module) = file.strip_prefix("perry-runtime/src/") else {
            return;
        };
        if !function.is_empty() && code.contains(&format!("fn {function}")) {
            let module = module.trim_end_matches(".rs").trim_end_matches("/mod");
            let name = format!("perry_runtime::{}::{function}", module.replace('/', "::"));
            if file == FILE {
                wrappers.push(name);
            } else {
                let names = defined.entry(function.to_owned()).or_default();
                names.extend([name, function.to_owned()]);
            }
        }
    });
    let all = |pattern: &str| -> Vec<(String, String)> {
        regex::Regex::new(pattern)
            .unwrap()
            .captures_iter(&text)
            .map(|c| {
                let function = c.get(2).map_or("", |f| f.as_str());
                (c[1].to_owned(), function.to_owned())
            })
            .collect()
    };
    let stores = all(r"([A-Z][A-Z0-9_]*)\s*\.set\(\s*(?:\w+::)*(\w+),?\)");
    assert_eq!(stores.len(), text.matches(".set(").count());
    let slots: BTreeSet<_> = all(r"static (\w+): Hook<")
        .into_iter()
        .map(|s| s.0)
        .collect();
    assert_eq!(slots, stores.iter().map(|s| s.0.clone()).collect());

    let rules = crate::rules::load_rules(RULES).unwrap();
    let delegated = crate::rules::load_rules(crate::rules::SEEDS).unwrap();
    let (mut leads, mut listed) = (BTreeSet::new(), BTreeSet::new());
    let mut cut_functions = BTreeSet::new();
    for cut in rules.iter().filter(|r| r.kind == "in-hand") {
        let has = |kind: &str, name: &str| {
            (cut.callers.iter()).any(|line| line.kind == kind && line.matches(name))
        };
        let behind: Vec<_> = (delegated.iter())
            .filter(|d| wrappers.iter().any(|w| cut.matches(w) && d.matches(w)))
            .filter_map(|d| d.targets.as_ref())
            .collect();
        for (slot, function) in &stores {
            let names = (defined.get(function))
                .unwrap_or_else(|| panic!("{slot}: no definition of {function} found"));
            if names.iter().any(|n| cut.matches(n)) {
                cut_functions.insert(function.as_str());
            } else if !(names.iter())
                .any(|n| has("caller", n) || behind.iter().any(|target| target.matches(n)))
            {
                continue;
            }
            leads.insert((cut.line, slot));
        }
        listed.extend(
            (slots.iter())
                .filter(|s| {
                    has(
                        "slot",
                        &format!("perry_runtime::typedarray_hook_slots::{s}"),
                    )
                })
                .map(|slot| (cut.line, slot)),
        );
    }
    assert!(!leads.is_empty());
    assert_eq!(
        leads, listed,
        "(line of the cut, slot): left leads to the cut, right has a `slot` line"
    );

    // No other file takes the address of such a function: neither a call, the
    // definition, nor an import.
    let names: Vec<&str> = cut_functions.into_iter().collect();
    each_code_line(|file, _, code| {
        let taken = naming(code, &names).any(|(_, after)| !after.starts_with(['(', ',']));
        assert!(
            !taken || file == FILE,
            "{file} stores a cut function: {code}"
        );
    });
}

/// The byte methods by name (`install_byte_dispatch`) are linked only when no
/// byte cell can exist, and what holds that at run time is the test in
/// `store_alloc`. So every path to a new byte cell goes through it: these are
/// the functions that make the memory of one, and who calls each. A caller
/// that is not listed makes a cell the test does not see, and with it a
/// receiver for a slot that is empty.
#[test]
fn every_byte_cell_is_born_behind_the_family_test() {
    const STORE: &str = "buffer/store.rs";
    const LAYOUT: &str = "buffer/store/layout.rs";
    const MAKERS: &[(&str, &[(&str, &str)])] = &[
        // A view: the cell it looks into exists.
        (
            "alloc_cell",
            &[
                (LAYOUT, "alloc_foreign"),
                (LAYOUT, "alloc_inline"),
                (STORE, "new_view"),
            ],
        ),
        ("alloc_inline", &[(STORE, "store_alloc_cell")]),
        (
            "alloc_foreign",
            &[(STORE, "store_alloc_cell"), (LAYOUT, "alloc_backing")],
        ),
        ("alloc_backing", &[(STORE, "store_alloc_cell")]),
        ("alloc_shared_sab_impl", &[(STORE, "store_alloc_cell")]),
        // The scratch cells of a sort are no JavaScript values.
        (
            "store_alloc_cell",
            &[(STORE, "store_alloc"), (STORE, "store_alloc_scratch")],
        ),
    ];
    // `alloc_cell` is also the name of the symbol table's own allocator and
    // of the one of native payloads, which make no byte cell.
    const OTHERS: [&str; 4] = [
        "symbol.rs",
        "symbol/space.rs",
        "native_payload.rs",
        "native_payload_owner.rs",
    ];
    let mut found = BTreeSet::new();
    let mut birth = Vec::new();
    each_code_line(|file, function, code| {
        let Some(file) = file.strip_prefix("perry-runtime/src/") else {
            return;
        };
        if file == STORE && function == "store_alloc" {
            birth.push(code.to_owned());
        }
        for (maker, _) in MAKERS {
            let named = naming(code, &[maker]).any(|(before, _)| !before.ends_with("fn "));
            if named && !OTHERS.contains(&file) {
                found.insert((*maker, file.to_owned(), function.to_owned()));
            }
        }
    });
    let known: BTreeSet<_> = MAKERS
        .iter()
        .flat_map(|(maker, callers)| {
            (callers.iter()).map(|(file, f)| (*maker, file.to_string(), f.to_string()))
        })
        .collect();
    assert_eq!(
        found, known,
        "(maker, file, caller): a byte cell is made past `store_alloc`"
    );
    assert_eq!(
        birth[1], "crate::family_never::byte_cell_birth();",
        "the test is the first statement of `store_alloc`"
    );
}

/// What the group of the byte methods by name leaves empty when it is not
/// linked: the slots that lead to a byte method, each with a `slot` line whose
/// callers have a byte cell in hand, and the two that fill the prototype while
/// the realm is built.
#[test]
fn the_byte_dispatch_group_fills_slots_only_a_byte_cell_reaches() {
    let mut slots = BTreeSet::new();
    each_code_line(|file, function, code| {
        if file == "perry-runtime/src/typedarray_hook_slots.rs"
            && function == "install_byte_dispatch"
        {
            let name = word(code);
            if !name.is_empty() && name.chars().all(|c| !c.is_lowercase()) {
                slots.insert(name.to_owned());
            }
        }
    });
    let rules = crate::rules::load_rules(RULES).unwrap();
    let (reviewed, realm): (BTreeSet<_>, BTreeSet<_>) = slots.into_iter().partition(|slot| {
        let name = format!("perry_runtime::typedarray_hook_slots::{slot}");
        (rules.iter())
            .flat_map(|cut| &cut.callers)
            .any(|line| line.kind == "slot" && line.matches(&name))
    });
    let set =
        |names: &[&str]| -> BTreeSet<String> { names.iter().map(|n| n.to_string()).collect() };
    assert_eq!(
        reviewed,
        set(&["BUFFER_DISPATCH", "UINT8_CODEC", "UINT8_DISPATCH"])
    );
    assert_eq!(
        realm,
        set(&["TYPED_ARRAY_PROTO", "TYPED_ARRAY_PROTO_FILL"]),
        "who reads a new slot, and is a byte cell in hand there?"
    );
}

/// The message reader is cut where it rebuilds a byte cell, because a message
/// holds a byte form only when the writer read it from a byte cell. So only
/// the writer's byte-cell arms may make those forms: a new maker (a decoder
/// of bytes from outside, say) fails here until it is read.
#[test]
fn byte_forms_come_from_byte_cells() {
    const FORMS: [&str; 6] = [
        "Uint8Array",
        "ArrayBuffer",
        "ResizableArrayBuffer",
        "TransferredArrayBuffer",
        "SharedArrayBuffer",
        "View",
    ];
    // Where a form is named, as (file, function): the arms of the writer that
    // have the cell's address in hand, and the readers of an existing message.
    const KNOWN: &[(&str, &str)] = &[
        (
            "perry-runtime/src/thread.rs",
            "first_unsupported_transfer_type",
        ),
        ("perry-runtime/src/thread/clone_write.rs", "backing"),
        (
            "perry-runtime/src/thread/clone_write.rs",
            "commit_transfers",
        ),
        ("perry-runtime/src/thread/clone_write.rs", "pointer"),
        ("perry-runtime/src/thread/clone_write.rs", "view"),
        (
            "perry-runtime/src/thread/clone_write.rs",
            "visible_bytes_view",
        ),
    ];
    let mut found = std::collections::BTreeSet::new();
    each_code_line(|file, function, code| {
        // `clone_read.rs` is the reader the rule speaks of.
        if file.ends_with("/clone_read.rs") {
            return;
        }
        assert!(
            !["::*", "::{", " as "]
                .iter()
                .any(|end| code.contains(&format!("SerializedValue{end}"))),
            "{file}: name the forms with their type, this test reads them"
        );
        let names_form = ["SerializedValue::", "Self::"].iter().any(|owner| {
            code.match_indices(owner)
                .any(|(at, _)| FORMS.contains(&word(&code[at + owner.len()..])))
        });
        if names_form && file_names(file, "SerializedValue") {
            found.insert((file.to_owned(), function.to_owned()));
        }
    });
    let known: std::collections::BTreeSet<_> = KNOWN
        .iter()
        .map(|&(file, function)| (file.to_owned(), function.to_owned()))
        .collect();
    assert_eq!(
        found, known,
        "read each new place: is a byte cell in hand there?"
    );
}

/// A function value of the runtime itself (a job, a reaction) is no realm
/// native, and its call is no edge. A birth in it is found through the native
/// that takes its address to make the value.
#[test]
fn a_birth_in_an_internal_job_is_found_through_who_makes_the_job() {
    let g = graph(
        &[
            ("alloc", NONE, NONE),
            ("job", &["alloc"], NONE),
            ("run_jobs", &["call_value"], NONE),
            ("call_value", NONE, NONE),
            ("by_code", NONE, &["job"]),
            ("by_info", NONE, &["JOB_INFO"]),
        ],
        &[("JOB_INFO", &["job"])],
    );
    let natives = [
        native("queueMicrotask", &["by_code"]),
        native("Promise.resolve", &["by_info"]),
        native("console.log", &["run_jobs"]),
    ];
    let lines = failures(&g, BIRTH, &natives).unwrap();
    assert_eq!(lines.len(), 2, "{lines:#?}");
    assert!(lines[0].starts_with("queueMicrotask: FAIL: its body can reach"));
    assert!(lines[1].starts_with("Promise.resolve: FAIL: its body can reach"));
}

/// The step loop of a stream with a native payload allocates its output long
/// after the native that made the stream returned. The families that have
/// stream hooks are the codecs of zlib and the ciphers and digests of
/// crypto (`impl StreamPayload`); the runtime reaches their bodies through a
/// hook, so what covers them is their module's row in the family table.
#[test]
fn the_natives_that_attach_stream_hooks_are_of_the_family() {
    for name in [
        "node:crypto.createCipheriv",
        "node:crypto.createHash",
        "node:crypto.createHmac",
        "node:crypto.createMac",
        "node:crypto.Hash",
        "node:zlib.createGzip",
        "node:zlib.createBrotliDecompress",
        "node:zlib.Gzip",
    ] {
        assert_eq!(covered(name, &HashMap::new()), Some("family"), "{name}");
    }
}
