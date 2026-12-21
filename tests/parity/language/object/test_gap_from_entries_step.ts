// Object.fromEntries takes its entries one at a time (AddEntriesFromIterable):
// an endless iterator ends at the first abrupt entry, the iterator is closed
// when an entry, its "0" / "1" read or its key throws, and an array source is
// walked by its array iterator, which reads the length at every step.

const log: string[] = [];
function show(name: string, f: () => any): void {
  log.length = 0;
  let got: string;
  try {
    got = JSON.stringify(f());
  } catch (e: any) {
    got = "threw " + (e instanceof Error ? e.constructor.name + ": " + e.message : JSON.stringify(e));
  }
  console.log(name, got, log.join(","));
}
function endless(value: (i: number) => any): any {
  return {
    [Symbol.iterator]() {
      let i = 0;
      return {
        next() { log.push("next" + i); const v = value(i); i++; return { value: v, done: false }; },
        return() { log.push("return"); return {}; },
      };
    },
  };
}
const badKey = { toString(): string { log.push("toString"); throw { bad: "key" }; } };

show("endless, key throws", () => Object.fromEntries(endless((i) => (i < 2 ? ["k" + i, i] : [badKey, i]))));
show("endless, value getter throws", () =>
  Object.fromEntries(endless((i) => (i < 1 ? ["a", 1] : { get 0() { log.push("get0"); return "b"; }, get 1() { log.push("get1"); throw "v"; } }))));
show("endless, key getter throws", () =>
  Object.fromEntries(endless(() => ({ get 0() { log.push("get0"); throw "k"; }, get 1() { log.push("get1"); return 1; } }))));
show("endless, entry not an object", () => Object.fromEntries(endless((i) => (i < 3 ? ["x" + i, i] : 5))));
show("endless, symbol entry", () => Object.fromEntries(endless(() => Symbol("s"))));
show("finite iterator, order", () =>
  Object.fromEntries({ [Symbol.iterator]() { let i = 0; return { next() { log.push("next"); return { value: { get 0() { log.push("get0"); return { toString() { log.push("key"); return "k" + i; } }; }, get 1() { log.push("get1"); return i; } }, done: i++ >= 2 }; }, return() { log.push("return"); return {}; } }; } } as any));
function* gen(): any {
  try {
    yield ["a", 1];
    yield ["b", 2];
    yield [badKey, 3];
    yield ["c", 4];
  } finally {
    log.push("finally");
  }
}
show("generator, key throws, finally runs", () => Object.fromEntries(gen()));

const grow: any[] = [];
const growKey = { toString(): string { log.push("grow" + grow.length); if (grow.length < 4) grow.push([growKey, grow.length]); return "g" + grow.length; } };
grow.push([growKey, 0]);
show("array source grows", () => Object.fromEntries(grow));
const shrink: any[] = [];
const shrinkKey = { toString(): string { log.push("shrink"); shrink.length = 2; return "s" + shrink.length; } };
for (let i = 0; i < 6; i++) shrink.push(i === 1 ? [shrinkKey, i] : ["k" + i, i]);
show("array source shrinks", () => Object.fromEntries(shrink));
show("array source, hole", () => Object.fromEntries([["a", 1], , ["b", 2]] as any));
show("array source, number", () => Object.fromEntries([["a", 1], 7] as any));

show("plain", () => Object.fromEntries([["a", 1], ["b", 2], ["a", 3]]));
show("map", () => Object.fromEntries(new Map<any, any>([["x", 1], [2, "y"]])));
show("proto key", () => { const o: any = Object.fromEntries([["__proto__", { p: 1 }]]); return [Object.getPrototypeOf(o) === Object.prototype, Object.keys(o)]; });
show("string", () => Object.fromEntries("ab" as any));
show("not iterable", () => Object.fromEntries(5 as any));
show("not iterable, null", () => Object.fromEntries(null as any));
show("not iterable, undefined", () => Object.fromEntries(undefined as any));
show("not iterable, boolean", () => Object.fromEntries(true as any));
show("not iterable, NaN", () => Object.fromEntries(NaN as any));
show("not iterable, bigint", () => Object.fromEntries(10n as any));
show("not iterable, object", () => Object.fromEntries({ a: 1 } as any));
show("not iterable, function", () => Object.fromEntries((() => 1) as any));
show("entries()", () => Object.fromEntries(Object.entries({ p: 1, q: [2] })));
let big = 0;
const many = Object.fromEntries(endlessCount(100000));
function* endlessCount(n: number): any { for (let i = 0; i < n; i++) yield ["k" + i, i]; }
for (const k in many) big += many[k];
console.log("many", Object.keys(many).length, big);
