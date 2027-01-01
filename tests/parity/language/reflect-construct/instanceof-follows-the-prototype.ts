// `value instanceof Builtin` follows the prototype chain of `value` (ECMA-262
// 20.2.3.6 and 7.3.22), not the kind of its cell: an array or a weak collection
// built for another `new.target`, or given another prototype, is an instance of
// what its chain holds.
function Other() {}
class K {}
class Sub extends Array {}
const row = (name: string, value: any, ...ctors: any[]) => {
  console.log(name, value instanceof Array, value instanceof WeakMap, value instanceof WeakSet, value instanceof Map, value instanceof Object, ...ctors.map((c) => value instanceof c));
};
row("construct Array, function", Reflect.construct(Array, [], Other as any), Other, Array);
row("construct Array, class", Reflect.construct(Array, [1, 2], K), K, Array);
row("construct Array, subclass", Reflect.construct(Array, [1, 2], Sub), Sub, Array);
row("construct WeakMap", Reflect.construct(WeakMap, [], Other as any), Other, WeakMap);
row("construct WeakSet", Reflect.construct(WeakSet, [], Other as any), Other, WeakSet);
row("construct Map", Reflect.construct(Map, [], Other as any), Other, Map);

const isArray = (v: any) => v instanceof Array;
const moved: number[] = [1, 2, 3];
console.log("before", isArray(moved));
Object.setPrototypeOf(moved, K.prototype);
console.log("other prototype", isArray(moved), Array.isArray(moved), moved instanceof (K as any), moved.length);
for (let i = 0; i < 100; i++) Array.prototype.push.call(moved, i);
console.log("grown", isArray(moved), moved instanceof (K as any), moved.length);
Object.setPrototypeOf(moved, Object.create(Array.prototype));
console.log("behind one link", isArray(moved));
Object.setPrototypeOf(moved, null);
console.log("null", isArray(moved), (moved as any) instanceof Object);
Object.setPrototypeOf(moved, Array.prototype);
console.log("back", isArray(moved), moved instanceof Object);

const weak = new WeakMap(), weakSet = new WeakSet();
console.log("weak", weak instanceof WeakMap, weakSet instanceof WeakSet, (weak as any) instanceof WeakSet);
Object.setPrototypeOf(weak, K.prototype);
Object.setPrototypeOf(weakSet, WeakMap.prototype);
console.log("weak, other prototype", weak instanceof WeakMap, weakSet instanceof WeakSet, (weakSet as any) instanceof WeakMap);
console.log("plain", isArray([]), isArray(JSON.parse("[1,2]")), isArray(new Sub()), isArray("abc".split("")), isArray({ length: 0 }), isArray(Object.create(Array.prototype)), isArray(null));

const isObject = (v: any) => v instanceof Object;
const cells: [string, any][] = [["array", [1]], ["map", new Map()], ["set", new Set()], ["weak map", new WeakMap()], ["date", new Date(0)], ["function", function () {}], ["plain", { a: 1 }], ["regexp", /a/], ["bytes", new Uint8Array(1)], ["buffer", new ArrayBuffer(1)], ["promise", Promise.resolve()]];
for (const [name, cell] of cells) {
  const before = isObject(cell);
  Object.setPrototypeOf(cell, null);
  const ended = isObject(cell);
  Object.setPrototypeOf(cell, K.prototype);
  console.log("Object,", name, before, ended, isObject(cell));
}
