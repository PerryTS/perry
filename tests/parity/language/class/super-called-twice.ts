// A second `super()` throws that the constructor may only be called once, for
// every kind of parent and from an arrow.
import { EventEmitter } from "node:events";
import { Readable, Writable, Duplex, Transform, PassThrough } from "node:stream";
const t = (label: string, f: () => unknown) => {
  try { f(); console.log(label, "ok"); } catch (e: any) { console.log(label, e.name, e.message); }
};
class User { }
for (const [name, Parent] of Object.entries({ User, Readable, Writable, Duplex, Transform, PassThrough, EventEmitter, Map, Array, Error }) as any) {
  t(name + " twice", () => new (class extends Parent { constructor() { super(); super(); } })());
  t(name + " none", () => new (class extends Parent { constructor() { } })());
  t(name + " early this", () => new (class extends Parent { constructor() { (this as any).q = 1; super(); } })());
}
t("declared parent", () => { class X extends User { constructor() { super(); super(); } } new X(); });
t("arrow", () => { class X extends User { constructor() { const f = () => super(); f(); f(); } } new X(); });
