// R-HERITAGE-UNBORN: non-Error builtin heritage defined before the realm exists.
class Registry extends Map<string, number> {
  bump(k: string) {
    this.set(k, (this.get(k) ?? 0) + 1);
    return this;
  }
}
class Tags extends Set<string> {}
class Stack extends Array<number> {
  top() {
    return this[this.length - 1];
  }
}
class Bytes extends Uint8Array {}
class Later extends Promise<number> {}

const m = new Registry().bump("a").bump("a").bump("b");
console.log(m.size, m.get("a"), m instanceof Map, m instanceof Registry);
console.log(Object.getPrototypeOf(Registry) === Map, Object.getPrototypeOf(Registry.prototype) === Map.prototype);
const t = new Tags(["x", "y", "x"]);
console.log(t.size, t.has("y"), t instanceof Set);
const s = new Stack();
s.push(1, 2, 3);
console.log(s.length, s.top(), Array.isArray(s), s instanceof Array, s instanceof Stack);
console.log(Object.getPrototypeOf(Stack) === Array);
const by = new Bytes(4);
by[1] = 300;
console.log(by.length, by[1], by instanceof Uint8Array, by instanceof Bytes);
const p = new Later((res) => res(5));
console.log(p instanceof Promise, p instanceof Later);
p.then((v) => console.log("then", v));
