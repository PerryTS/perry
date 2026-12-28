// @ts-nocheck
// A store after a literal with `__proto__: base` asks the prototype chain: a
// setter runs, a getter without a setter or a read-only property refuses, a
// Proxy decides. It never becomes a property of the literal.
// No `Object.freeze` or `defineProperty` here: either stops the fold that was wrong.
const keys = (o) => Object.keys(o).join();
const base = { set q(v) { console.log("setter", v); } };
const a = { __proto__: base };
a.q = 1;
console.log("literal", keys(a));

const b = { "__proto__": base, z: 1 };
b.q = 2;
b.w = 3;
console.log("string key", keys(b));

class Animal {
  set name(v) { this._n = v.toUpperCase(); }
  get name() { return this._n; }
}
function make(v) {
  const o = { __proto__: Animal.prototype };
  o.name = v;
  return o;
}
console.log("class", make("x").name, JSON.stringify(make("x")));

function refused(proto) {
  try {
    const o = { __proto__: proto };
    o.q = 1;
    return "stored " + keys(o);
  } catch (e) {
    return e.constructor.name;
  }
}
console.log("getter only", refused({ get q() { return 7; } }));
console.log("plain", refused({ q: 7 }));

function named() {}
try {
  const o = { __proto__: named };
  o.name = "changed";
  console.log("read-only stored", keys(o));
} catch (e) {
  console.log("read-only", e.constructor.name);
}

const p = { __proto__: new Proxy({}, { set(t, k, v) { console.log("proxy", k, v); return true; } }) };
p.q = 4;
console.log("proxy", keys(p));

const list = { __proto__: Array.prototype };
list.length = 3;
console.log("array prototype", keys(list), list.length);

const none = { __proto__: null };
none.q = 1;
none.r = 2;
console.log("null", keys(none), Object.getPrototypeOf(none));

const own = { ["__proto__"]: base };
own.q = 5;
console.log("computed", keys(own), own.q);

var late = { __proto__: base };
console.log("gap");
late.q = 6;
console.log("var", keys(late));

// The prototype set by a store after the literal, not by the literal.
const hooked = { set hook(v) { console.log("hook", v); } };
const later = {};
later.__proto__ = hooked;
later.hook = 42;
console.log("stored proto", keys(later), Object.getPrototypeOf(later) === hooked);

const between = {};
between.first = 1;
between.__proto__ = hooked;
between.hook = 43;
between.last = 2;
console.log("stored proto between", keys(between), Object.getPrototypeOf(between) === hooked);

const indexed = {};
indexed["__proto__"] = hooked;
indexed.hook = 44;
console.log("indexed proto", keys(indexed), Object.getPrototypeOf(indexed) === hooked);

const around = {};
around.first = 1;
around["__proto__"] = hooked;
around.hook = 45;
around.last = 2;
console.log("indexed proto between", keys(around), Object.getPrototypeOf(around) === hooked);
