// A method of a Proxy called with a spread keeps the Proxy as its `this`: the
// method's own reads and writes go through the traps.
const show = (label: string, ...values: any[]): void => console.log(label, JSON.stringify(values));
const traps: string[] = [];
const proxied: any = new Proxy([1], {
  get: (t, k, r) => (traps.push(`get ${String(k)}`), Reflect.get(t, k, r)),
  set: (t, k, v) => (traps.push(`set ${String(k)}=${v}`), Reflect.set(t, k, v)),
});
const more = [7, 8];
show("array", proxied.push(...more), proxied["push"](...more), proxied.slice(...[1, 3]), proxied.length);
console.log(traps.join());
const plain: any = new Proxy({ base: 10, add(...n: number[]): number { return n.reduce((s, v) => s + v, this.base); } }, {});
show("no trap", plain.add(...more), plain.add(1, ...more, 2));
const answered: any = new Proxy({}, { get: (_t, k) => function (this: any, ...n: any[]) { return [String(k), this === answered, n]; } });
show("answered by the trap", answered.any(...more), answered["key"](...more, 9));
// The member is read before the arguments are evaluated.
const order: string[] = [];
const lazy: any = new Proxy({}, { get: (_t, k) => (order.push(`get ${String(k)}`), (...n: any[]) => n.length) });
const list = (): number[] => (order.push("arguments"), more);
show("order", lazy.m(...list()), order);
// A getter of the target gets the Proxy as its receiver.
const behind: any = new Proxy({ get m(): any { return (...n: number[]) => [this === behind, n]; } }, {});
show("getter", behind.m(...more));
// A callee that is no function throws after the arguments. A trap that throws,
// or an operand that cannot be iterated, ends the call before what follows it.
const refused = (label: string, call: () => any): void => {
  order.length = 0;
  try {
    call();
  } catch (e) {
    show(label, (e as Error).name, order);
  }
};
const missing: any = new Proxy({ one: 1 }, {});
const throwing: any = new Proxy({}, { get: () => { throw new RangeError("trap"); } });
refused("missing", () => missing.gone(...list()));
refused("no function", () => missing.one(...list()));
refused("trap throws", () => throwing.m(...list()));
refused("not iterable", () => lazy.m(...(5 as any), order.push("later")));
export {};
