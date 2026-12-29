// `proxy instanceof C` asks the Proxy for its prototype: a getPrototypeOf trap
// answers, at any depth, and a revoked Proxy throws.
class Own {}
class Sub extends Map {}
const wrap = (value: any, layers: number, handler: any): any => {
  for (let i = 0; i < layers; i++) value = new Proxy(value, {});
  return new Proxy(value, handler);
};
const ask = (f: () => boolean): string => {
  try { return String(f()); } catch (e: any) { return e.name; }
};
const kinds: [any, () => any][] = [
  [Map, () => new Map()], [Set, () => new Set()], [WeakMap, () => new WeakMap()],
  [Array, () => []], [Date, () => new Date(0)], [RegExp, () => /a/],
  [Error, () => new Error("x")], [TypeError, () => new TypeError("x")],
  [Promise, () => Promise.resolve()], [Uint8Array, () => new Uint8Array(1)],
  [ArrayBuffer, () => new ArrayBuffer(1)], [URL, () => new URL("http://a/")],
  [Object, () => ({})], [Function, () => function () {}],
  [Own, () => new Own()], [Sub, () => new Sub()],
];
for (const [C, make] of kinds) {
  let calls = 0;
  const none = { getPrototypeOf() { calls++; return null; } };
  const same = { getPrototypeOf(t: any) { calls++; return Reflect.getPrototypeOf(t); } };
  const other = { getPrototypeOf() { calls++; return C.prototype; } };
  const thrower = { getPrototypeOf(): any { throw new RangeError("trap"); } };
  const gone = Proxy.revocable(make(), {});
  gone.revoke();
  console.log(C.name,
    ask(() => wrap(make(), 3, {}) instanceof C),
    ask(() => wrap(make(), 0, none) instanceof C), ask(() => wrap(make(), 40, none) instanceof C),
    ask(() => wrap(wrap(make(), 0, none), 2, {}) instanceof C),
    ask(() => wrap(make(), 1, same) instanceof C), ask(() => wrap({}, 1, other) instanceof C),
    ask(() => wrap(make(), 0, thrower) instanceof C), ask(() => gone.proxy instanceof C),
    ask(() => wrap(gone.proxy, 2, {}) instanceof C), ask(() => wrap(make(), 0, none) instanceof C.bind(null)),
    ask(() => C[Symbol.hasInstance](wrap(make(), 0, none))), calls);
}

// The class named in the program.
const nothing: any = wrap(new Map(), 3, { getPrototypeOf() { return null; } });
const map: any = wrap({}, 1, { getPrototypeOf() { return Map.prototype; } });
const sub: any = wrap({}, 1, { getPrototypeOf() { return Sub.prototype; } });
console.log(nothing instanceof Map, nothing instanceof Object, nothing instanceof Array);
console.log(map instanceof Map, map instanceof Object, map instanceof Set, map instanceof Sub);
console.log(sub instanceof Map, sub instanceof Sub, sub instanceof Own);
const { proxy, revoke } = Proxy.revocable({}, {});
revoke();
const dead: any = proxy;
console.log(ask(() => dead instanceof Map), ask(() => dead instanceof Object), ask(() => dead instanceof Array),
  ask(() => dead instanceof Error), ask(() => dead instanceof WeakMap), ask(() => dead instanceof Own));

// What answers before the Proxy is asked.
class Hooked { static [Symbol.hasInstance]() { return true; } }
console.log(ask(() => dead instanceof Hooked), ask(() => dead instanceof ({} as any)));
// The trap is read once, and its answer is checked.
let reads = 0;
const counted: any = new Proxy({}, { get getPrototypeOf() { reads++; return undefined; } } as any);
console.log(counted instanceof Map, reads);
console.log(ask(() => (new Proxy({}, { getPrototypeOf: () => 1 as any }) as any) instanceof Map));
console.log(ask(() => (new Proxy(Object.freeze({}), { getPrototypeOf: () => Map.prototype }) as any) instanceof Map));

// The constructor's prototype is read, and checked, before the Proxy is asked.
const asked: any = new Proxy({}, { getPrototypeOf() { console.log("trap"); return null; } });
const arrow: any = () => {};
const holder: any = { method() {} };
async function later() {}
for (const C of [arrow, holder.method, later, Math.max, parseInt] as any[]) {
  console.log(C.name, ask(() => asked instanceof C), ask(() => (new Proxy({}, {}) as any) instanceof C), ask(() => dead instanceof C));
}
const noObject: any = function () {};
noObject.prototype = 1;
console.log(ask(() => asked instanceof noObject));
const swapped: any = function () {};
const first = {};
swapped.prototype = first;
console.log(ask(() => (new Proxy({}, { getPrototypeOf() { swapped.prototype = {}; return first; } }) as any) instanceof swapped));

// A trap under Function.prototype[Symbol.hasInstance] leaves the operator as it is.
const bad: any = {};
const ownHas = (C: any, value: any) => ask(() => C[Symbol.hasInstance](value));
const failing: any = new Proxy({}, { getPrototypeOf(): any { throw new RangeError("trap"); } });
console.log(ownHas(Own, dead), ask(() => ({}) instanceof bad));
console.log(ownHas(Map, failing), ask(() => ({}) instanceof bad), ask(() => ({}) instanceof (5 as any)));
const inside: any = new Proxy({}, { getPrototypeOf() { console.log("inside", ask(() => ({}) instanceof bad)); return null; } });
console.log(ownHas(Map, inside), ownHas(Own, inside));
console.log(ask(() => Function.prototype[Symbol.hasInstance].call(bad, {})));

// Where the trap may be: on the handler, on what it inherits from, behind a getter.
const inherits = (proto: any): any => new Proxy(new Map(), Object.create(proto));
class Handler { getPrototypeOf() { return null; } }
const none = () => null;
const late: any = {};
const lateProxy: any = new Proxy(new Map(), late);
console.log(inherits({ getPrototypeOf: none }) instanceof Map, inherits(null) instanceof Map, inherits({}) instanceof Map);
console.log((new Proxy(new Map(), new Handler()) as any) instanceof Map, lateProxy instanceof Map);
late.getPrototypeOf = none;
console.log(lateProxy instanceof Map);
delete late.getPrototypeOf;
console.log(lateProxy instanceof Map);
Object.defineProperty(late, "getPrototypeOf", { get: () => none, configurable: true });
console.log(lateProxy instanceof Map);
const many: any = {};
for (let i = 0; i < 40; i++) many["key" + i] = i;
const manyProxy: any = new Proxy(new Map(), many);
console.log(manyProxy instanceof Map);
many.getPrototypeOf = none;
console.log(manyProxy instanceof Map);

// F.prototype is read once, before the handler is asked for its trap.
const kept = {};
const other = {};
const child = Object.create(kept);
const Moved: any = function () {};
const moves: any = { get getPrototypeOf() { Moved.prototype = other; return undefined; } };
const hasInstance = Function.prototype[Symbol.hasInstance];
Moved.prototype = kept;
console.log(ask(() => (new Proxy(child, moves) as any) instanceof Moved));
Moved.prototype = kept;
console.log(ask(() => hasInstance.call(Moved, new Proxy(child, moves))));
let prototypeReads = 0;
const Counted: any = () => {};
Object.defineProperty(Counted, "prototype", { get() { return prototypeReads++ ? other : kept; }, configurable: true });
const untrapped = { get getPrototypeOf() { return undefined; } } as any;
for (const handler of [{}, Object.create({ a: 1 }), new Handler(), untrapped]) {
  prototypeReads = 0;
  console.log(ask(() => (new Proxy(child, handler) as any) instanceof Counted), prototypeReads);
}

// The target of a trapped Proxy is a Proxy: its extensibility and prototype count.
const frozenBehind: any = new Proxy(Object.freeze({}), {});
const lies: any = new Proxy(frozenBehind, { getPrototypeOf: () => Map.prototype });
console.log(ask(() => lies instanceof Map), ask(() => Object.getPrototypeOf(lies) === Map.prototype));
const agrees: any = new Proxy(new Proxy(Object.preventExtensions(new Map()), {}), { getPrototypeOf: () => Map.prototype });
console.log(ask(() => agrees instanceof Map), ask(() => Reflect.getPrototypeOf(agrees) === Map.prototype));
const order: string[] = [];
const watched: any = new Proxy({}, { isExtensible(t) { order.push("isExtensible"); return Reflect.isExtensible(t); } });
const outer: any = new Proxy(watched, { getPrototypeOf() { order.push("getPrototypeOf"); return Map.prototype; } });
console.log(ask(() => outer instanceof Map), order.join());

// A trap that revokes its own Proxy has answered already.
const revokes = (answer: any): any => {
  const pair: any = Proxy.revocable(new Map(), { getPrototypeOf() { pair.revoke(); return answer; } });
  return pair.proxy;
};
for (const C of [Error, Map, Own] as any[]) {
  console.log(C.name, ask(() => revokes({}) instanceof C), ask(() => revokes(null) instanceof C), ask(() => revokes(C.prototype) instanceof C));
}

// F.prototype may be a getter that revokes the Proxy or gives it a trap: the
// Proxy is asked after the read, also when it had no trap before.
const readsFirst = (C: any, act: () => void, make: () => any): string => {
  let reads = 0;
  const get = () => { reads++; act(); return Map.prototype; };
  Object.defineProperty(C, "prototype", { get, configurable: true });
  const result = `${ask(() => make() instanceof C)} ${reads}`;
  delete C.prototype;
  return result;
};
for (const layers of [0, 2]) {
  const F: any = () => {};
  const pair: any = Proxy.revocable(new Map(), {});
  console.log(layers, readsFirst(F, () => pair.revoke(), () => wrap(pair.proxy, layers, {})));
  const handler: any = {};
  console.log(layers, readsFirst(F, () => { handler.getPrototypeOf = () => null; }, () => wrap(new Proxy(new Map(), handler), layers, {})));
  console.log(layers, readsFirst(F, () => {}, () => wrap(new Map(), layers, {})));
}

// Each Proxy on the chain is asked once, also when the trap answers with the
// target's own prototype.
const chainOf = (steps: string[], revoking: boolean, between: boolean) => {
  const pair: any = Proxy.revocable({}, { getPrototypeOf() { steps.push("link"); if (revoking) pair.revoke(); return null; } });
  const link = between ? Object.create(pair.proxy) : pair.proxy;
  return new Proxy(Object.create(link), { getPrototypeOf() { steps.push("outer"); return link; } });
};
for (const C of [Map, Error, Array, Object, Own, Uint8Array, Promise] as any[]) {
  for (const revoking of [true, false]) for (const between of [true, false]) {
    const steps: string[] = [];
    const value: any = chainOf(steps, revoking, between);
    console.log(C.name, revoking, between, ask(() => value instanceof C), steps.join());
  }
}
const steps: string[] = [];
const named: any = chainOf(steps, true, false);
console.log(ask(() => named instanceof Map), steps.join());

// A null prototype of a fixed target is an answer: each trap runs once.
let nullCalls = 0;
const nullTrap = { getPrototypeOf() { nullCalls++; return null; } };
const fixedNull = Object.preventExtensions(Object.create(null));
for (const layers of [1, 2, 12]) {
  let value: any = fixedNull;
  for (let i = 0; i < layers; i++) value = new Proxy(value, nullTrap);
  for (const read of [Object.getPrototypeOf, Reflect.getPrototypeOf, (v: any) => v instanceof Map, (v: any) => Object.setPrototypeOf(v, null) === v]) {
    nullCalls = 0;
    console.log(layers, ask(() => read(value) as any), nullCalls);
  }
}
nullCalls = 0;
console.log(Object.getPrototypeOf(new Proxy(new Proxy({}, nullTrap), {})), nullCalls);
let selfCalls = 0;
const self: any = new Proxy({}, { getPrototypeOf() { selfCalls++; return self; } });
console.log(Object.getPrototypeOf(new Proxy(self, {})) === self, selfCalls);
nullCalls = 0;
const settable: any = new Proxy(new Proxy(fixedNull, nullTrap), { setPrototypeOf: () => true });
console.log(Object.setPrototypeOf(settable, null) === settable, nullCalls);
