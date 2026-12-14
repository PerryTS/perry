// CHAINIMG: a declared-layout family born indirectly: String.prototype.match and
// search build the pattern object from a string, and a computed global name
// reaches its constructor; the family's name is never written in the source.
const hit: any = "abcabc".match("b");
console.log(hit[0], hit.index, "xyz".search("z"));
const name = ["Reg", "Exp"].join("");
const C: any = (globalThis as any)[name];
const r: any = new C("a(b)", "g");
console.log(r.source, r.flags, r.global, r.sticky, r.test("zab"), r.lastIndex);
const q: any = Object.getPrototypeOf(r);
console.log(Object.getPrototypeOf(new C("x")) === q, Object.getOwnPropertyNames(q).sort().join(","));
console.log(typeof q[Symbol.split], "a1b2".replace(new C("\\d", "g"), "#"), q.toString.call(r));
