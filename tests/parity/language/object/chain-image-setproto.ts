// CHAINIMG: setPrototypeOf around builtin prototypes. Relinking a builtin
// prototype itself is refused (Object.prototype is an immutable prototype
// exotic object; DEC 250 locks the rest), so programs relink their own
// objects onto and away from builtin prototypes.
const before: any = [1, 2, 3];
console.log(typeof before.hasOwnProperty, before.includes(2));

try {
  Object.setPrototypeOf(Object.prototype, {});
  console.log("set Object.prototype ok");
} catch (e) {
  console.log("set Object.prototype threw", (e as Error).constructor.name);
}

// A plain object relinked onto builtin prototypes in turn.
const o: any = { own: 1 };
Object.setPrototypeOf(o, Map.prototype);
console.log(typeof o.get, o instanceof Map, "set" in o, o.own);
Object.setPrototypeOf(o, Array.prototype);
console.log(typeof o.push, o instanceof Array, typeof o.get, Array.isArray(o));
Object.setPrototypeOf(o, Error.prototype);
console.log(o instanceof Error, o.name, typeof o.toString);
Object.setPrototypeOf(o, null);
console.log(typeof o.toString, "own" in o);
Object.setPrototypeOf(o, Object.prototype);
console.log(typeof o.toString, o.hasOwnProperty("own"));

// Object.create over builtin prototypes, and a relinked intermediate.
const mid: any = Object.create(RegExp.prototype);
mid.midKey = "mid";
const leaf: any = Object.create(mid);
console.log(leaf.midKey, typeof leaf.exec, leaf instanceof RegExp);
Object.setPrototypeOf(mid, Set.prototype);
console.log(leaf.midKey, typeof leaf.exec, typeof leaf.add, leaf instanceof Set);
const ta: any = Object.create(Float32Array.prototype);
console.log(typeof ta.subarray, ta instanceof Float32Array, Object.getPrototypeOf(Object.getPrototypeOf(ta)) === Object.getPrototypeOf(Int8Array.prototype));

// Class hierarchies over builtins.
class MyArr extends Array {
  extra() { return this.length; }
}
const ma = new MyArr();
ma.push(1, 2);
console.log(ma.extra(), ma instanceof Array, typeof (ma as any).midKey);
class MyMap extends Map<string, number> {}
const mm = new MyMap([["k", 1]]);
console.log(mm.get("k"), mm instanceof Map, Object.getPrototypeOf(MyMap.prototype) === Map.prototype);
class MyErr extends TypeError {}
const me = new MyErr("boom");
console.log(me instanceof TypeError, me instanceof Error, me.message, Object.getPrototypeOf(TypeError.prototype) === Error.prototype);
