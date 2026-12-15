// A local class named like an imported class's (non-exported) parent: the
// driver carries the parent `Base` for Child's layout, and the local
// `new Base()` must not run that parent's constructor or take its method
// signatures.
import { Child } from "../../../fixtures/programs/_helpers/class_alias_shadow/defs.ts";

class Base {
  q = 0;
  m(x = 1, y = 2): number { return x + y; }
}

const b = new Base();
const c = new Child();
console.log(JSON.stringify(b), JSON.stringify(c));
console.log(Object.keys(b).join(","), Object.keys(c).join(","));
console.log(b.constructor.name, c.constructor.name, b instanceof Base, c instanceof Base);
console.log(b.m(), b.m(5), b.m(5, 6), (c as any).m());
