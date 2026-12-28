//! What a builtin's result is described as holds every value the builtin can
//! return, as the check-mode claim of the call or read says it
//! (`value_kinds`, `ModuleBindings::value_kinds`).
use super::*;
use perry_hir::ValueKinds as K;

/// The kinds claimed at the sites named `key` of `src`: `K::ALL` where one
/// of them has no claim.
pub(super) fn kinds(src: &str, key: &str) -> u16 {
    kinds_under(src, key, None)
}

fn kinds_under(src: &str, key: &str, sabotage: Option<&str>) -> u16 {
    let at: Vec<u16> = claims(src, sabotage, false)
        .into_iter()
        .filter(|(k, _)| k == key)
        .map(|(_, kinds)| kinds)
        .collect();
    at.iter().copied().reduce(|a, b| a | b).unwrap_or(K::ALL)
}

/// The facts of `src` with the check mode's claims. `cleaned`: after the
/// post-inline cleanups, which rewrite a hash chain.
fn checked(src: &str, sabotage: Option<&str>, cleaned: bool) -> ProgramFacts {
    let cfg = FactsConfig {
        verify_facts: true,
        sabotage: sabotage.map(str::to_owned),
        max_work: Some(50_000_000),
        ..Default::default()
    };
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let mut hir = foreign_code(perry_hir::lower_module(&module, "t", "t.ts").expect("lowers"));
    if cleaned {
        perry_transform::post_inline_cleanups(&mut hir);
    }
    // As the compiler hands it over: a generator is its step closure.
    perry_transform::transform_generators(&mut hir);
    compute(&[("t.ts".to_string(), &hir)], &cfg)
}

/// Whether a read of `key` in `src` has an unknown receiver.
fn whole_top(src: &str, key: &str) -> bool {
    site(&checked(src, None, false), key).top
}

/// Every claim of `src`, the site's key and its kinds.
fn claims(src: &str, sabotage: Option<&str>, cleaned: bool) -> Vec<(String, u16)> {
    let pf = checked(src, sabotage, cleaned);
    pf.bindings
        .iter()
        .flat_map(|b| &b.value_kinds)
        .map(|(_, key, kinds)| (key.clone(), *kinds))
        .collect()
}

/// A method without a declared result may return any object.
#[test]
fn an_undescribed_buffer_method_has_an_unknown_result() {
    let src = "const b: any = Buffer.from([1, 2]);\nconsole.log(b.inspect());\n";
    assert_eq!(kinds(src, "inspect()") & K::OBJECTS, K::OBJECTS);
}

/// `Buffer.prototype.toJSON` (Node lib/buffer.js) returns an ordinary object
/// `{ type, data }`, `data` an Array.
#[test]
fn a_buffers_json_is_an_object_with_an_array() {
    let src = "const b: any = Buffer.from([1, 2]);\nconst j = b.toJSON();\nconsole.log(j.data);\n";
    assert_eq!(kinds(src, "toJSON()"), K::OTHER);
    assert_ne!(kinds(src, "data") & K::ARRAY, 0);
}

/// A method called with a spread argument, whose operands are not told
/// apart: the view `%TypedArray%.prototype.subarray` returns (23.2.3.30).
#[test]
fn a_spread_call_of_a_view_method_may_return_a_view() {
    let src = "const u: any = new Uint8Array(4);\nconst a: any[] = [0, 1];\n\
               const s = u.subarray(...a);\nconsole.log(s);\n";
    assert_ne!(kinds(src, "subarray()") & K::VIEW, 0);
}

/// `os.cpus()` holds records that hold a record; `path.parse` holds Strings
/// alone, by a named key as by any other.
#[test]
fn a_container_of_containers_holds_them_under_a_named_key() {
    let src = "import os from 'node:os';\nimport path from 'node:path';\n\
               const c: any = os.cpus();\nconst t = c[0].times;\n\
               const d = (path.parse('/a/b') as any).dir;\nconsole.log(t, d);\n";
    assert_ne!(kinds(src, "times") & K::OTHER, 0);
    assert_eq!(kinds(src, "dir") & K::OBJECTS, 0);
}

/// GetTemplateObject (13.2.8.4 step 14): `raw` is an Array.
#[test]
fn a_template_objects_raw_may_be_an_array() {
    let src = "function tag(s: any, ...v: any[]) { return s.raw; }\nconsole.log(tag`a${1}b`);\n";
    assert_ne!(kinds(src, "raw") & K::ARRAY, 0);
}

/// `Object.prototype.valueOf` (20.1.3.7) on a primitive is its wrapper and
/// never a primitive.
#[test]
fn object_value_of_a_primitive_is_its_wrapper() {
    let src = "const w: any = Object.prototype.valueOf.call(5);\nconsole.log(w);\n";
    let k = kinds(src, "call()");
    assert_ne!(k & K::OTHER, 0, "{k:#x}");
    assert_eq!(k & !K::OBJECTS, 0, "{k:#x}");
}

/// A described result keeps its kind: a Number, a String, an Array.
#[test]
fn a_described_result_is_claimed() {
    let src = "const s: any = 'a,b';\nconsole.log(s.split(','), s.indexOf(','), s.trim());\n";
    assert_eq!(kinds(src, "split()"), K::ARRAY);
    assert_eq!(kinds(src, "indexOf()"), K::NUMBER);
    assert_eq!(kinds(src, "trim()"), K::STRING);
}

/// A call the facts give no result is a claim of its own: it never
/// completes normally (7.3.13 step 2).
#[test]
fn a_call_that_only_throws_has_no_kind() {
    let src = "const o: any = { f: 1 };\ntry { o.f(); } catch { console.log(1); }\n";
    assert_eq!(kinds(src, "f()"), 0);
}

/// The negative control drops the objects of every claim.
#[test]
fn the_control_claims_no_object() {
    let src = "const s: any = 'a,b';\nconsole.log(s.split(','));\n";
    assert_eq!(kinds_under(src, "split()", Some("valuekinds")), 0);
}

/// The call of a generator function gives a generator object (27.5.1), an
/// ordinary object, though the model holds its step closure; a call that
/// returns a function gives a function.
#[test]
fn a_generator_call_gives_an_object() {
    let src = "function* g(n: number) { yield n; }\nconsole.log([...g(3)]);\n";
    assert_eq!(kinds(src, "()"), K::OTHER);
    let src = "async function* g(n: number) { yield n; }\nconst it = g(3);\nconsole.log(it);\n";
    assert_eq!(kinds(src, "()"), K::OTHER);
    let src = "function f(n: number) { return () => n; }\nconst h = f(3);\nconsole.log(h);\n";
    assert_eq!(kinds(src, "()"), K::FUNCTION);
}

/// `keep[50][1]` is two element reads at one position: the claim of the site
/// holds the inner Array and the outer element, also where the outer read is
/// a converted one and its node does not hold the value.
#[test]
fn two_element_reads_at_one_position_share_the_claim() {
    let src = "function f(n: number): number {\n  const keep: number[][] = [];\n  let s = 0;\n\
               for (let i = 0; i < n; i++) { keep.push([i, i * 2]); if (keep.length > 9) keep.shift(); }\n\
               return s + keep.length + keep[5][1];\n}\nconsole.log(f(20));\n";
    let k = kinds(src, "[]");
    assert_eq!(k & (K::ARRAY | K::NUMBER), K::ARRAY | K::NUMBER, "{k:#x}");
}

/// The state between the calls of a hash chain (`perry_hir::crypto_chain`) is
/// a number of the runtime where the facts hold the Hash object: no claim.
#[test]
fn the_state_of_a_hash_chain_has_no_claim() {
    let src = "import { createHash, createHmac } from 'node:crypto';\nconst s: any = 'a,b';\n\
               console.log(createHash('md5').update('a').digest('hex'));\n\
               const h = createHmac('md5', 'k');\nh.update('a');\n\
               console.log(h.digest('hex'), s.split(','));\n";
    let claims = claims(src, None, true);
    assert!(claims.iter().any(|(key, _)| key == "split()"), "{claims:?}");
    for (key, _) in &claims {
        let name = key.trim_end_matches("()");
        assert!(
            !perry_hir::crypto_chain::returns_chain_state(name),
            "{claims:?}"
        );
    }
}

/// A program's own method with the name of a chain call keeps its claim.
#[test]
fn a_method_named_like_a_chain_call_has_a_claim() {
    let src = "const o: any = { __perryHashChainInit(s: string) { return s.split(','); } };\n\
               console.log(o.__perryHashChainInit('a,b'));\n";
    let claims = claims(src, None, true);
    assert!(
        claims
            .iter()
            .any(|(key, _)| key == "__perryHashChainInit()"),
        "{claims:?}"
    );
}

/// A dead-zone operation (`js_tdz_check_binding`) is no read or call of the
/// program, its operands (the binding and its name) no value of one.
#[test]
fn a_dead_zone_check_is_no_call_site() {
    let src = "const f = () => mk(3);\nconst g: any = f;\nconst mk = (n: number) => [n];\n\
               console.log(g());\n";
    assert_eq!(kinds(src, "()"), K::ARRAY);
    let src = "function r(i: number): any { return a[i]; }\nconst h: any = r;\n\
               const a: any[] = [1, 2];\nconsole.log(h(0));\n";
    let k = kinds(src, "()");
    assert_eq!(k & (K::OBJECTS | K::STRING), 0, "{k:#x}");
}

/// The `next` a for-of over a builtin iterator keeps is a function
/// (7.4.2 GetIteratorDirect), which no claim denies.
#[test]
fn a_builtin_iterators_kept_next_is_not_claimed_absent() {
    let src = "async function f(p: any[]) {\n  for (const [i, q] of p.entries()) console.log(i, await q);\n}\n\
               f([Promise.resolve(1)]);\n";
    let k = kinds(src, "iteratorNextMethod()");
    assert_ne!(k & K::FUNCTION, 0, "{k:#x}");
}

/// The async iterator of a stream (Streams Standard 4.2.5, 4.3): `next`
/// resolves with a record holding a chunk of that stream, `return` with one
/// holding its argument.
#[test]
fn a_stream_iterator_gives_the_streams_chunks() {
    const MK: &str = "function mk(): any { return new ReadableStream({ start(c) { c.enqueue([1]); c.close(); } }); }\n";
    for (step, open) in [
        ("[Symbol.asyncIterator]()", "next()"),
        (".values()", "next()"),
        (".values({ preventCancel: true })", "return([2])"),
    ] {
        let src = format!(
            "{MK}async function f() {{\n  const r = await mk(){step}.{open};\n  console.log(r.value, r.done);\n}}\nf();\n"
        );
        let value = kinds(&src, "value");
        assert_eq!(
            value & (K::ARRAY | K::UNDEFINED),
            K::ARRAY | K::UNDEFINED,
            "{step} {value:#x}"
        );
        assert_eq!(value & K::STRING, 0, "{step} {value:#x}");
        assert_eq!(kinds(&src, "done") & K::OBJECTS, 0, "{step}");
    }
    let src = format!(
        "{MK}async function f() {{\n  for await (const v of mk()) console.log(v.length);\n}}\nf();\n"
    );
    assert!(!whole_top(&src, "length"));
}

/// `keys`, `values` and `entries` of Headers and FormData give iterators
/// over Strings, chunks of the form, and pairs of them.
#[test]
fn headers_and_form_iterators_hold_strings() {
    for o in ["new Headers({ a: \"1\" })", "new URLSearchParams(\"a=1\")"] {
        let src = format!(
            "function mk(): any {{ return {o}; }}\nconst o = mk();\nconst v = o.keys().next().value;\nconst p = o.entries().next().value;\nconsole.log(v, p[0], p[1]);\n"
        );
        assert_eq!(kinds(&src, "[]") & K::OBJECTS, 0, "{o}");
        assert_ne!(kinds(&src, "[]") & K::STRING, 0, "{o}");
    }
}

/// A stream the runtime makes holds what it puts there: a Blob's and a
/// buffered body Uint8Arrays (File API 3.3.4, Fetch 5.2). The body of a
/// Response over a stream is that stream.
#[test]
fn the_runtimes_streams_hold_their_chunks() {
    for stream in [
        "new Blob([\"ab\"]).stream()",
        "new Response(\"ab\").body",
        "new Response(\"ab\").clone().body",
    ] {
        let src = format!(
            "function mk(): any {{ return {stream}; }}\nasync function f() {{\n  const r = await mk().values().next();\n  console.log(r.value);\n}}\nf();\n"
        );
        assert_ne!(kinds(&src, "value") & K::OBJECTS, 0, "{stream}");
    }
    let src = "async function f() {\n  const s: any = new ReadableStream({ start(c) { c.enqueue([1]); c.close(); } });\n\
               s.mark = \"m\";\n  const b: any = new Response(s).body;\n  console.log(b.mark);\n\
               const r = await b.values().next();\n  console.log(r.value);\n}\nf();\n";
    assert_ne!(kinds(src, "mark") & K::STRING, 0);
    assert_ne!(kinds(src, "value") & K::ARRAY, 0);
    // The read `r.body` of a Response the HIR knows, which it folds.
    let src = "async function f() {\n  const r = new Response(\"ab\");\n  const s: any = r.body;\n\
               const x = await s.getReader().read();\n  console.log(x.value);\n}\nf();\n";
    assert_ne!(kinds(src, "value") & K::OBJECTS, 0);
    let src = "const s: any = new ReadableStream({ start(c) { c.close(); } });\ns.mark = \"m\";\n\
               const r = new Response(s);\nconst b: any = r.body;\nconsole.log(b.mark);\n";
    assert_ne!(kinds(src, "mark") & K::STRING, 0);
}

/// The disposability check at a `using` declaration returns undefined. No
/// object has a method of its name, and a call without a callee would claim
/// that it never returns.
#[test]
fn the_check_of_a_using_declaration_returns_undefined() {
    let src = "class R { [Symbol.dispose]() {} }\nconst make = () => new R();\n(() => { using x = make(); })();\n";
    assert_eq!(kinds(src, "__perry_using_check__()"), K::UNDEFINED);
}

/// A class constructor inherits `call`, `apply`, `bind` and `toString` from
/// `%Function.prototype%` (ECMA-262 15.7.14, 20.2.3); an own static of that
/// name is found before it.
#[test]
fn a_class_value_holds_the_methods_of_function_prototype() {
    for class in [
        "class K {}",
        "class K { static s() { return 1; } }",
        "class P { static s() { return 1; } }\nclass K extends P {}",
        "const K: any = class { m() { return 1; } };",
        "function mk(k: number) { return class { static n = k; }; }\nconst K: any = mk(1);",
    ] {
        for key in ["call", "apply", "bind", "toString"] {
            let src = format!("{class}\nconst v: any = (K as any).{key};\nconsole.log(v);\n");
            assert_eq!(kinds(&src, key), K::FUNCTION, "{src}");
        }
        let src = format!("{class}\nconst v: any = (K as any).nope;\nconsole.log(v);\n");
        assert_eq!(kinds(&src, "nope"), K::UNDEFINED, "{src}");
    }
    // Past a builtin parent the claim holds the function, and `undefined` too.
    for class in ["class K extends Map {}", "class K extends Error {}"] {
        for key in ["call", "apply", "bind", "toString"] {
            let src = format!("{class}\nconst v: any = (K as any).{key};\nconsole.log(v);\n");
            let k = kinds(&src, key);
            assert_eq!(k & !K::UNDEFINED, K::FUNCTION, "{k:#x} {src}");
        }
    }
    let own = "class K { static call = 5; }\nconst v: any = (K as any).call;\nconsole.log(v);\n";
    assert_ne!(kinds(own, "call") & K::NUMBER, 0);
}

/// A read of an inherited key on a function takes the value the realm declares
/// on the chain the function's kind is born on (ECMA-262 20.2.3, 27.7.3,
/// 27.3.3, 27.4.3), `undefined` where no link declares it.
#[test]
fn a_function_reads_what_its_chain_declares() {
    let read = |f: &str, key: &str| {
        let src = format!("{f}\nconst v: any = (f as any)[{key}];\nconsole.log(v);\n");
        (kinds(&src, "[]"), src)
    };
    for f in [
        "function f() {}",
        "const f = () => 1;",
        "class f {}",
        "class p {}\nclass f extends p {}",
    ] {
        for (key, want) in [
            ("Symbol.hasInstance", K::FUNCTION),
            ("Symbol.toStringTag", K::UNDEFINED),
            ("Symbol.iterator", K::UNDEFINED),
        ] {
            let (k, src) = read(f, key);
            assert_eq!(k, want, "{src}");
        }
    }
    for f in [
        "async function f() {}",
        "function* f() {}",
        "async function* f() {}",
    ] {
        // The link to the kind's prototype may be read as absent as well.
        for (key, want) in [
            ("Symbol.hasInstance", K::FUNCTION),
            ("Symbol.toStringTag", K::STRING),
        ] {
            let (k, src) = read(f, key);
            assert!(
                k & want == want && k & !(want | K::UNDEFINED) == 0,
                "{k:#x} {src}"
            );
        }
        let (k, src) = read(f, "Symbol.iterator");
        assert_eq!(k, K::UNDEFINED, "{src}");
    }
}

/// `for await` reads `value` of each step's result. The result of a step
/// that resumes after an `await` arrives through the runtime's own run of
/// the step closure (`Model::step_calls`), in every copy of a body too: the
/// copy's run was refused as a call of the generator object
/// (R-GEN-NOT-CALLABLE), and the read was claimed always `undefined`.
#[test]
fn an_awaited_step_result_is_not_only_undefined() {
    let programs = [
        (
            "an async generator",
            "async function* s(): any { yield new Uint8Array([5, 44]); }\n\
             async function main() { for await (const m of s()) console.log(m.indexOf(44)); }\nmain();",
        ),
        (
            "two generators of one function",
            "async function* s(x: any): any { await null; yield x; yield [x]; }\n\
             async function main() { for await (const m of s(1)) console.log(m);\n\
             for await (const m of s(\"two\")) console.log(m); }\nmain();",
        ),
        (
            "an async generator method",
            "class C { k = \"k\"; async *s(): any { yield this.k; yield 2; } }\n\
             async function main() { for await (const m of new C().s()) console.log(m); }\nmain();",
        ),
        (
            "yield* into an async generator",
            "async function* a(x: any): any { const v: any = yield x; return \"r\" + v; }\n\
             async function* s(x: any): any { console.log(yield* a(x)); }\n\
             async function main() { for await (const m of s(1)) console.log(m);\n\
             for await (const m of s(\"z\")) console.log(m); }\nmain();",
        ),
    ];
    let wrong: Vec<&str> = programs
        .iter()
        .filter(|(_, src)| {
            claims(src, None, false)
                .iter()
                .any(|(key, kinds)| key == "value" && *kinds == K::UNDEFINED)
        })
        .map(|(name, _)| *name)
        .collect();
    assert!(wrong.is_empty(), "claimed always undefined: {wrong:?}");
}
