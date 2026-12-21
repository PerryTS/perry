//! Rule GEN-PROTO-OF: [[GetPrototypeOf]] of a generator object (its step
//! closure) is what its generator function's `prototype` holds when that is
//! an Object, else the realm's `%GeneratorPrototype%` /
//! `%AsyncGeneratorPrototype%` (OrdinaryCreateFromConstructor, ECMA-262
//! 27.5.3.1, 27.6.3.2; GetPrototypeFromConstructor 10.1.14). The
//! OrdinaryHasInstance walk (7.3.22) of a generator object and
//! `Object.getPrototypeOf` of one make no ⊤. workbench.js:436262
//! `this.userConfiguration.value instanceof FileServiceBasedConfiguration`.
use super::*;

pub(super) fn first_tops(src: &str) -> Vec<String> {
    let ast = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let mut hir = perry_hir::lower_module(&ast, "t", "t.ts").expect("lowers");
    perry_transform::transform_generators(&mut hir);
    let mut cfg = FactsConfig::default();
    cfg.max_work.get_or_insert(50_000_000);
    crate::topstop::capture_on();
    let _ = compute(&[("t.ts".to_string(), &hir)], &cfg);
    crate::topstop::take_captured()
}

fn assert_no_top(src: &str) {
    let blocks = first_tops(src);
    assert!(blocks.is_empty(), "{}", blocks.join("\n"));
}

#[test]
fn instanceof_walks_a_generator_object_without_top() {
    assert_no_top(
        "function* g() { yield 1; }\n\
         class F {}\n\
         const v: any = process.argv.length > 9 ? g() : new F();\n\
         console.log(v instanceof F);\n",
    );
}

#[test]
fn instanceof_walks_an_async_generator_object_without_top() {
    assert_no_top(
        "async function* g() { yield 1; }\n\
         class F {}\n\
         const v: any = process.argv.length > 9 ? g() : new F();\n\
         console.log(v instanceof F);\n",
    );
}

#[test]
fn instanceof_walks_a_generator_method_object_without_top() {
    assert_no_top(
        "class S { a = [1]; *[Symbol.iterator]() { yield* this.a; } }\n\
         class F {}\n\
         const v: any = process.argv.length > 9 ? new S()[Symbol.iterator]() : new F();\n\
         console.log(v instanceof F);\n",
    );
}

#[test]
fn get_prototype_of_a_generator_object_after_a_prototype_store_makes_no_top() {
    assert_no_top(
        "function* g() { yield 1; }\n\
         (g as any).prototype = { tag: 1 };\n\
         const p: any = Object.getPrototypeOf(g());\n\
         console.log(p === (g as any).prototype, p.tag);\n",
    );
}
