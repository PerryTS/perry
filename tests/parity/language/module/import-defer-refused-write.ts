// parity-node-argv: --js-defer-import-eval
// A write to a deferred namespace is refused and does not evaluate the module:
// neither the write nor the text of its TypeError reads an export (#17436).
import defer * as ns from "./fixtures/import_defer/exports_value.ts";
import { flush } from "./fixtures/import_defer/log.ts";
import { read } from "./fixtures/import_defer/read.ts";

const target = ns as any;
class Base {
  constructor() {
    return target;
  }
}
class Derived extends Base {
  constructor() {
    super();
    (super[Symbol.toStringTag] as any) = 14;
  }
}
read("exported", () => (target.value = 1));
read("not exported", () => (target.missing = 1));
read("symbol", () => (target[Symbol.toStringTag] = 1));
read("super", () => new Derived());
read("Reflect.set", () => Reflect.set(target, "value", 1));
flush("writes");
read("value", () => target.value);
flush("read");
read("exported", () => (target.value = 1));
flush("after");
