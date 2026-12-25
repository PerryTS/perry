use super::ir::Machine;
use super::lower_tests::{hir, lower, lower_files, refuses, text};
use super::{call_native_object, native_module, SourceFile};

const ITEM: &str = "class Item {
    value: u64 = 0n
    count: u32 = 0
    small: u8 = 0
    isUsed: boolean = false
    #secret: number = 0.5
    next: Item | null = null
    bump(by: u32): u32 { this.count += by; return this.count }
    get double(): u32 { return this.count * 2 }
    set double(x: u32) { this.count = x / 2 }
    get wide(): u64 { return this.value }
    secret(): number { return this.#read() }
    #read(): number { return this.#secret }
    static make(count: u32): Item { const item = new Item(); item.count = count; return item }
  }\n";

fn body(code: &str) -> String {
    let module = lower(&format!("{ITEM}export function f(item: Item): {code}"));
    let function = module
        .functions
        .iter()
        .find(|function| function.symbol == "a.ts:f");
    format!("{:?}", function.expect("the function").body)
}

#[test]
fn a_field_is_one_memory_access() {
    let text = body("u32 { return item.count }");
    assert_eq!(text.matches("Load").count(), 1, "{text}");
    assert!(!text.contains("Call"), "{text}");
    let text = body("void { item.count = 3; item.next = item; item.isUsed = true }");
    assert_eq!(text.matches("Store").count(), 3, "{text}");
    assert!(!text.contains("Load") && !text.contains("Call"), "{text}");
}

#[test]
fn an_integer_field_needs_no_double() {
    let text = body(
        "u32 { item.count++; item.count -= 2; item.small += 1; return item.count & item.small }",
    );
    assert!(!text.contains("F64"), "{text}");
}

#[test]
fn a_bigint_field_is_a_bigint_wherever_it_is_read() {
    body("u64 { return item.value + 1n }");
    body("u64 { return item.next!.value * item.wide }");
    body("u64 { return (item.next ?? item).value + 1n }");
    body("u64 { return Item.make(1).value + new Item().value }");
    body("u64 { item.value++; return (item.value = 4n) + 1n }");
}

#[test]
fn members_are_direct_calls() {
    let text = body("number { item.double = item.double + item.bump(2); return item.secret() }");
    assert_eq!(text.matches("Call(Function(").count(), 4, "{text}");
}

#[test]
fn new_allocates_and_free_releases() {
    let text = body("void { const other = new Item(); free(other); free(item) }");
    assert_eq!(text.matches("New(").count(), 1, "{text}");
    assert_eq!(text.matches("Call(Free").count(), 2, "{text}");
}

#[test]
fn a_constructor_sets_every_field_first() {
    let module = lower(
        "class A { x: u32; y: u32 = 7; constructor(x: u32) { this.x = x } }
         export function f(): u32 { return new A(3).x }",
    );
    let constructor = module
        .functions
        .iter()
        .find(|function| function.symbol == "a.ts:A.constructor")
        .expect("a constructor");
    assert_eq!(constructor.params.len(), 2);
    let text = format!("{:?}", constructor.body);
    assert_eq!(text.matches("Store").count(), 3, "{text}");
}

#[test]
fn an_object_is_compared_as_an_address() {
    for test in [
        "item.next === null",
        "null !== item.next",
        "item.next == null",
        "item.next === item",
        "!item.next",
        "item.next ? true : false",
    ] {
        let text = body(&format!("boolean {{ return {test} }}"));
        assert!(text.contains("Compare("), "{text}");
        assert!(!text.contains("Cast"), "{text}");
    }
}

#[test]
fn a_variable_can_hold_an_object() {
    let module = lower(&format!(
        "{ITEM}let head: Item | null = null
        export function f(item: Item): u32 {{
          let p: Item | null = item, last = item
          let n: u32 = 0
          while (p !== null) {{ n++; last = p; p = p.next }}
          head = last
          return n
        }}"
    ));
    assert_eq!(module.globals[0].ty.machine(), Machine::Ptr);
}

#[test]
fn refuses_what_an_object_cannot_do() {
    let refuses = |code: &str, needle: &str| {
        refuses(
            &format!("{ITEM}class Other {{ x: u32 = 0 }}\nexport function f(item: Item): {code}"),
            needle,
        );
    };
    refuses(
        "u32 { return item.missing }",
        "`Item` has no field or getter `missing`",
    );
    refuses(
        "void { item.missing = 1 }",
        "`Item` has no field or setter `missing`",
    );
    refuses("void { item.missing() }", "`Item` has no method `missing`");
    refuses(
        "void { item.next = new Other() }",
        "a `Other` cannot be used as a `Item`",
    );
    refuses(
        "boolean { return item < item }",
        "can only be compared with `===` and `!==`",
    );
    refuses(
        "u32 { return item.count + item }",
        "cannot be used as a number",
    );
    refuses("u32 { return item.count.x }", "a number has no properties");
    refuses("void { item.bump() }", "takes 1 arguments, not 0");
    refuses("void { free(item.count) }", "`free` takes an object");
}

#[test]
fn native_files_share_classes() {
    // `list.ts` never names `Item`, and the two classes name each other.
    let module = lower_files(&[
        (
            "item.ts",
            "import { type List } from \"./list.ts\"
            export class Item { value: u64 = 1n; owner: List | null = null
              get twice(): u64 { return this.value * 2n } }
            export function make(): Item { return new Item() }",
        ),
        (
            "list.ts",
            "import { make, Item as Entry } from \"./item.ts\"
            export class List { first: Entry | null = null; other: Other | null = null }
            class Other { x: u32 = 0 }
            export function f(list: List): u64 {
              const item = make()
              item.owner = list
              list.first = item
              return item.twice + item.owner.first.value
            }",
        ),
    ])
    .expect("both files are native");
    let names: Vec<&str> = module
        .structs
        .iter()
        .map(|class| class.name.as_str())
        .collect();
    assert_eq!(names, ["Item", "List", "Other"]);
}

#[test]
fn classes_of_the_same_name_in_two_files_differ() {
    let files = [
        (
            "a.ts",
            "import { make } from \"./b.ts\"
            class Item { x: u32 = 0 }
            export function f(): u32 { const item: Item = make(); return item.x }",
        ),
        (
            "b.ts",
            "class Item { y: u64 = 0n }\nexport function make(): Item { return new Item() }",
        ),
    ];
    let (file, error) = lower_files(&files).expect_err("two classes");
    assert_eq!(file, 0);
    assert!(
        error
            .to_string()
            .contains("a `Item` cannot be used as a `Item`"),
        "{error}"
    );
}

#[test]
fn regular_code_sees_a_class_only_as_a_type() {
    let mut module = hir(&format!(
        "import {{ type Other, LIMIT, twice }} from \"./b.ts\"\nexport {ITEM}
        export function f(item: Item): void {{}}
        export function g(): Item | null {{ return null }}
        export function h(other: Other): void {{}}
        export const DOUBLE = LIMIT * 2
        export function plain(x: u32): u32 {{ return twice(x) }}"
    ));
    call_native_object(&mut module, &|name| name.to_string()).expect("native functions");
    assert_eq!(module.functions.len(), 4);
    assert!(module.classes.is_empty());
    assert_eq!(module.type_exports.len(), 1, "{:?}", module.type_exports);
    assert_eq!(module.exports.len(), 5, "{:?}", module.exports);
    let [import] = module.imports.as_slice() else {
        panic!("{:?}", module.imports);
    };
    assert_eq!(import.source, "./b.ts");
    assert_eq!(import.specifiers.len(), 1, "{:?}", import.specifiers);
}

#[test]
fn a_condition_on_an_object_is_no_number_test() {
    let text = text(
        "class A { x: u32 = 0 }
        export function f(a: A | null): u32 { if (a) return a.x; return 0 }",
    );
    assert!(
        text.contains("Null") && !text.contains("FNonZero"),
        "{text}"
    );
}

#[test]
fn an_entry_names_the_class_and_its_file() {
    use super::ir::Scalar;
    use super::{entries, EntryType};
    let first = native_module(&hir("import { type B as Other } from \"./b.ts\"
        class A { x: u32 = 0 }
        function inner(a: A): void {}
        export function f(a: A, b: Other | null, n: u32): Other { return new Other() }"));
    let none = native_module(&hir("export const N = 1"));
    let second = native_module(&hir(
        "export class B { y: u32 = 0 }\nexport function g(): B | null { return null }",
    ));
    let source = |module, imports| SourceFile {
        module,
        symbol: Box::new(str::to_string),
        imports,
        place: None,
    };
    let file_of = |import: &crate::Import| (import.source == "./b.ts").then_some(2);
    let sources = [
        source(&first, first.imports.iter().map(file_of).collect()),
        source(&none, vec![None; none.imports.len()]),
        source(&second, vec![None; second.imports.len()]),
    ];
    let entries = entries(&sources).expect("entries");
    let object = |file, class: &str, nullable| EntryType::Object {
        file,
        class: class.to_string(),
        nullable,
    };
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].symbol, "f");
    assert_eq!(
        entries[0].params,
        [
            object(0, "A", false),
            object(2, "B", true),
            EntryType::Scalar(Scalar::U32)
        ]
    );
    assert_eq!(entries[0].result, Some(object(2, "B", false)));
    assert_eq!(entries[1].result, Some(object(2, "B", true)));
}
