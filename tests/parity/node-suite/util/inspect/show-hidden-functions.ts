// showHidden lists a function's own properties, the built-in ones bracketed,
// with `prototype.constructor` as the cycle back to the function.
import util from "node:util";

function plain() {}
function decorated() {}
(decorated as any).extra = 1;
const o = {
  method() {},
  arrow: () => 1,
  [Symbol.toPrimitive](_hint: string) {
    return 1;
  },
};
class Base {
  static count = 1;
  method() {}
}
class Empty {}

const show = (value: unknown) => console.log(util.inspect(value, { showHidden: true }));
for (const value of [plain, decorated, o.method, o.arrow, Base, Empty, Base.prototype.method]) {
  show(value);
}
show(plain.bind(null));
show(Math.max);
show(o[Symbol.toPrimitive]);
show({ method: o.method, primitive: o[Symbol.toPrimitive] });
console.log("%o", { method: o.method });
console.log(util.inspect(plain));
console.log(util.inspect(decorated));
