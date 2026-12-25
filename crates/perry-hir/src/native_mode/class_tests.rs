use super::lower_tests::{hir, lower, refuses, text};
use super::{interface, ir::Machine};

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
        .find(|function| function.name == "f");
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
        .find(|function| function.name == "A.constructor")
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
fn an_object_does_not_leave_its_file_yet() {
    let taken = hir(&format!("{ITEM}export function f(item: Item): void {{}}"));
    let error = interface(&taken, &|name| name.to_string()).expect_err("an object");
    assert!(
        error
            .to_string()
            .contains("cannot take or return an object yet"),
        "{error}"
    );
    let exported = hir("export class A { x: u32 = 0 }");
    let error = interface(&exported, &|name| name.to_string()).expect_err("a class");
    assert!(
        error
            .to_string()
            .contains("cannot export the class `A` yet"),
        "{error}"
    );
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
