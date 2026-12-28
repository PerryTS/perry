// Typed arrays and host objects made with another prototype.
import { EventEmitter } from "node:events";
const log: string[] = [];
function keyed(u: any, k: any) { return u[k]; }
function put(u: any, k: any, v: any) { u[k] = v; }
function view() {
  function F(this: any) {}
  const p: any = Object.create(Uint8Array.prototype);
  F.prototype = p;
  p["undefined"] = "under undefined";
  p[9] = "never read";
  p.fill = function () { return "own fill"; };
  Object.defineProperty(p, "foo", { set(v: any) { log.push("set foo " + v); }, get() { return "g"; } });
  const u: any = Reflect.construct(Uint8Array, [4], F as any);
  const i = [1, undefined, 9];
  console.log("view", keyed(u, i[0]), keyed(u, i[1]), keyed(u, i[2]), u.fill(1), u.length);
  put(u, "foo", 1);
  put(u, 2, 7);
  console.log(u[2], u.foo, Object.keys(u).length);
}
function emitter() {
  function F(this: any) {}
  const p: any = Object.create(EventEmitter.prototype);
  F.prototype = p;
  p.on = function (x: any) { return "own on " + x; };
  const e: any = Reflect.construct(EventEmitter as any, [], F as any);
  console.log("emitter", e.on("a"));
}
function target() {
  function F(this: any) {}
  const p: any = Object.create(EventTarget.prototype);
  F.prototype = p;
  p.dispatchEvent = function () { return "own dispatchEvent"; };
  const e: any = Reflect.construct(EventTarget, [], F as any);
  console.log("target", e.dispatchEvent(new Event("a")));
}
function proxied() {
  class A { m() { return "A.m"; } go() { return this.m(); } }
  const p: any = { m() { return "given m"; }, go: A.prototype.go };
  const NT: any = new Proxy(function () {} as any, {
    get(t: any, k: any) { return k === "prototype" ? p : t[k]; },
  });
  const o: any = Reflect.construct(A, [], NT);
  console.log("class", o.m(), o.go(), new A().go());
}
view(); emitter(); target(); proxied();
console.log(log.join(";"));
export {};
