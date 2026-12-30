//! Executable semantics for the `ReadonlySet.has` branded fast path.
//! Native Sets bypass generic dispatch, while TypeScript's structural values
//! and Set subclasses retain ordinary JavaScript method lookup.

#[path = "support/program.rs"]
mod program;
use program::compile_and_run;

#[test]
fn native_structural_and_subclass_receivers_keep_has_semantics() {
    let stdout = compile_and_run(
        tempfile::tempdir().expect("tempdir").path(),
        &["--no-cache"],
        r#"
class Holder {
  constructor(public readonly values: ReadonlySet<number>) {}
  contains(value: number): boolean {
    return this.values.has(value);
  }
}

function nullableContains(holder: Holder | undefined, value: number): boolean {
  return holder.values.has(value);
}

const native = new Holder(new Set([2, 4, 6]));
console.log("native", native.contains(4), native.contains(5));

let customCalls = 0;
const structural = {
  has(value: number) {
    customCalls++;
    return value === 7;
  },
} as unknown as ReadonlySet<number>;
const custom = new Holder(structural);
console.log("structural", custom.contains(7), custom.contains(8), customCalls);
console.log("nullable", nullableContains(custom, 7), customCalls);

let nullishRejected = false;
try {
  nullableContains(undefined, 7);
} catch (_error) {
  nullishRejected = true;
}
console.log("nullish", nullishRejected);

class OddSet extends Set<number> {
  override has(value: number): boolean {
    return value === 99;
  }
}
const subclass = new Holder(new OddSet([1, 3]));
console.log("subclass", subclass.contains(99), subclass.contains(1));
"#,
    );

    assert_eq!(
        stdout,
        "native true false\n\
         structural true false 2\n\
         nullable true 3\n\
         nullish true\n\
         subclass true false\n"
    );
}

#[test]
fn own_accessor_and_custom_prototype_methods_are_observable() {
    let stdout = compile_and_run(
        tempfile::tempdir().expect("tempdir").path(),
        &["--no-cache"],
        r#"
class Holder {
  constructor(public readonly values: ReadonlySet<number>) {}
  call(key: number) { return this.values.has(key); }
}
const own = new Set([1]);
const original = Set.prototype.has;
let reads = 0;
Object.defineProperty(own, "has", {get() { reads++; return original; }});
console.log("own", new Holder(own).call(1), reads);
const custom = new Set([1]);
Object.setPrototypeOf(custom, {has(key: number) { return true; }});
console.log("prototype", new Holder(custom).call(99));
let rejected = false;
const broken = new Set([1]);
Object.defineProperty(broken, "has", {value: 3});
try { new Holder(broken).call(1); } catch (_) { rejected = true; }
console.log("noncallable", rejected);
"#,
    );
    assert_eq!(stdout, "own true 1\nprototype true\nnoncallable true\n");
}
