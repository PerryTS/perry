import { AsyncResource, executionAsyncResource } from "node:async_hooks";

// runInAsyncScope(fn, thisArg, ...args) calls fn with `this` = thisArg and
// the remaining arguments (node: ReflectApply(fn, thisArg, args)) and
// returns its result; inside the scope executionAsyncResource() is the
// resource. What fn throws propagates, and the scope is left.
const r = new AsyncResource("PARITY", { triggerAsyncId: 1, requireManualDestroy: true });
const self = { name: "self" };
const out = r.runInAsyncScope(
  function (this: any, a: number, b: string, ...rest: number[]) {
    return [this === self, this.name, a, b, rest.length, executionAsyncResource() === r];
  },
  self,
  1,
  "two",
  3,
  4,
);
console.log("call", JSON.stringify(out));
console.log("no thisArg", r.runInAsyncScope(function (this: any) { "use strict"; return this === undefined; }));

// Nesting: the inner scope's resource is current inside, the outer one after.
const inner = new AsyncResource("INNER");
const nested = r.runInAsyncScope(() => {
  const inside = inner.runInAsyncScope(() => executionAsyncResource() === inner);
  return [inside, executionAsyncResource() === r];
});
console.log("nested", JSON.stringify(nested));

// The effect-style fiber: a method that re-enters itself through the scope.
class Fiber {
  ctx: AsyncResource | undefined = undefined;
  n = 0;
  evaluate(x: { v: number }): number {
    if (this.ctx !== undefined) {
      const c = this.ctx;
      this.ctx = undefined;
      return c.runInAsyncScope(this.evaluate, this, x);
    }
    this.n += x.v;
    this.ctx = new AsyncResource("effect/Fiber");
    return this.n;
  }
}
const f = new Fiber();
f.evaluate({ v: 1 });
console.log("fiber", f.evaluate({ v: 2 }), f.evaluate({ v: 3 }));

// A throwing callback: the error reaches the caller, the scope is left.
const before = executionAsyncResource();
try {
  r.runInAsyncScope(() => {
    throw new RangeError("boom");
  });
  console.log("no throw");
} catch (e) {
  console.log("throw", (e as Error).name, (e as Error).message, executionAsyncResource() === before);
}
try {
  r.runInAsyncScope(5 as any);
  console.log("no throw");
} catch (e) {
  console.log("not callable", (e as Error).name);
}

// asyncId / triggerAsyncId are numbers; emitDestroy returns the resource.
console.log("ids", typeof r.asyncId(), r.triggerAsyncId(), r.emitDestroy() === r);

// A subclass keeps its prototype and runs its own method in scope.
class Sub extends AsyncResource {
  k = 7;
  constructor() { super("SUB"); }
  go(y: number) { return this.runInAsyncScope(function (this: Sub, z: number) { return this.k + z; }, this, y); }
}
const s = new Sub();
console.log("subclass", Object.getPrototypeOf(s) === Sub.prototype, s.go(5));
