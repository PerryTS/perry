use super::{BUFFER_OFFSET, MAP, SET};

use std::sync::Arc;

use crate::codegen::{ElisionFacts, ProgramFactsView};
use crate::{CompileOptions, compile_module};

/// IR of `src`, in a program that writes no member of array iteration.
fn ir(src: &str) -> String {
    ir_after(src, |_| {})
}

/// [`ir`], with `transform` run on the module first.
fn ir_after(src: &str, transform: fn(&mut perry_hir::Module)) -> String {
    let src = src.to_string();
    let module = std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(move || {
            let mut cache = perry_diagnostics::SourceCache::new();
            let parsed = perry_parser::parse_typescript_with_cache(&src, "cr.ts", &mut cache)
                .expect("parses");
            let mut module =
                perry_hir::lower_module(&parsed.module, "cr", "cr.ts").expect("lowers");
            transform(&mut module);
            module
        })
        .expect("spawn")
        .join()
        .expect("lowering thread");
    let elision = ElisionFacts {
        array_iteration_unwritten: true.into(),
        array_iterator_close_unwritten: true.into(),
        ..Default::default()
    };
    let opts = CompileOptions {
        emit_ir_only: true,
        // The header offsets are LP64.
        target: Some("x86_64-unknown-linux-gnu".into()),
        program_facts: ProgramFactsView {
            elision: Arc::new(elision),
            ..Default::default()
        },
        ..Default::default()
    };
    let ir = String::from_utf8(compile_module(&module, opts).expect("compiles")).expect("UTF-8");
    crate::testing::verify_ir(&ir, "collection_record").unwrap();
    ir
}

fn has_block(ir: &str, name: &str) -> bool {
    ir.lines()
        .any(|l| l.starts_with(&format!("{name}.")) && l.trim_end().ends_with(':'))
}

/// Whether the loop asks the record's dispatcher for `operation`. Inside the
/// loop's `try` the call is an `invoke`.
fn dispatches(ir: &str, operation: u32) -> bool {
    let arguments = format!(", i32 {operation})");
    ir.lines().any(|l| {
        l.contains(" = ")
            && l.contains("@js_array_record_stack_dispatch(")
            && l.contains(&arguments)
    })
}

#[test]
fn a_loop_over_an_untyped_source_steps_a_set_inline() {
    let f =
        ir("export function f(s: any): any { let t = 0; for (const v of s) t += v; return t; }\n");
    assert!(has_block(&f, "collection.set.live"), "{f}");
    // The pair of a Map entry is made by the dispatcher.
    assert!(!has_block(&f, "collection.map") && dispatches(&f, 6), "{f}");
}

#[test]
fn a_head_of_names_takes_the_entry_without_its_pair() {
    for head in ["[k, v]", "[k]", "[, v]", "[k, v, rest]"] {
        let f = ir(&format!(
            "export function f(m: any): any {{ let t = 0; for (const {head} of m) t += 1; return t; }}\n"
        ));
        assert!(has_block(&f, "collection.map.live"), "{head}: {f}");
        assert!(has_block(&f, "apattern.entry"), "{head}: {f}");
        assert!(dispatches(&f, 7), "{head}: {f}");
        assert!(!dispatches(&f, 8), "{head}: {f}");
    }
}

#[test]
fn a_head_that_needs_the_pair_gets_it() {
    for head in ["e", "[k, ...v]", "[[k], v]", "[k, v = 1]", "{ length: k }"] {
        let f = ir(&format!(
            "export function f(m: any): any {{ let t = 0; for (const {head} of m) t += 1; return t; }}\n"
        ));
        assert!(!has_block(&f, "apattern.entry"), "{head}: {f}");
        assert!(!dispatches(&f, 7), "{head}: {f}");
    }
}

/// `const e` names the entry that the body takes apart: without its pair, any
/// other reader of `e` gets `undefined`.
#[test]
fn an_entry_that_the_program_names_keeps_its_pair() {
    for head in ["const e", "let e", "var e"] {
        for uses in ["g(k);", "g(e);", "g(() => e);", "e[1] = k;"] {
            let f = ir(&format!(
                "declare function g(x: any): any;\nexport function f(m: any): any {{ for ({head} of m) {{ const [k, v] = e; {uses} }} }}\n"
            ));
            assert!(has_block(&f, "collection.set.live"), "{head}: {uses}");
            assert!(!dispatches(&f, 7), "{head}: {uses}");
        }
    }
}

/// The instructions of every block of `ir` whose name starts with `name`.
fn blocks<'a>(ir: &'a str, name: &str) -> Vec<Vec<&'a str>> {
    let mut found = Vec::new();
    let mut lines = ir.lines();
    while let Some(line) = lines.next() {
        if line.starts_with(&format!("{name}.")) && line.trim_end().ends_with(':') {
            let block = lines.by_ref().take_while(|l| !l.trim().is_empty());
            found.push(block.map(str::trim).collect());
        }
    }
    found
}

/// Whether `instruction` may run a collection: any call but an LLVM intrinsic
/// and a marked leaf.
fn may_collect(instruction: &str) -> bool {
    (instruction.contains("call ") || instruction.contains("invoke "))
        && !instruction.contains("@llvm.")
        && !instruction.contains("\"gc-leaf-function\"")
}

/// Whether `block` stores the double in `register` to a home. The home of a
/// value that may be a reference is an `i64` on a target whose stack is
/// scanned (`function::value_homes`): `%xnr.b<n>` holds the bits.
fn stores(block: &[&str], register: &str) -> bool {
    let bits = format!(" = bitcast double {register} to i64");
    block.iter().any(|i| {
        let id = i
            .strip_suffix(bits.as_str())
            .and_then(|name| name.strip_prefix("%xnr.b"));
        id.is_some_and(|id| {
            let store = format!("store i64 %xnr.b{id}, ptr ");
            block.iter().any(|i| i.starts_with(&store))
        })
    })
}

/// A value read from an entry or from a word of the record lives in a register
/// until its home has it. The home is a general register or a stack slot,
/// which a collection scans; the `double` it comes from may sit in a vector
/// register, so nothing may collect before the store.
#[test]
fn nothing_collects_before_an_entry_reaches_its_home() {
    let pairs = ir(
        "export function f(m: any): any { const out: any[] = []; for (const [k, v] of m) out.push({ k, v }); return out; }\n",
    );
    let items = ir(
        "export function f(s: any): any { const out: any[] = []; for (const v of s) out.push({ v }); return out; }\n",
    );
    for block in blocks(&pairs, "collection.map.live") {
        assert!(!block.iter().any(|i| may_collect(i)), "{block:#?}");
        let stores = block.iter().filter(|i| i.starts_with("store volatile"));
        assert_eq!(stores.count(), 2, "key and value: {block:#?}");
    }
    for block in blocks(&pairs, "apattern.entry") {
        assert!(!block.iter().any(|i| may_collect(i)), "{block:#?}");
    }
    let mut homes = 0;
    for block in blocks(&pairs, "apattern.read")
        .into_iter()
        .chain(blocks(&items, "record.next.merge"))
    {
        let registers: Vec<&str> = block
            .iter()
            .filter(|i| i.contains(" = phi double "))
            .filter_map(|i| i.split(" = ").next())
            .collect();
        assert!(!registers.is_empty(), "{block:#?}");
        let end = block
            .iter()
            .position(|i| may_collect(i))
            .unwrap_or(block.len());
        for register in registers {
            assert!(stores(&block[..end], register), "{register}: {block:#?}");
            homes += 1;
        }
    }
    assert!(homes >= 3, "the key, the value and the element");
}

/// A `Map` or a `Set` with no key and no prototype of its own is entered and
/// left without a call.
#[test]
fn a_plain_collection_is_entered_and_ended_inline() {
    let f = ir(
        "export function f(m: any): any { let t = 0; for (const [k, v] of m) t += 1; return t; }\n",
    );
    for name in [
        "collection.entry.owned",
        "collection.entry.plain",
        "collection.end",
    ] {
        let found = blocks(&f, name);
        assert!(!found.is_empty(), "{name}: {f}");
        for block in found {
            assert!(!block.iter().any(|i| may_collect(i)), "{name}: {block:#?}");
        }
    }
}

/// IR of a loop over `m.<method>()`, of an `m` whose type is not known.
fn view_loop(head: &str, method: &str) -> String {
    ir(&format!(
        "export function f(m: any): any {{ let t = 0; for (const {head} of m.{method}()) t += 1; return t; }}\n"
    ))
}

/// A `Map`, a `Set` or an Array with nothing of its own goes around the call,
/// and the loop steps it as a loop over the collection itself.
#[test]
fn a_view_of_a_plain_receiver_makes_no_call() {
    for (head, method) in [("k", "keys"), ("v", "values"), ("[k, v]", "entries")] {
        let f = view_loop(head, method);
        assert!(f.contains(&format!("@js_bm_{method}0(")), "{method}: {f}");
        for name in ["collection.entry.plain", "view.source.held_array"] {
            let found = blocks(&f, name);
            assert!(!found.is_empty(), "{method} {name}: {f}");
            for block in found {
                let goes_around = block.iter().any(|i| i.contains("%view.source.done."));
                assert!(goes_around, "{method} {name}: {block:#?}");
            }
        }
        for name in [
            "collection.entry.plain",
            "view.source.plain_array",
            "view.source.held_array",
            "view.source.done",
            "view.entry.held",
            "collection.step",
            "collection.map.live",
            "collection.set.live",
        ] {
            let found = blocks(&f, name);
            assert!(!found.is_empty(), "{method} {name}: {f}");
            for block in found {
                assert!(
                    !block.iter().any(|i| may_collect(i)),
                    "{method} {name}: {block:#?}"
                );
            }
        }
        // A step over the keys of an array reads no element of it.
        let takes_keys = method == "keys";
        assert!(dispatches(&f, 7), "{method}: {f}");
        assert_eq!(dispatches(&f, 9), !takes_keys, "{method}: {f}");
        assert_eq!(dispatches(&f, 10), takes_keys, "{method}: {f}");
        assert_eq!(
            has_block(&f, "record.next.live"),
            takes_keys,
            "{method}: {f}"
        );
        let takes_pairs = method == "entries";
        assert_eq!(
            has_block(&f, "apattern.entry"),
            takes_pairs,
            "{method}: {f}"
        );
    }
}

/// The pair of an entry is made in the loop, from the record's rooted words,
/// for every receiver of `entries()` and for a source declared as a `Map`.
#[test]
fn a_loop_that_needs_the_pair_makes_it_inline() {
    let declared = ir(
        "export function f(m: Map<any, any>): any { let t = 0; for (const e of m) t += 1; return t; }\n",
    );
    for (f, takes_arrays) in [(view_loop("e", "entries"), true), (declared, false)] {
        let makers = blocks(&f, "collection.make_pair");
        assert_eq!(makers.len(), 1, "{f}");
        assert!(!makers[0].iter().any(|i| may_collect(i)), "{makers:#?}");
        for block in blocks(&f, "collection.map.live") {
            let stores = block.iter().filter(|i| i.starts_with("store volatile"));
            assert_eq!(stores.count(), 2, "key and value: {block:#?}");
        }
        assert!(dispatches(&f, 7) && !dispatches(&f, 8), "{f}");
        assert_eq!(dispatches(&f, 9), takes_arrays, "{f}");
        assert_eq!(has_block(&f, "view.source.array"), takes_arrays, "{f}");
    }
}

/// A body that only reads the item's elements gets them from the entry: a loop
/// that is typed as one over entries makes no pair, a nested loop's body
/// included.
#[test]
fn a_body_that_only_reads_the_item_makes_no_pair() {
    let marked = |source: &str, body: &str| {
        ir_after(
            &format!(
                "declare function g(x: any): any;\nexport function f(m: Map<string, number>): any {{ let t: any = 0; for (const e of {source}) {{ {body} }} return t; }}\n"
            ),
            perry_hir::collection_items::mark_reads,
        )
    };
    for source in ["m", "m.entries()"] {
        for body in [
            "t += e[1];",
            "t += e[0].length + e[1] + e.length;",
            "for (let i = 0; i < 2; i++) g(e[0]);",
            "for (const [k, v] of m) g(e[0] + v);",
        ] {
            let f = marked(source, body);
            assert!(has_block(&f, "collection.read.entry"), "{body}: {f}");
            assert!(!has_block(&f, "collection.make_pair"), "{body}: {f}");
            assert!(!dispatches(&f, 8), "{body}: {f}");
        }
        for body in [
            "g(e);",
            "g(e[0]); g(e);",
            "(e[1] as any)(1);",
            "g(() => e[1]);",
            "(e as any)[1] = 2; t += e[1];",
        ] {
            let f = marked(source, body);
            assert!(!has_block(&f, "collection.read.entry"), "{body}: {f}");
            assert!(has_block(&f, "collection.make_pair"), "{body}: {f}");
        }
    }
}

/// A method may return a built-in iterator that the program holds too: a step
/// reads its next entry and advances the index in the object, with no call.
#[test]
fn a_returned_iterator_steps_in_place() {
    for (head, method) in [("k", "keys"), ("v", "values"), ("[k, v]", "entries")] {
        let f = view_loop(head, method);
        for name in ["view.iterator", "view.backing", "view.of", "view.past"] {
            let found = blocks(&f, name);
            assert!(!found.is_empty(), "{method} {name}: {f}");
            for block in found {
                assert!(
                    !block.iter().any(|i| may_collect(i)),
                    "{method} {name}: {block:#?}"
                );
            }
        }
        // The value of a loop over an iterator is never taken for an entry.
        for block in blocks(&f, "collection.iterator") {
            assert!(
                block.iter().any(|i| i.starts_with("store i32 0,")),
                "{block:#?}"
            );
        }
    }
}

/// A program's own `values()` may return an array, which keeps its indexed head.
#[test]
fn a_loop_over_a_call_keeps_the_indexed_head() {
    let f = ir(
        "export function f(bag: any): any { let t = 0; for (const v of bag.values()) t += v; return t; }\n",
    );
    assert!(has_block(&f, "record.indexed"), "{f}");
}

/// The key and the value stay in rooted words of the record, which live as long
/// as the function: every way out of the loop has to clear them.
#[test]
fn every_way_out_of_the_loop_drops_the_last_entry() {
    let exits = ["g(1)", "break", "break outer", "continue outer", "return 2"];
    let heads = [("[k, v]", "k", "v"), ("e", "e[0]", "e[1]")];
    for (exit, (head, k, v)) in exits.iter().flat_map(|e| heads.map(|head| (e, head))) {
        let src = format!(
            "declare function g(x: any): any;\nexport function f(m: Map<any, any>): any {{ outer: for (;;) {{ for (const {head} of m) {{ if (g({k})) {exit}; g({v}); }} g(0); }} return 1; }}\n"
        );
        let f = ir_after(&src, perry_hir::collection_items::mark_reads);
        let clears = format!("store volatile double {},", super::undefined());
        // The one place that every completion of the loop passes.
        let releases = blocks(&f, "if.then")
            .into_iter()
            .map(|block| block.iter().filter(|i| i.starts_with(&clears)).count())
            .filter(|count| *count > 0);
        // The source, the key and the value.
        assert_eq!(releases.collect::<Vec<_>>(), [3], "{head} {exit}: {f}");
    }
}

/// The LP64 offsets the runtime pins with `offset_of!(<header>, <field>) == N`.
#[test]
fn the_header_offsets_are_the_runtimes() {
    let map = include_str!("../../perry-runtime/src/map.rs");
    let set = include_str!("../../perry-runtime/src/set.rs");
    let map_epoch = (MAP.used.parse::<usize>().unwrap() + 4).to_string();
    let set_epoch = (SET.used.parse::<usize>().unwrap() + 4).to_string();
    for (source, header, field, offset) in [
        (map, "MapHeader", "entries", BUFFER_OFFSET),
        (map, "MapHeader", "used", MAP.used),
        (map, "MapHeader", "compaction_epoch", map_epoch.as_str()),
        (map, "MapHeader", "meta", MAP.metadata),
        (set, "SetHeader", "elements", BUFFER_OFFSET),
        (set, "SetHeader", "used", SET.used),
        (set, "SetHeader", "compaction_epoch", set_epoch.as_str()),
        (set, "SetHeader", "meta", SET.metadata),
    ] {
        let pinned = format!("offset_of!({header}, {field}) == {offset})");
        assert!(source.contains(&pinned), "{pinned}");
    }
}
