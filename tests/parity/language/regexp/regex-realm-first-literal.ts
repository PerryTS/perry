// A regex literal is the first builtin the program touches: its family is
// born alone, and the realm global built later adopts the same constructor.
const re = /a(b+)/g;
const s = "xabbyabz";
const m1 = re.exec(s);
const li1 = re.lastIndex;
const m2 = re.exec(s);
const li2 = re.lastIndex;
const m3 = re.exec(s);
const li3 = re.lastIndex;
re.lastIndex = 0;
const t = re.test("ab");
console.log(m1 && m1[0], m1 && m1[1], m1 && m1.index, li1);
console.log(m2 && m2[0], m2 && m2[1], m2 && m2.index, li2);
console.log(m3, li3, t, re.lastIndex);
console.log(re.constructor === RegExp, (globalThis as any).RegExp === RegExp);
console.log(Object.getPrototypeOf(re) === RegExp.prototype, re instanceof RegExp);
console.log(Object.getPrototypeOf(RegExp) === Function.prototype);
console.log(Object.getPrototypeOf(RegExp.prototype) === Object.prototype);
console.log(["length", "name", "prototype", "escape"].map((k) => Object.getOwnPropertyNames(RegExp).includes(k)).join(","));
console.log(typeof RegExp, RegExp.name, RegExp.length);
const re2 = new RegExp("c+", "i");
console.log(re2.test("xCCy"), Object.getPrototypeOf(re2) === Object.getPrototypeOf(re));
