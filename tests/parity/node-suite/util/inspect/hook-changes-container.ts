import * as util from "node:util";

const custom = util.inspect.custom;

// A member's hook that adds a member on each call: the inspection covers as
// many members as the collection had when it began.
const map = new Map<any, any>();
let added = 0;
const growMap: any = { [custom]: () => { if (added++ < 500) map.set("new" + added, growMap); return "grow"; } };
map.set("a", growMap).set("b", 1);
console.log(util.inspect(map), added, map.size);

const set = new Set<any>();
added = 0;
const growSet = (): any => ({ [custom]: () => { if (added++ < 500) set.add(growSet()); return "grow"; } });
set.add(growSet()).add(1);
console.log(util.inspect(set), added, set.size);

// A hook that replaces a member: the one it adds takes the place of the other.
const swap = new Map<any, any>([["a", { [custom]: () => { swap.delete("b"); swap.set("c", 3); return "swap"; } }], ["b", 2]]);
console.log(util.inspect(swap));

// An inspection that throws inside another one, caught in the hook, in the
// hook's getter and in a getter: the outer one keeps its own references.
const fails = () => {
  const inner: any = { deep: { [custom]: () => { throw new Error("inner"); } } };
  inner.self = inner;
  try {
    util.inspect(inner);
  } catch (e: any) {
    return e.message;
  }
};
const inHook: any = { child: { [custom]: () => fails() } };
inHook.self = inHook;
console.log(util.inspect(inHook));
class Accessor { get [custom]() { fails(); return undefined; } }
const inAccessor: any = { child: new Accessor() };
inAccessor.self = inAccessor;
console.log(util.inspect(inAccessor));
const inGetter: any = { get child() { return fails(); } };
inGetter.self = inGetter;
console.log(util.inspect(inGetter, { getters: true }));

// An object with many symbol keys, one of which changes during the print.
const many: any = {};
const last = Symbol("last");
many[Symbol("first")] = { [custom]: () => { many[last] = "changed"; return "first"; } };
for (let i = 0; i < 3; i++) many[Symbol("s" + i)] = i;
many[last] = "old";
console.log(util.inspect(many));

// Empty values as properties of a function.
function named() {}
(named as any).empty = {};
(named as any).list = [];
(named as any).nested = { empty: {} };
console.log(util.inspect(named));
