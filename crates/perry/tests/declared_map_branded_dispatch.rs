//! Executable semantics for guarded `Map.get` / `ReadonlyMap.get` dispatch.
//! Native Maps bypass generic method lookup while structural values and Map
//! subclasses retain ordinary JavaScript behavior.

#[path = "support/program.rs"]
mod program;
use program::compile_and_run;

#[test]
fn native_structural_subclass_and_nullish_receivers_keep_get_semantics() {
    let stdout = compile_and_run(
        tempfile::tempdir().expect("tempdir").path(),
        &["--no-cache"],
        r#"
interface Context {
  values: ReadonlyMap<number, string>;
}

class Holder {
  constructor(public readonly ctx: Context) {}
  lookup(key: number): string | undefined {
    return this.ctx.values.get(key);
  }
}

const native = new Holder({ values: new Map([[2, "two"]]) });
console.log("native", native.lookup(2), native.lookup(3));

let customCalls = 0;
const structural = {
  get(key: number) {
    customCalls++;
    return key === 7 ? "seven" : undefined;
  },
} as unknown as ReadonlyMap<number, string>;
const custom = new Holder({ values: structural });
console.log("structural", custom.lookup(7), custom.lookup(8), customCalls);

class OddMap extends Map<number, string> {
  override get(key: number): string | undefined {
    return key === 99 ? "override" : undefined;
  }
}
const subclass = new Holder({ values: new OddMap([[1, "one"]]) });
console.log("subclass", subclass.lookup(99), subclass.lookup(1));

let nullishRejected = false;
try {
  new Holder({ values: undefined as unknown as ReadonlyMap<number, string> }).lookup(1);
} catch (_error) {
  nullishRejected = true;
}
console.log("nullish", nullishRejected);
"#,
    );

    assert_eq!(
        stdout,
        "native two undefined\n\
         structural seven undefined 2\n\
         subclass override undefined\n\
         nullish true\n"
    );
}

#[test]
fn own_accessor_and_custom_prototype_methods_are_observable() {
    let stdout = compile_and_run(
        tempfile::tempdir().expect("tempdir").path(),
        &["--no-cache"],
        r#"
class Holder {
  constructor(public readonly values: ReadonlyMap<number, string>) {}
  call(key: number) { return this.values.get(key); }
}
const own = new Map([[1, "one"]]);
const original = Map.prototype.get;
let reads = 0;
Object.defineProperty(own, "get", {get() { reads++; return original; }});
console.log("own", new Holder(own).call(1), reads);
const custom = new Map([[1, "one"]]);
Object.setPrototypeOf(custom, {get(key: number) { return "override"; }});
console.log("prototype", new Holder(custom).call(99));
let rejected = false;
const broken = new Map([[1, "one"]]);
Object.defineProperty(broken, "get", {value: 3});
try { new Holder(broken).call(1); } catch (_) { rejected = true; }
console.log("noncallable", rejected);
"#,
    );
    assert_eq!(stdout, "own one 1\nprototype override\nnoncallable true\n");
}
