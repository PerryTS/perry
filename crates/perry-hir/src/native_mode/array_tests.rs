use super::lower_tests::{lower, lower_files, refuses, text};

const SLOT: &str = "class Slot { key: u64 = 0n; off: u32 = 0; len: u32 = 0 }\n";

fn slots(body: &str) -> String {
    text(&format!("{SLOT}{body}"))
}

#[test]
fn an_element_is_one_load_or_store() {
    let text = text(
        "export function f(a: Uint8Array, b: Uint32Array, c: BigUint64Array, d: Float32Array, i: u32): void {
           a[i] = b[i + 1]; b[i]++; b[i] += 2; a[i] ^= 7
           c[i] += 1n; c[i]--; d[i] = b[i]; d[i] *= 0.5
         }",
    );
    assert!(!text.contains("ToInt32"), "{text}");
    assert!(!text.contains("I128"), "{text}");
    assert!(!text.contains("Call("), "{text}");
}

#[test]
fn a_stored_number_wraps_as_in_a_typed_array() {
    let text = text("export function f(a: Uint8Array, x: number): void { a[0] = x }");
    assert!(text.contains("ToInt32"), "{text}");
}

#[test]
fn a_loop_over_an_array_counts_in_an_integer() {
    let text = slots(
        "export function f(a: Uint32Array): number {
           let sum = 0
           for (const x of a) sum += x
           for (let i = 0; i < a.length; i++) sum += a[i]
           const slots = alloc(Slot, 3)
           for (const slot of slots) sum += slot.len
           free(slots)
           return sum
         }",
    );
    assert!(!text.contains("FpToUi"), "{text}");
}

#[test]
fn using_frees_on_every_way_out() {
    let body = "export function f(n: u32): u32 {
           using all = alloc(u32, n)
           outer: for (let i = 0; i < n; i++) {
             using a = arena(64), b = alloc(u8, 2)
             if (i === 1) continue
             if (i === 2) break outer
             if (i === 3) return all[0]
           }
           return 1
         }";
    let text = text(body);
    // `continue`, `break`, the end of the body: two each; the inner `return`:
    // three; the outer one: one.
    assert_eq!(text.matches("Free").count(), 10, "{text}");
}

#[test]
fn a_labeled_for_of_loop_continues() {
    text(
        "export function f(a: Uint8Array, b: Uint8Array): u32 {
           let n: u32 = 0
           outer: for (const x of a) { for (const y of b) { if (x === y) continue outer }; n++ }
           return n
         }",
    );
}

#[test]
fn an_array_can_be_null_a_field_and_a_variable() {
    let module = lower(
        "let table: Uint32Array | null = null
         class Pool { data: Uint32Array; next: Pool | null = null; used: u8 = 0
           constructor(n: u32) { this.data = alloc(u32, n) }
           get size(): u32 { return this.data.length }
         }
         export function open(n: u32): Pool { table = alloc(u32, n); return new Pool(n) }
         export function sum(pool: Pool): number { return pool.data[1] + pool.size + table![2] }
         export function has(): boolean { return table !== null }",
    );
    let pool = &module.structs[0];
    assert_eq!((pool.size, pool.align), (32, 8));
    assert_eq!(pool.fields[1].offset, 16);
}

#[test]
fn addresses_are_integers() {
    let text = slots(
        "export function f(slot: Slot): u64 { return addressOf(slot) | 1n }
         export function g(at: u64): u32 { return fromAddress(Slot, at & ~1n).len }
         export function h(at: u64): u32 { return fromAddress(u8, at + 4n, 5)[2] }",
    );
    assert!(
        text.contains("PtrToInt") && text.contains("IntToPtr"),
        "{text}"
    );
}

#[test]
fn a_known_range_needs_no_check() {
    let checks = |body: &str| text(body).matches("Require").count();
    assert_eq!(checks("export function f(x: u8): u32 { return u32(x) }"), 0);
    assert_eq!(checks("export function f(x: u32): u8 { return u8(x) }"), 1);
    assert_eq!(
        checks("export function f(x: u64): u32 { return u32(x) }"),
        1
    );
    assert_eq!(
        checks("export function f(x: number): u32 { return u32(x) }"),
        1
    );
    assert_eq!(
        checks("export function f(x: u32): u64 { return u64(x) }"),
        0
    );
}

#[test]
fn only_a_struct_that_starts_as_zeros_skips_its_constructor() {
    let calls = |class: &str| {
        text(&format!(
            "{class}\nexport function f(n: u32): void {{ free(alloc(A, n)) }}"
        ))
        .split("is_exported: true")
        .nth(1)
        .unwrap_or_default()
        .split("is_exported")
        .next()
        .unwrap_or_default()
        .matches("Function(")
        .count()
    };
    assert_eq!(
        calls("class A { x: u32 = 0; next: A | null = null; y: u64 = 0n }"),
        0
    );
    assert_eq!(calls("class A { x: u32 = 1 }"), 1);
    assert_eq!(calls("class A { x: number = -0 }"), 1);
    assert_eq!(calls("class A { x: u32; constructor() { this.x = 4 } }"), 1);
}

#[test]
fn array_methods_work_on_the_same_memory() {
    text(
        "export function f(a: Uint32Array, b: Uint32Array, i: u32, j: i32): u32 {
           a.fill(7); a.fill(1, i); a.fill(1, 2, i)
           a.set(b); a.set(b.subarray(1, i), i); a.copyWithin(1, 0, 5)
           return a.subarray(j).length + a.subarray(-2, -1).length + a.byteLength
         }",
    );
}

#[test]
fn a_position_that_is_zero_keeps_what_it_does() {
    let stores = |body: &str| {
        let text = text(&format!(
            "export function f(a: Uint8Array, b: Uint8Array): number {{ {body} }}"
        ));
        text.matches("Store(").count()
    };
    for (call, count) in [
        ("a.fill(1, (b[0] = 0))", 2),
        ("a.fill(1, 2, (b[0] = 0) | 0)", 2),
        ("a.fill(1, (b[0] = 0), (b[1]++ & 0))", 3),
        ("a.copyWithin((b[0] = 0), 1)", 1),
        ("a.copyWithin(1, (b[0] = 0))", 1),
        ("a.copyWithin(1, (b[0] = 0), (b[1] = b[0]) & 0)", 2),
    ] {
        assert_eq!(stores(&format!("{call}; return 0")), count, "{call}");
    }
    for (call, count) in [
        ("a.subarray((b[0] = 0))", 1),
        ("a.subarray(1, (b[0] = 0))", 1),
        ("a.subarray((b[0] = 0) | 0, (b[1]++ & 0) + 2)", 2),
    ] {
        assert_eq!(stores(&format!("return {call}.length")), count, "{call}");
    }
    // A zero that does nothing is no instruction.
    let plain = text(
        "export function f(a: Uint8Array): number {
           a.fill(1, 0); a.copyWithin(0, 1)
           return a.subarray(0).length
         }",
    );
    assert!(!plain.contains("Do(Int"), "{plain}");
}

#[test]
fn what_native_arrays_cannot_do_is_refused() {
    let with = |body: &str, needle| refuses(&format!("{SLOT}{body}"), needle);
    with(
        "export function f(): void { const s = alloc(Slot, 1); s[0] = new Slot() }",
        "stay in place",
    );
    with(
        "export function f(a: Uint8Array, b: Uint8Array): boolean { return a === b }",
        "compared with `null`",
    );
    with(
        "export function f(a: Uint8Array, b: Uint32Array): void { a.set(b) }",
        "same type",
    );
    with(
        "export function f(a: Uint8Array): void { using b = a.subarray(1) }",
        "`using` takes",
    );
    with(
        "export function f(a: Uint8Array): void { using b = new Slot() }",
        "`using` takes",
    );
    with(
        "class B { x: u32; constructor(x: u32) { this.x = x } }
         export function f(): void { free(alloc(B, 2)) }",
        "without arguments",
    );
    with(
        "export function f(a: Uint8Array): u32 { return a.slice(1).length }",
        "no method `slice`",
    );
    with(
        "export function f(a: Uint8Array, x: number): u32 { return a.subarray(x).length }",
        "may not be whole",
    );
}

#[test]
fn an_index_from_row_and_column_needs_no_double() {
    let text = text(
        "export function f(a: Float64Array, n: u32, i: u32, j: u32, k: u32): number {
           const at: u32 = (k * n + i) * n + j
           return a[i * n + j] + a[at] + a[(k * n + i) * n + j - 1] + a[a.length * i + (j & 7)]
         }",
    );
    assert!(!text.contains("UiToFp") && !text.contains("FMul"), "{text}");
}

#[test]
fn halves_that_add_up_to_an_index_stay_halves() {
    let text = text(
        "export function f(a: Uint8Array, i: u32, j: u32): number { return a[i / 2 + j / 2] }",
    );
    assert!(text.contains("FAdd"), "{text}");
}

#[test]
fn the_index_of_a_compound_assignment_needs_no_double() {
    let text = text(
        "export function f(a: Int32Array, n: u32, i: u32, j: u32): void { a[i * n + j] += 1; a[i * n + j]++ }",
    );
    assert!(!text.contains("UiToFp") && !text.contains("FMul"), "{text}");
}

#[test]
fn a_loop_up_to_a_product_needs_no_double() {
    let text = text(
        "export function f(n: u32, m: u32): number { let s: u32 = 0; for (let i = 0; i < n * m; i++) s ^= i; return s }",
    );
    assert!(!text.contains("FMul"), "{text}");
}

#[test]
fn two_products_are_compared_as_rounded() {
    let text = text("export function f(n: u32, m: u32): boolean { return n * n < m * m }");
    assert!(text.contains("FLt"), "{text}");
}

#[test]
fn an_atomic_operation_is_one_access_of_the_element_type() {
    let text = text(
        "export function f(a: Uint8Array, b: Int16Array, c: Uint32Array, i: u32, x: number): number {
           Atomics.store(a, i, x)
           return Atomics.load(a, i) + Atomics.add(b, i, x) + Atomics.sub(c, i, 1) + Atomics.and(a, i, 3)
             + Atomics.or(b, i, 4) + Atomics.xor(c, i, x) + Atomics.exchange(a, 0, 1)
             + Atomics.compareExchange(c, i, x, 2)
         }
         export function g(d: BigUint64Array, e: BigInt64Array, i: u32, y: u64): u64 {
           Atomics.store(d, i, y * y)
           Atomics.add(e, i, 1n)
           return Atomics.exchange(e, i, 5n) > 0n ? Atomics.compareExchange(d, i, y, 1n) : Atomics.load(d, i)
         }",
    );
    for access in [
        "Store, U8",
        "Load, U8",
        "Add, I16",
        "Sub, U32",
        "And, U8",
        "Or, I16",
        "Xor, U32",
        "Exchange, U8",
        "CompareExchange, U32",
        "Store, U64",
        "Add, I64",
        "Exchange, I64",
        "CompareExchange, U64",
        "Load, U64",
    ] {
        assert!(
            text.contains(&format!("Atomic({access},")),
            "{access}: {text}"
        );
    }
    for other in ["Call(", "Load(", "Store(", "I128"] {
        assert!(!text.contains(other), "{other}: {text}");
    }
}

#[test]
fn an_atomic_store_gives_the_number_it_got() {
    let whole =
        text("export function f(a: Uint8Array, x: i32): number { return Atomics.store(a, 0, x) }");
    assert!(!whole.contains("Intrinsic"), "{whole}");
    let any = text(
        "export function f(a: Uint8Array, x: number): number { return Atomics.store(a, 0, x) }",
    );
    assert!(
        any.contains("Intrinsic(Trunc") && any.contains("ToInt32"),
        "{any}"
    );
    let unused =
        text("export function f(a: Uint8Array, x: number): void { Atomics.store(a, 0, x) }");
    assert!(!unused.contains("Intrinsic(Trunc"), "{unused}");
}

#[test]
fn what_atomics_cannot_do_in_native_code_is_refused() {
    let with = |body: &str, needle: &str| refuses(&format!("{SLOT}{body}"), needle);
    let integers = "works on an array of integers such as `Uint32Array`, not on";
    with(
        "export function f(a: Float64Array): number { return Atomics.load(a, 0) }",
        &format!("`Atomics.load` {integers} `Float64Array`"),
    );
    with(
        "export function f(a: Float32Array): void { Atomics.add(a, 0, 1) }",
        &format!("`Atomics.add` {integers} `Float32Array`"),
    );
    with(
        "export function f(): void { const s = alloc(Slot, 1); Atomics.store(s, 0, 1) }",
        &format!("`Atomics.store` {integers} `Structs<Slot>`"),
    );
    with(
        "export function f(x: u32): number { return Atomics.load(x, 0) }",
        "has no elements",
    );
    with(
        "export function f(a: Uint8Array): number { return Atomics.add(a, 0) }",
        "`Atomics.add` takes 3 arguments, not 2",
    );
    with(
        "export function f(a: Uint8Array, x: u64): number { return Atomics.add(a, 0, x) }",
        "cannot be used as a",
    );
    for call in [
        "Atomics.wait(a, 0, 0)",
        "Atomics.notify(a, 0, 1)",
        "Atomics.waitAsync(a, 0, 0)",
        "Atomics.isLockFree(4)",
        "Atomics.pause()",
    ] {
        let name = call.split('(').next().unwrap_or_default();
        with(
            &format!("export function f(a: Int32Array): void {{ {call} }}"),
            &format!("`{name}` is not yet in native files"),
        );
    }
}

/// `a[i + 1]` is the address of `a[i]` and one more, in 64 bits: LLVM then
/// sees that the two are neighbours.
#[test]
fn a_constant_in_an_index_is_the_last_step() {
    let wide = |cast: &str| format!("Cast({cast}, I64, Local(1, I32))");
    for (index, op, nuw, from) in [
        ("i + 1", "Add", true, wide("ZExt")),
        ("i - 2", "Sub", false, wide("ZExt")),
        ("s + 1", "Add", false, wide("SExt").replace("(1,", "(2,")),
        ("s - 1", "Sub", false, wide("SExt").replace("(1,", "(2,")),
    ] {
        let text = text(&format!(
            "export function f(a: Uint8Array, i: u32, s: i32): u32 {{ return a[{index}] }}"
        ));
        let sum = format!(
            "Binary {{ op: {op}, ty: I64, nuw: {nuw}, nsw: true, left: {from}, right: Int(I64,"
        );
        assert!(text.contains(&sum), "{index}\n{sum}\n{text}");
    }
}

/// `(i + 1) >>> 0` can be 0, which is not the place after `i`.
#[test]
fn an_index_that_is_cut_to_32_bits_stays_so() {
    let text = text("export function f(a: Uint8Array, i: u32): u32 { return a[(i + 1) >>> 0] }");
    assert!(text.contains("Cast(ZExt, I64, Cast(Trunc, I32,"), "{text}");
}

#[test]
fn an_index_does_not_mix_bigints_and_numbers() {
    let source = "export function f(a: Uint8Array, i: u64): u32 { return a[INDEX] }";
    let error = |index: &str| {
        let source = source.replace("INDEX", index);
        let (_, error) = lower_files(&[("a.ts", &source)]).expect_err(index);
        error.to_string()
    };
    assert_eq!(error("i + 1"), error("i * 1"));
}

/// The bytes of a number stay one expression, which the code generator reads
/// with one load. Only a shift that needs a test keeps its operands apart.
#[test]
fn a_bigint_shift_by_a_constant_needs_no_local() {
    let sets = |count: &str| {
        text(&format!(
            "export function f(a: Uint8Array, i: u32, n: u64): u64 {{
               return (BigInt(a[i]) << {count}) | BigInt(a[i + 1])
             }}
             export function g(a: Uint8Array, i: u32, n: u64): u32 {{
               const x: u64 = BigInt.asUintN(64, BigInt(a[i]) << {count})
               return Number((x >> 3n) & 7n)
             }}"
        ))
        .matches("After(")
        .count()
    };
    assert_eq!(sets("56n"), 0);
    assert_ne!(sets("(n & 127n)"), 0);
}
