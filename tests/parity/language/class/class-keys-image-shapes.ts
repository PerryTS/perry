// R-CLASS-KEYS-IMAGE: a literal whose key list is the seed's image cell
// shares that list with every literal of the same keys. Nothing done to one
// object or to a keys result leaks into the shared list: the next literal of
// the same keys still has exactly its keys, in order.
const keysOf = (o: any) => Object.keys(o).join(",");
const fresh = () => ({ a: 1, b: 2, c: 3 });
const k = Object.keys(fresh());
k.push("z");
k.sort().reverse();
console.log("keys result", k.join(","), "fresh", keysOf(fresh()));
const o1: any = fresh();
delete o1.b;
console.log("delete", keysOf(o1), "fresh", keysOf(fresh()));
const o2: any = fresh();
Object.defineProperty(o2, "a", { enumerable: false });
console.log("non-enumerable", keysOf(o2), Object.getOwnPropertyNames(o2).join(","), "fresh", keysOf(fresh()));
const o3: any = Object.freeze(fresh());
console.log("freeze", Object.isFrozen(o3), keysOf(o3), "fresh", keysOf(fresh()), Object.isFrozen(fresh()));
const o4: any = Object.seal(fresh());
o4.a = 7;
console.log("seal", Object.isSealed(o4), o4.a, "fresh", Object.isSealed(fresh()), fresh().a);
const o5: any = fresh();
o5.d = 4;
console.log("add", keysOf(o5), "fresh", keysOf(fresh()));
// Two literals with the same keys, other value kinds; one whose keys are a
// prefix of the other's; and a reordered twin.
const same1 = { a: "x", b: [1], c: null };
const prefix = { a: 1, b: 2 };
const longer = { a: 1, b: 2, c: 3, e: 5 };
const twin = { c: 3, b: 2, a: 1 };
console.log(keysOf(same1), keysOf(prefix), keysOf(longer), keysOf(twin), JSON.stringify(twin));
console.log(JSON.stringify([fresh(), same1, prefix, longer]));
