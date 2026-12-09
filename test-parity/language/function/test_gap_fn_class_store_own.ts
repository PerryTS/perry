// A class function object's own string keys are its store's (ECMA-262 15.7.14
// ClassDefinitionEvaluation, 10.2.5 MakeConstructor); its [[Prototype]] is its
// parent: a parent class, a built-in constructor, %Function.prototype%.
const has = (o: any, k: any): string =>
  [Object.prototype.hasOwnProperty.call(o, k), k in o, Object.hasOwn(o, k), o.hasOwnProperty(k)]
    .map((b) => (b ? 1 : 0))
    .join("");

class Q {
  static s = 1;
  static m() {}
  static get g() {
    return 2;
  }
  static #p = 3;
  static readP() {
    return Q.#p;
  }
}
const keys = ["length", "name", "prototype", "s", "m", "g", "readP", "#p", "caller", "arguments",
  "toString", "apply", "x", "hasOwnProperty", "constructor", "__proto__"];
for (let round = 0; round < 3; round++) {
  for (const k of keys) console.log("Q", round, k, has(Q, k));
}
console.log(Object.getOwnPropertyNames(Q).join(","), Q.readP());

class A {
  static a = 1;
  static am() {}
}
class B extends A {
  static b = 2;
}
class C extends B {}
for (const k of ["a", "am", "b", "length", "name", "prototype", "zz", "call"]) {
  console.log("B", k, has(B, k), "C", has(C, k));
}

const sym = Symbol("k");
class S {
  static [sym] = 1;
  static [Symbol.iterator]() {}
}
class S2 extends S {}
console.log("S", has(S, sym), has(S, Symbol.iterator), has(S, Symbol.asyncIterator), has(S2, sym));

class X extends Array {}
class X2 extends X {}
for (const k of ["from", "of", "isArray", "prototype", "length", "name", "hasOwnProperty", "zz", "call"]) {
  console.log("X", k, has(X, k), "X2", has(X2, k));
}
class M extends Map {}
console.log("M", has(M, "groupBy"), has(M, "prototype"), has(M, "zz"));
class Er extends TypeError {}
console.log("Er", has(Er, "captureStackTrace"), has(Er, "prototype"), has(Er, "zz"));

class N extends null {}
for (const k of ["prototype", "call", "zz", "hasOwnProperty", "length"]) console.log("N", k, has(N, k));

const mk = () =>
  class {
    static t = 1;
  };
const E1: any = mk();
const E2: any = mk();
E1.u = 5;
console.log("E", has(E1, "t"), has(E2, "t"), has(E1, "u"), has(E2, "u"), E1 === E2);

const anon = [class {}][0];
console.log("anon", has(anon, "name"), JSON.stringify(anon.name));
const named = class Named {};
console.log("named", has(named, "name"), named.name);

class St {
  static name = "custom";
  static length = 7;
}
console.log("St", has(St, "name"), has(St, "length"), St.name, St.length);
class Sm {
  static name() {
    return "m";
  }
}
console.log("Sm", has(Sm, "name"), typeof Sm.name);

let hits = 0;
const fs: any[] = [Q, B, C, X, N, S, E1, E2];
for (let i = 0; i < 4000; i++) {
  const f = fs[i & 7];
  if (f.hasOwnProperty("prototype")) hits++;
  if ("a" in f) hits += 2;
  if (Object.hasOwn(f, "s")) hits += 4;
  if ("from" in f) hits += 8;
}
console.log("loop", hits);
