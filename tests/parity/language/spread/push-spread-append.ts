// `list.push(...source)` appends a dense source in one run. The list must end
// as one push per element leaves it, also through an alias when it moved to
// grow, and a list or a source that the run cannot take must keep the complete
// algorithm.
const show = (label: string, ...values: any[]): void => console.log(label, JSON.stringify(values));
const o = { v: 1 };
const lefts: [string, () => any[]][] = [
  ["empty", () => []],
  ["numbers", () => [1, -0, NaN]],
  ["objects", () => [{ a: 1 }, o]],
];
const rights: [string, () => any[]][] = [
  ["nothing", () => []],
  ["numbers", () => [4, 5]],
  ["objects", () => [o, { b: 2 }]],
  ["mixed", () => [null, undefined, true, 2, "s", o]],
  ["holes", () => [1, , 3]],
  ["long", () => Array.from({ length: 40 }, (_, i) => i)],
];
for (const [a, left] of lefts) {
  for (const [b, right] of rights) {
    const list = left();
    const alias = list;
    const lengths = [list.push(...right()), list.push(...right()), list.push(...right())];
    const holes = [...list.keys()].filter((i) => !(i in list)).length;
    show(`${a} + ${b}`, lengths, holes, alias === list, alias.length, list.slice(-7));
  }
}

// A growing list in a closure and in a field.
const grown: number[] = [];
const seen = { list: grown };
const add = (part: number[]): number => grown.push(...part);
for (let i = 0; i < 300; i++) if (add([i, i + 1, i + 2]) !== (i + 1) * 3) console.log("length", i);
for (let i = 0; i < 100; i++) seen.list.push(...[i, i]);
show("grown", grown.length, seen.list === grown, seen.list[899], grown[1099], grown.reduce((s, v) => s + v, 0));

// The complete algorithm: the list itself, a longer argument list, an iterator
// that pushes, one that throws, a sparse source, a subclass, a frozen list.
const self: any[] = [1, , o];
show("self", self.push(...self), self);
const source = [1, 2];
const target: any[] = [0];
show("later argument", target.push(...source, source.push(3)), target, source);
function* feeding(list: any[]): Generator<any> {
  yield list.length;
  list.push("inside");
  yield list.length;
}
const fed: any[] = [];
show("iterator pushes", fed.push(...feeding(fed)), fed);
function* failing(): Generator<number> {
  yield 1;
  throw new RangeError("stop");
}
const kept: any[] = [0];
try {
  kept.push(...failing());
} catch (e) {
  show("throwing iterator", (e as Error).name, kept);
}
const sparse: any[] = [1];
sparse[50] = 2;
const wide: any[] = [];
show("sparse", wide.push(...sparse), 20 in wide, wide[50]);
class Stack extends Array<number> {}
const stack = new Stack();
show("subclass", stack.push(...[7, 8, 9]), stack.length, stack[2]);

// A list in a property, of every kind.
const holder: { items: any } = { items: [1] };
const alias = holder.items;
for (let i = 0; i < 5; i++) holder.items.push(...[i, o]);
show("property", holder.items.length, alias === holder.items, alias);
const named: any = [1];
named.label = "named";
holder.items = named;
show("property, named", holder.items.push(...[2, 3]), named.label, named.length);
holder.items = new Stack();
show("property, subclass", holder.items.push(...[7, 8]), holder.items.length, holder.items[1]);
const traps: string[] = [];
holder.items = new Proxy([1] as any[], {
  set(to: any, key, value) {
    traps.push(String(key));
    to[key] = value;
    return true;
  },
});
show("property, Proxy", holder.items.push(...[2, 3]), holder.items.length, traps);
for (const limit of [Object.preventExtensions, Object.seal, Object.freeze]) {
  holder.items = limit([1]);
  try {
    holder.items.push(...[2, 3]);
    show("property, limited", "no error");
  } catch (e) {
    show("property, limited", (e as Error).name, holder.items);
  }
}

// The property is not read between the pushes that move its list.
const refill = (): void => {
  holder.items = [];
  for (let i = 0; i < 40; i++) holder.items.push(i, ...[o, i]);
};
refill();
show("property, moved, itself", holder.items.push(...holder.items), holder.items.slice(118, 123));
refill();
Object.freeze(holder.items);
try {
  holder.items.push(...[2, 3]);
  show("property, moved, frozen", "no error");
} catch (e) {
  show("property, moved, frozen", (e as Error).name, holder.items.length);
}

// Even with nothing to push, `push` writes the length.
const frozen: any[] = Object.freeze([1]) as any;
for (const more of [[7, 8], []] as number[][]) {
  try {
    frozen.push(...more);
    show("frozen", "no error");
  } catch (e) {
    show("frozen", (e as Error).name, frozen);
  }
}
export {};
