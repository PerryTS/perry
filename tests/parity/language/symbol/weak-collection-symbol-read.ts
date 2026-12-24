// A symbol read on a WeakMap or WeakSet looks at its prototype chain and
// leaves the methods of this one and of later ones as they are.
const missing = Symbol("missing");
const added = Symbol("added");
const map: any = new WeakMap();
const set: any = new WeakSet();
console.log(map[missing], set[missing]);
console.log(map[Symbol.toStringTag], set[Symbol.toStringTag], map[Symbol.iterator]);
console.log(typeof map.set, typeof map.get, "set" in map, typeof set.add, "add" in set);
console.log(typeof (new WeakMap() as any).set, typeof (new WeakSet() as any).add);
const key = {};
console.log(new WeakMap([[key, 1]]).get(key), new WeakSet([key]).has(key));

(WeakMap.prototype as any)[added] = "from the prototype";
console.log(map[added], set[added]);
map[added] = "own";
console.log(map[added], (new WeakMap() as any)[added]);

class Sub extends WeakMap<object, number> {
  get [missing]() { return "sub " + (this instanceof Sub); }
}
const sub: any = new Sub([[key, 2]]);
console.log(sub[missing], sub[added], sub[Symbol.toStringTag], sub.get(key), typeof sub.set);

const moved: any = new WeakMap();
Object.setPrototypeOf(moved, { [missing]: "moved", own: 1 });
console.log(moved[missing], moved[added], typeof moved.set, moved.own);
