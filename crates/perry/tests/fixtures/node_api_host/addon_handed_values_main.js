import { createRequire } from "node:module";
import held from "./reexport.cjs";

const load = createRequire(import.meta.url);
const addon = load("./native/addon.node");

class Point {
  constructor() { this.x = 1; }
  twice() { return this.x * 2; }
}

function direct() {
  const o = { a: 1 }, nested = { inner: { b: 2 } }, list = [1, 2, 3], point = new Point(), gone = { z: 5 };
  addon.set(o, "a", "x");
  addon.set(nested.inner, "b", "y");
  addon.set(list, 0, "q");
  addon.define(point, "x", "s");
  addon.remove(gone, "z");
  console.log("direct", o.a, nested.inner.b, list[0], point.x, gone.z);
}

function computedPath() {
  const again = load(process.argv[2] || new URL("./native/addon.node", import.meta.url).pathname);
  const o = { a: 1 };
  again.set(o, "a", "x");
  console.log("computed", o.a);
}

function destructured() {
  const { set, define, remove } = load("./native/addon.node");
  const o = { a: 1 }, point = new Point(), gone = { z: 5 };
  set(o, "a", "x");
  define.call(null, point, "x", "s");
  Reflect.apply(remove, null, [gone, "z"]);
  console.log("destructured", o.a, point.x, gone.z);
}

function throughAField() {
  const holder = { native: load("./native/addon.node") };
  const o = { a: 1 };
  holder.native.set(o, "a", "x");
  console.log("field", o.a);
}

function reexported() {
  const o = { a: 1 };
  held.native.set(o, "a", "x");
  console.log("reexported", o.a);
}

function laterCall() {
  const o = { a: 1 };
  addon.keep(o);
  const before = o.a;
  addon.setKept("a", "x");
  console.log("later", before, o.a);
}

function receiver() {
  const o = { a: 1 };
  addon.setThis.call(o, "a", "x");
  addon.tag = 1;
  addon.setThis("tag", "t");
  console.log("receiver", o.a, addon.tag);
}

function reachable() {
  const o = { inner: { b: 2 } }, list = [{ b: 2 }];
  addon.setIn(o, "inner", "b", "y");
  addon.setIn(list, 0, "b", "y");
  console.log("reachable", o.inner.b, list[0].b);
}

function callbacks() {
  const o = { a: 1 }, back = { a: 1 };
  addon.keep(o);
  const seen = addon.callKept((value) => { value.a = "c"; return value === o; });
  addon.setReturned(() => back, "a", "r");
  console.log("callbacks", seen, o.a, back.a);
}

function method() {
  const own = new Point(), other = new Point();
  addon.set(own, "twice", () => "own");
  console.log("method", own.twice(), other.twice());
  addon.set(Point.prototype, "twice", () => "patched");
  console.log("method", own.twice(), other.twice());
}

function untouched() {
  const o = { a: 1 };
  addon.set({ a: 2 }, "a", "x");
  console.log("untouched", o.a, Math.max(1, 2), [1, 2].map((v) => v + 1).join());
}

direct();
computedPath();
destructured();
throughAField();
reexported();
laterCall();
receiver();
reachable();
callbacks();
method();
untouched();
